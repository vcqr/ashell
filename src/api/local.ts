import type { GenericAbortSignal } from "axios"
import { buildWsUrl, request, requestRaw } from "./client"
import type { SftpListResp } from "@/types"

/** 本地 PTY 终端 WebSocket URL */
export function buildLocalTerminalWsUrl(
  query: {
    sid?: string
    shell?: string
    shell_command?: string
    initial_cwd?: string
  } = {},
): Promise<string> {
  return buildWsUrl("/api/local/terminal", query)
}

/** 本地终端是否可用：Windows 上探测 kernel32 是否导出 CreatePseudoConsole
 *  （Win10 1809 前 / Server 2016 / Wine 为 false），缺它时 portable-pty 会直接
 *  panic，后端已在 ws 入口挡住。前端据此置灰各入口。结果进程内缓存一次；
 *  查询失败按可用处理（真不可用时连接侧仍有 fatal 兜底）。 */
let capablePromise: Promise<boolean> | null = null
export function terminalCapable(): Promise<boolean> {
  capablePromise ??= request<{ supported: boolean }>(
    "/api/local/terminal_capable",
  )
    .then((r) => r.supported)
    .catch(() => true)
  return capablePromise
}

/** 预览 shell 候选的实际启动命令（程序 + 参数，后端按平台解析，含
 *  Git Bash 路径探测等）；shell 为空 = 平台 auto。设置→启动 的
 *  "启动命令"文本框 placeholder 与「填充默认」按钮取这个值。 */
export function previewShellCommand(
  shell?: string,
): Promise<{ command: string }> {
  return request<{ command: string }>("/api/local/shell_preview", {
    params: { shell: shell || undefined },
  })
}

/** 扫描本机已安装的 WSL 发行版（后端已过滤 docker-desktop 等内部发行版）。
 *  仅 Windows 后端返回非空列表；未安装 WSL 或其他平台恒为空。 */
export function listWslDistros(): Promise<{ distros: string[] }> {
  return request<{ distros: string[] }>("/api/local/wsl_distros")
}

/** 列本地目录（SFTP 双栏的本地侧）。path 为空 = 用户家目录。
 *  响应结构复用 SftpListResp（后端本地栏与远程同构）。 */
export function listLocalFs(path?: string): Promise<SftpListResp> {
  return request<SftpListResp>("/api/local/fs/list", {
    params: { path: path || undefined },
  })
}

/** 列本地"根"：Windows 为所有盘符（C:、D:…），Unix 为 "/"。
 *  响应 path 为空串，前端显示"此电脑"。 */
export function listLocalFsRoots(): Promise<SftpListResp> {
  return request<SftpListResp>("/api/local/fs/roots")
}

/** 远端文件直接流式落盘到本地目录（跳过前端 blob 与另存为对话框）。
 *  同名本地文件会被覆盖；返回写入字节数。
 *  传 taskId 时后端按该 id 记账进度，可用 transferProgress 轮询。 */
export function downloadToLocal(
  sid: string,
  remotePath: string,
  localDir: string,
  opts: { signal?: GenericAbortSignal; taskId?: string } = {},
): Promise<{ bytes: number }> {
  return request<{ bytes: number }>("/api/local/fs/download_to_local", {
    method: "POST",
    json: {
      sid,
      remote_path: remotePath,
      local_dir: localDir,
      task_id: opts.taskId,
    },
    // 传输在 Rust 进程内进行，耗时随文件大小增长；关闭 axios 默认 30s 超时
    timeout: 0,
    signal: opts.signal,
  })
}

/** 本地文件流式直传到远端（"上传 ->"按钮；Rust 进程内中转，
 *  webview 无法从路径构造 File 对象，大文件也不进浏览器内存）。
 *  同名远端文件会被覆盖；返回写入字节数。
 *  传 taskId 时后端按该 id 记账进度，可用 transferProgress 轮询。 */
export function uploadLocalToRemote(
  sid: string,
  localPath: string,
  remotePath: string,
  opts: { signal?: GenericAbortSignal; taskId?: string } = {},
): Promise<{ bytes: number }> {
  return request<{ bytes: number }>("/api/local/fs/upload_to_remote", {
    method: "POST",
    json: {
      sid,
      local_path: localPath,
      remote_path: remotePath,
      task_id: opts.taskId,
    },
    // 传输在 Rust 进程内进行，耗时随文件大小增长；关闭 axios 默认 30s 超时
    timeout: 0,
    signal: opts.signal,
  })
}

/** 批量把本地文件/目录移入系统回收站（macOS 废纸篓 / Windows 回收站，
 *  可恢复）。仅接受绝对路径，返回移入条目数。 */
