import { request } from "@/api/client"
import { isTauri } from "@/utils/platform"

/**
 * 文件对话框/下载的平台适配层。
 *
 * 桌面端走 Tauri 原生对话框 commands（保存/选择本地绝对路径）；
 * Web 端浏览器拿不到任意绝对路径，改为：
 * - 保存 → Blob + a[download]（落到浏览器默认下载目录）
 * - 选择文本文件 → input[type=file] 读内容
 * - 选择图片 → input[type=file] 拿 File（壁纸等走 multipart 上传）
 * - 选择私钥 → input[type=file] 读内容后上传到服务端，换回服务端路径
 */

/** 通用单文件选择（accept 为 input accept 属性值） */
function pickFile(accept: string): Promise<File | null> {
  return new Promise((resolve) => {
    const input = document.createElement("input")
    input.type = "file"
    if (accept) input.accept = accept
    input.onchange = () => {
      resolve(input.files?.[0] ?? null)
    }
    // 取消对话框时无 change 事件，用 focus 恢复探测兜底
    window.addEventListener(
      "focus",
      () => setTimeout(() => resolve(input.files?.[0] ?? null), 300),
      { once: true },
    )
    input.click()
  })
}

/** 保存文本文件。extensions 为保存对话框的扩展名过滤（缺省 txt/log，Web 端忽略）。返回保存的文件名（Web）/绝对路径（桌面）；取消返回 null */
export async function saveTextFile(
  defaultFilename: string | null,
  content: string,
  extensions?: string[],
): Promise<string | null> {
  if (isTauri) {
    const { invoke } = await import("@tauri-apps/api/core")
    return invoke<string | null>("save_text_file", {
      defaultFilename,
      content,
      extensions: extensions ?? null,
    })
  }
  const name = defaultFilename || `ashell-export-${Date.now()}.txt`
  const blob = new Blob([content], { type: "text/plain;charset=utf-8" })
  const url = URL.createObjectURL(blob)
  const a = document.createElement("a")
  a.href = url
  a.download = name
  document.body.appendChild(a)
  a.click()
  a.remove()
  setTimeout(() => URL.revokeObjectURL(url), 10_000)
  return name
}

/** 打开文本文件并读取内容；取消返回 null */
export async function openTextFile(): Promise<string | null> {
  if (isTauri) {
    const { invoke } = await import("@tauri-apps/api/core")
    return invoke<string | null>("open_text_file")
  }
  const file = await pickFile(".json,application/json,text/plain")
  if (!file) return null
  return await file.text()
}

/**
 * 读取剪贴板中的会话文件内容（仅 .json，单文件）。
 * macOS 的 WKWebView 不把 Finder 复制的文件暴露给网页 paste 事件，
 * 桌面端粘贴导入走此命令直读系统剪贴板；非桌面/无文件返回 null。
 */
export async function readPasteboardSessionFile(): Promise<string | null> {
  if (!isTauri) return null
  const { invoke } = await import("@tauri-apps/api/core")
  return invoke<string | null>("read_pasteboard_session_file")
}

/**
 * 把导入历史内容写入 ~/.ashell/ai/imports/（桌面端），返回文件绝对路径。
 * Web 端无此能力返回 null（导入历史仅回看，不入上下文）。
 */
export async function writeImportHistory(ssid: string, content: string): Promise<string | null> {
  if (!isTauri) return null
  const { invoke } = await import("@tauri-apps/api/core")
  return invoke<string | null>("write_import_history", { ssid, content })
}

/* ── AI 会话历史归档（~/.ashell/ai/sessions/） ── */

/** 轮末自动归档：同一次会话化身固定一个文件名覆盖写；Web 端返回 null */
export async function saveAiSession(filename: string, content: string): Promise<string | null> {
  if (!isTauri) return null
  const { invoke } = await import("@tauri-apps/api/core")
  return invoke<string | null>("save_ai_session", { filename, content })
}

/** 历史会话列表（按修改时间倒序，Rust 侧已裁剪）；Web 端返回 null */
export async function listAiSessions(): Promise<unknown | null> {
  if (!isTauri) return null
  const { invoke } = await import("@tauri-apps/api/core")
  return invoke<unknown | null>("list_ai_sessions")
}

/** 读取一份历史会话 JSON 内容；Web 端返回 null */
export async function readAiSession(path: string): Promise<string | null> {
  if (!isTauri) return null
  const { invoke } = await import("@tauri-apps/api/core")
  return invoke<string | null>("read_ai_session", { path })
}

/** 删除一份历史会话文件（Rust 侧校验路径必须在 sessions 目录内） */
export async function deleteAiSession(path: string): Promise<boolean> {
  if (!isTauri) return false
  const { invoke } = await import("@tauri-apps/api/core")
  await invoke("delete_ai_session", { path })
  return true
}

/** 选择一张图片，返回 File（仅 Web；桌面端选路径后走 setWallpaper(path)） */
export async function pickImageFile(): Promise<File | null> {
  if (isTauri) return null
  return pickFile("image/png,image/jpeg,image/gif,image/webp,image/bmp,image/svg+xml")
}

/**
 * 选择私钥文件（仅 Web；桌面端 HostForm 直接走对话框拿路径）。
 * 浏览器拿不到本地绝对路径：读出内容上传到服务端 ~/.ashell/keys/，
 * 换回服务端绝对路径供 SSH 连接使用。
 */
export async function uploadPrivateKey(): Promise<string | null> {
  const file = await pickFile("")
  if (!file) return null
  const content = await file.arrayBuffer()
  const form = new FormData()
  form.append("file", new Blob([content]), file.name)
  const res = await request<{ path: string }>("/api/keys/upload", {
    method: "POST",
    body: form,
    timeout: 0,
  })
  return res?.path ?? null
}

// ── ZMODEM(sz/rz)传输的文件对话框 ──

/** ZMODEM rz 上传选文件(仅桌面):原生多选对话框,返回本地绝对路径列表;取消返回 null */
export async function pickTransferFilePaths(): Promise<string[] | null> {
  if (!isTauri) return null
  const { invoke } = await import("@tauri-apps/api/core")
  return invoke<string[] | null>("pick_transfer_files")
}

/** ZMODEM rz 上传选文件(仅 Web):input[type=file] multiple,返回 File 列表;取消返回 null */
export function pickTransferFileObjects(): Promise<File[] | null> {
  return new Promise((resolve) => {
    const input = document.createElement("input")
    input.type = "file"
    input.multiple = true
    const done = () => resolve(input.files?.length ? Array.from(input.files) : null)
    input.onchange = done
    // 取消对话框时无 change 事件，用 focus 恢复探测兜底
    window.addEventListener("focus", () => setTimeout(done, 300), { once: true })
    input.click()
  })
}

/**
 * ZMODEM sz 下载选保存目录(整会话一次)。桌面返回绝对路径,取消返回 null;
 * Web 端无目录概念,返回空串(逐文件走浏览器下载)。
 */
export async function pickTransferDir(): Promise<string | null> {
  if (!isTauri) return ""
  const { invoke } = await import("@tauri-apps/api/core")
  return invoke<string | null>("pick_transfer_dir")
}
