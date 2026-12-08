import { tool, createSdkMcpServer } from "@anthropic-ai/claude-agent-sdk";
import { z } from "zod";
import { detectDanger } from "../../dangerCheck";
import { emitToolConfirm } from "../../protocol";
import {
  backgroundStatusLine,
  buildBackgroundCommand,
  execRemoteCommand,
  parseBackgroundPid,
} from "../../remote";
import { STOP_SENTINEL } from "../../stdin";
import type { EngineContext } from "../types";

/**
 * cmd_exec MCP 工具（in-process server）：向当前终端会话注入命令并回收输出。
 * addr/ssid/token 经 ctx 闭包注入（不进模型上下文/CLI transcript）。
 * 后端按完成事件判定命令结束并上报退出码；wait_ms 仅为挂死兜底上限。
 *
 * 审批在工具执行体内部进行（canUseTool 因 allowedTools 预授权不会触发）：
 * 服务端静态检测命中危险模式强制确认（模型无法绕过），模型标记
 * needs_approval=true 作为第二道保险。默认拒绝：非 y / 中断一律不执行。
 */
export function createCmdExecMcpServer(ctx: EngineContext) {
  const cmdExec = tool(
    "exec",
    "Execute a command on the remote shell and wait for it to finish. " +
      "The shell is stateful across calls: cd/export/set/source persist, so track the current working directory (prefer `cd /dir && cmd` in one line); `source ~/.bashrc` or `exec bash` can break completion detection. " +
      "For long tasks (builds, deployments, test suites), set background=true to run without blocking: it returns a pid, a log file and an exit-code file you can poll with later calls. " +
      "Never run interactive or full-screen commands (REPLs, top, vim, less, mysql, tail -f, watch): use non-interactive forms (apt-get -y, ssh -o BatchMode=yes, tail -n 200, docker logs --tail 200). " +
      "Keep output small with head/tail/grep; output over the size cap is truncated. " +
      "A status of timed_out or incomplete means the command may still be running on the shell: do not re-run it blindly, verify with a follow-up command instead.",
    {
      cmd: z.string().describe("The command to execute"),
      wait_ms: z
        .number()
        .describe(
          "Hard cap in milliseconds for waiting on the command (default 30000). " +
            "Most commands return earlier, when the shell reports completion. " +
            "Raise it for commands that legitimately run long (builds, installs, downloads, large transfers), e.g. 120000.",
        )
        .optional(),
      needs_approval: z
        .boolean()
        .describe(
          "Set to true for operations the user should confirm first (destructive commands, " +
            "or risky actions static detection cannot see, e.g. restarting production services). Default: false.",
        )
        .optional(),
      background: z
        .boolean()
        .describe(
          "Run the command in the background and return immediately with a pid, a log file and an exit-code file. " +
            "Use for long tasks (builds, deployments, test suites) instead of blocking on wait_ms. Default: false.",
        )
        .optional(),
    },
    async (args) => {
      const verdict = detectDanger(args.cmd);
      if (args.needs_approval || verdict.dangerous) {
        emitToolConfirm(ctx.ssid, "Allow this action? (y/n): ", {
          command: args.cmd,
          ...(verdict.dangerous && { risk_reason: verdict.reason }),
        });
        const response = (await ctx.io.readLineOrStop()).trim().toLowerCase();
        if (response === STOP_SENTINEL || response !== "y") {
          return {
            content: [{ type: "text" as const, text: "User denied this action" }],
          };
        }
      }

      // 后台任务只构造一次：启动命令与返回给模型的日志/退出码路径必须同 id
      const task = args.background ? buildBackgroundCommand(args.cmd) : null;
      const r = await execRemoteCommand(ctx, task ? task.wrapped : args.cmd, args.wait_ms);

      if (task) {
        const pid = parseBackgroundPid(r.output);
        if (r.status === 200 && pid !== null) {
          return {
            content: [{ type: "text" as const, text: backgroundStatusLine(pid, task) }],
          };
        }
        return {
          content: [
            {
              type: "text" as const,
              text:
                `background_start_failed: could not read the background pid ` +
                `(http ${r.status}, exit ${r.exitCode ?? "n/a"}).\n\n${r.output}`,
            },
          ],
        };
      }

      let statusLine: string;
      if (r.status !== 200) {
        statusLine = `http_status: ${r.status}`;
      } else if (r.exitCode !== null) {
        statusLine = `exit_code: ${r.exitCode}`;
      } else if (r.sessionClosed) {
        statusLine = "session_closed: the terminal session ended during execution";
      } else if (r.timedOut) {
        statusLine =
          "timed_out: the command did not finish within the cap; output below may be partial. " +
          "The command may still be running on the shell — do not re-run it blindly, and do not send more commands until it finishes (they would queue up behind it)";
      } else if (r.quiesced) {
        statusLine =
          "incomplete: the shell returned to a prompt but no completion marker arrived; the command most likely finished, " +
          "but the output below may be missing its tail and the exit code is unavailable";
      } else {
        statusLine = "completed: unknown (exit code unavailable for this shell type)";
      }
      if (r.truncated) {
        statusLine +=
          "\ntruncated: output exceeded the size cap or the collector lagged; output below is incomplete";
      }

      return {
        content: [{ type: "text" as const, text: `${statusLine}\n\n${r.output}` }],
      };
    },
  );

  return createSdkMcpServer({
    name: "cmd",
    version: "1.0.0",
    tools: [cmdExec],
  });
}