export function trashLocalFs(paths: string[]): Promise<{ trashed: number }> {
  return request<{ trashed: number }>("/api/local/fs/trash", {
    method: "POST",
    json: { paths },
  })
}

/** 新建本地目录（已存在报错）。 */
export function mkdirLocalFs(path: string): Promise<void> {
  return request<void>("/api/local/fs/mkdir", {
    method: "POST",
    json: { path },
  })
}

/** 新建本地空文件（已存在报错，不截断已有内容）。 */
export function createLocalFile(path: string): Promise<void> {
  return request<void>("/api/local/fs/create_file", {
    method: "POST",
    json: { path },
  })
}

/** 本地重命名 / 同盘移动。 */
export function renameLocalFs(from: string, to: string): Promise<void> {
  return request<void>("/api/local/fs/rename", {
    method: "POST",
    json: { from, to },
  })
}

/** 本地复制到目标目录（保持原名；目录递归，文件覆盖、目录合并）。
 *  传 taskId 时后端按累计字节数记账进度，可用 transferProgress 轮询。
 *  大目录耗时随体积增长，关闭 axios 默认 30s 超时。 */
export function copyLocalFs(
  src: string,
  dstDir: string,
  opts: { taskId?: string; signal?: GenericAbortSignal } = {},
): Promise<{ bytes: number }> {
  return request<{ bytes: number }>("/api/local/fs/copy", {
    method: "POST",
    json: { src, dst_dir: dstDir, task_id: opts.taskId ?? null },
    timeout: 0,
    signal: opts.signal,
  })
}

/** 本地移动到目标目录（保持原名；同盘 rename 瞬时，跨盘回退复制+删除）。 */
export function moveLocalFs(src: string, dstDir: string): Promise<void> {
  return request<void>("/api/local/fs/move", {
    method: "POST",
    json: { src, dst_dir: dstDir },
    timeout: 0,
  })
}

/** 在系统文件管理器中定位显示（Finder / 资源管理器）。 */
export function revealLocalFs(path: string): Promise<void> {
  return request<void>("/api/local/fs/reveal", {
    method: "POST",
    json: { path },
  })
}

/** 用系统默认程序打开本地文件/目录。 */
export function openLocalFs(path: string): Promise<void> {
  return request<void>("/api/local/fs/open", {
    method: "POST",
    json: { path },
  })
}

/** 批量删除本地文件/目录（目录递归，不经回收站；调用方负责确认）。
 *  仅接受绝对路径，返回成功删除的条目数。 */
export function removeLocalFs(paths: string[]): Promise<{ removed: number }> {
  return request<{ removed: number }>("/api/local/fs/remove", {
    method: "POST",
    json: { paths },
  })
}

/** 轮询 Rust 进程内直传任务的已传字节数（task_id -> bytes）。
 *  未知 id（未开始 / 已结束）不出现在结果里。 */
export function transferProgress(
  taskIds: string[],
): Promise<Record<string, number>> {
  return request<Record<string, number>>("/api/local/fs/progress", {
    method: "POST",
    json: { task_ids: taskIds },
  })
}

/** 流式读取本地文件（ZMODEM rz 上传：把本地文件喂给前端协议引擎）。
 *  大文件不进 Tauri IPC，走本地 HTTP 流式响应；只接受绝对路径。 */
export async function readLocalFileStream(path: string): Promise<Blob> {
  const resp = await requestRaw<Blob>("/api/local/fs/read_stream", {
    params: { path },
    timeout: 0,
  })
  return resp.data
}

/** 把 OS 拖入的文件保存到本地目录（双栏：拖放落在本地栏）。
 *  webview 只能拿到 File 对象，字节流经本地 HTTP（axios multipart，XHR）回传，
 *  name 可含子目录（"sub/a.txt"，父目录自动创建）；同名本地文件覆盖。
 *  进度走 XHR onUploadProgress（不能用 fetch+ReadableStream：Chromium 会强制
 *  HTTP/2，与本地明文 HTTP/1.1 后端 ALPN 协商失败）。 */
export function saveLocalFile(
  dir: string,
  name: string,
  file: File,
  opts: {
    signal?: GenericAbortSignal
    onProgress?: (loaded: number, total: number) => void
  } = {},
): Promise<{ bytes: number }> {
  const fd = new FormData()
  fd.append("file", file, file.name)
  return request<{ bytes: number }>("/api/local/fs/save_file", {
    method: "POST",
    params: { dir, name },
    body: fd,
    timeout: 0,
    signal: opts.signal,
    onUploadProgress: opts.onProgress
      ? (e) => opts.onProgress?.(e.loaded, e.total ?? file.size)
      : undefined,
  })
}
