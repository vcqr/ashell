import { defineTool } from "@earendil-works/pi-coding-agent";
import { Type } from "typebox";
import { detectDanger } from "../../dangerCheck";
import { emitToolConfirm } from "../../protocol";
import {
  backgroundStatusLine,
  buildBackgroundCommand,
  execRemoteCommand,
  parseBackgroundPid,
  type SshTarget,
} from "../../remote";
import { STOP_SENTINEL } from "../../stdin";

/**
 * 远程命令执行工具。addr/ssid/token 启动时已知，经闭包注入（不进模型上下文）。
 * 审批双闸：服务端静态检测命中危险模式强制确认（模型无法绕过），
 * 模型标记 needs_approval=true 作为第二道保险（检测覆盖不到的业务风险）。
 */
export function createCmdExecTool(
  target: SshTarget,
  readLineFromStdin: () => Promise<string>,
) {
  return defineTool({
    name: "cmd_exec",
    label: "Remote Command Execution",
    description:
      "Execute a command on the remote shell and wait for it to finish. " +
      "Returns the command output and its exit code when available. " +
      "The shell is stateful across calls: cd/export/set/source persist, so track the current working directory (prefer `cd /dir && cmd` in one line or absolute paths); `source ~/.bashrc` or `exec bash` can break completion detection. " +
      "wait_ms is a hard cap (default 30000); commands return as soon as the shell reports completion. Set it explicitly for long commands (builds, installs, downloads), e.g. 120000. " +
      "For long tasks (builds, deployments, test suites), set background=true to run without blocking: it returns a pid, a log file and an exit-code file you can poll with later calls. " +
      "Never run interactive or full-screen commands (REPLs, top, vim, less, mysql, tail -f, watch): they wait for input you cannot provide. Use non-interactive forms (apt-get -y, ssh -o BatchMode=yes, tail -n 200, docker logs --tail 200). " +
      "Keep output small with head/tail/grep; output over the size cap is truncated. " +
      "A status of timed_out or incomplete means the command may still be running: do not re-run it blindly, verify with a follow-up command. " +
      "For destructive operations (rm, kill, shutdown, reboot, chmod, etc.), set needs_approval=true to request user confirmation before execution.",
    promptSnippet: "cmd_exec: execute a command on the remote shell and get its output and exit code",
    parameters: Type.Object({
      cmd: Type.String({ description: "The command to execute on the remote shell" }),
      wait_ms: Type.Optional(
        Type.Number({
          description:
            "Hard cap in milliseconds for waiting on the command (default 30000). Most commands return earlier, when the shell reports completion. Raise it for commands that legitimately run long (builds, installs, downloads, large transfers), e.g. 120000.",
        }),
      ),
      needs_approval: Type.Optional(
        Type.Boolean({
          description:
            "Set to true for destructive operations (rm, kill, shutdown, etc.) to require user approval before execution. Default: false.",
        }),
      ),
      background: Type.Optional(
        Type.Boolean({
          description:
            "Run the command in the background and return immediately with a pid, a log file and an exit-code file. Use for long tasks (builds, deployments, test suites) instead of blocking on wait_ms. Default: false.",
        }),
      ),
    }),
    async execute(_toolCallId, params, _signal, _onUpdate, _ctx) {
      const verdict = detectDanger(params.cmd);
      if (params.needs_approval || verdict.dangerous) {
        emitToolConfirm(target.ssid, "Allow this action? (y/n): ", {
          command: params.cmd,
          ...(verdict.dangerous && { risk_reason: verdict.reason }),
        });

        const response = (await readLineFromStdin()).trim().toLowerCase();
        if (response === STOP_SENTINEL || response !== "y") {
          return {
            content: [{ type: "text" as const, text: "User denied this action" }],
            details: { denied: true, command: params.cmd },
          };
        }
      }

      // 后台任务只构造一次：启动命令与返回给模型的日志/退出码路径必须同 id
      const task = params.background ? buildBackgroundCommand(params.cmd) : null;
      const r = await execRemoteCommand(
        target,
        task ? task.wrapped : params.cmd,
        params.wait_ms,
      );

      // 后台模式：启动命令瞬间完成，输出里带 ASHELL_BG_PID；解析出来返回任务句柄
      if (task) {
        const pid = parseBackgroundPid(r.output);
        if (r.status === 200 && pid !== null) {
          return {
            content: [{ type: "text" as const, text: backgroundStatusLine(pid, task) }],
            details: {
              background: true,
              command: params.cmd,
              pid,
              log: task.log,
              exit_file: task.exitFile,
              status: r.status,
            },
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
          details: { background: true, command: params.cmd, status: r.status },
        };
      }

      // 状态行 + 输出：退出码优先；缺失时给出可信度提示，避免模型把
      // 不完整输出当成命令失败
      let statusLine: string;
      if (r.exitCode !== null) {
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
      if (r.status !== 200) {
        statusLine = `http_status: ${r.status}`;
      }

      return {
        content: [{ type: "text" as const, text: `${statusLine}\n\n${r.output}` }],
        details: {
          command: params.cmd,
          wait_ms: params.wait_ms,
          status: r.status,
          exit_code: r.exitCode,
          completed: r.completed,
          timed_out: r.timedOut,
          quiesced: r.quiesced,
          session_closed: r.sessionClosed,
          truncated: r.truncated,
        },
      };
    },
  });
}
