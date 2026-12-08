/**
 * 远程命令执行：POST 到 axum 的 /api/ssh/send/{ssid}，
 * 向已有终端会话注入命令并回收输出。claude（MCP 工具）与 pi（自定义工具）共用。
 *
 * 新版后端返回结构化结果（output/exit_code/completed/…，由遥测钩子判定
 * 命令完成）；旧版 data 为纯字符串。此处统一归一为 RemoteExecResult，
 * 调用方无需关心后端版本差异。
 */

export interface SshTarget {
  addr: string;
  ssid: string;
  token: string;
}

export interface RemoteExecResult {
  /** HTTP 状态码（非 200 时 output 为原始响应文本，其余字段为失败缺省） */
  status: number;
  /** 命令输出（后端已剥命令回显与 ANSI 转义序列） */
  output: string;
  /** 退出码：bash/zsh 会话由完成钩子上报；其余会话为 null */
  exitCode: number | null;
  /** 是否确认完成（完成事件数达到预期） */
  completed: boolean;
  /** 是否因到达 wait_ms 上限而返回（输出可能不完整） */
  timedOut: boolean;
  /** 是否因"已见输出后静默"提前返回：没拿到完成信号，命令可能仍在运行 */
  quiesced: boolean;
  /** 收集期间会话输出流是否关闭 */
  sessionClosed: boolean;
  /** 输出是否因超上限或广播订阅 Lagged 丢失而被截断 */
  truncated: boolean;
}

function failure(status: number, text: string): RemoteExecResult {
  return {
    status,
    output: text,
    exitCode: null,
    completed: false,
    timedOut: false,
    quiesced: false,
    sessionClosed: false,
    truncated: false,
  };
}

export async function execRemoteCommand(
  target: SshTarget,
  cmd: string,
  waitMs?: number,
): Promise<RemoteExecResult> {
  let url = `http://${target.addr}/api/ssh/send/${target.ssid}`;
  if (waitMs) url += `?wait_ms=${waitMs}`;
  console.log("[cmd_exec] sending command to url:", url);

  const response = await fetch(url, {
    method: "POST",
    headers: {
      "Content-Type": "text/plain",
      Authorization: `Bearer ${target.token}`,
    },
    body: cmd + "\n",
  });

  const status = response.status;
  const text = await response.text();
  if (status !== 200) {
    return failure(status, text);
  }

  // ApiResponse 信封：{code, message, data}；data 为对象（新版）或字符串（旧版）
  try {
    const json = JSON.parse(text);
    if (json && typeof json === "object" && "data" in json) {
      const d = json.data;
      if (typeof d === "string") {
        return { ...failure(status, d), completed: false };
      }
      return {
        status,
        output: typeof d?.output === "string" ? d.output : "",
        exitCode: typeof d?.exit_code === "number" ? d.exit_code : null,
        completed: d?.completed === true,
        timedOut: d?.timed_out === true,
        quiesced: d?.quiesced === true,
        sessionClosed: d?.session_closed === true,
        truncated: d?.truncated === true,
      };
    }
  } catch {
    // 非 JSON 响应，按原始文本处理
  }
  return failure(status, text);
}

/** 后台任务的句柄：包装后的启动命令 + 输出日志 + 退出码文件路径 */
export interface BackgroundTask {
  /** 注入到 shell 的后台启动命令（瞬间完成，走正常完成事件） */
  wrapped: string;
  /** 任务 stdout/stderr 日志文件 */
  log: string;
  /** 任务结束后写入退出码的文件（存在即结束） */
  exitFile: string;
}

/**
 * 把命令包装成后台执行：`nohup sh -c '<cmd>; 写退出码' > log 2>&1 < /dev/null &`。
 *
 * 关键点：
 * - `nohup` 防止 shell 退出时 SIGHUP 杀掉任务；
 * - `< /dev/null` 把任务 stdin 重定向走，**避免它跟前台 shell 抢 tty 输入**
 *   （否则后续注入的命令/结束 marker 会被后台任务吃掉）；
 * - 退出码写入独立文件，AI 用 `test -f` 判断结束、`cat` 读退出码；
 * - `ASHELL_BG_PID=` 前缀让 PID 解析不被提示符/回显残渣干扰。
 *
 * 命令文本用单引号包裹（内部 `'` 转义为 `'\''`），`$?`、反引号、`$()` 等
 * 由 sh -c 子 shell 在执行时才展开，不会在注入的交互 shell 里提前展开。
 */
export function buildBackgroundCommand(cmd: string): BackgroundTask {
  const id = crypto.randomUUID().replace(/-/g, "");
  const log = `/tmp/ashell-ai-${id}.log`;
  const exitFile = `/tmp/ashell-ai-${id}.exit`;
  const escaped = cmd.replace(/'/g, `'\\''`);
  const wrapped =
    `nohup sh -c '${escaped}; printf "%s\\n" "$?" > ${exitFile}' ` +
    `> ${log} 2>&1 < /dev/null & printf 'ASHELL_BG_PID=%s\\n' "$!"`;
  return { wrapped, log, exitFile };
}

/** 从后台启动命令的输出里解析 PID；解析不到（启动失败等）返回 null */
export function parseBackgroundPid(output: string): number | null {
  const m = output.match(/ASHELL_BG_PID=(\d+)/);
  return m ? Number(m[1]) : null;
}

/** 后台任务启动成功后返回给模型的说明文本 */
export function backgroundStatusLine(pid: number, task: BackgroundTask): string {
  return (
    `background_started: the command is running in the background (pid ${pid}).\n` +
    `log: ${task.log}\n` +
    `exit_file: ${task.exitFile} (created when the command finishes; contains the exit code)\n` +
    `Check completion: test -f ${task.exitFile} && cat ${task.exitFile}\n` +
    `Read output: tail -n 100 ${task.log}\n` +
    `Stop it: kill -- -${pid} (negative pid kills the whole process group, including child processes)`
  );
}
