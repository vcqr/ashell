import { detectMac, detectWindows, isTauri } from "@/utils/platform"
import type { ChatMessage, TerminalTab } from "@/types"
import { emitSettingsGoto } from "@/utils/settingsSync"

/**
 * 独立窗口是否透明：mac/Win 下与主窗口（tauri.conf.json）一致走透明圆角；
 * Linux 不透明，保持直角。
 */
const WINDOW_TRANSPARENT = detectMac() || detectWindows()

/**
 * 动态窗口创建时隐藏：默认 visible:true 会让窗口在 WebView 绘制首帧前就
 * 现身，表现为一闪而过的黑屏（WKWebView 合成是异步的，任何"绘制后早显"
 * 的脚本时机都抢不过首帧提交）。改为与主窗口（tauri.conf.json）同款：
 * 创建时不可见，useWindowControls 在 Vue 挂载后 show——首帧即真实面板。
 * Vue 启动异常的兜底由 index.html 内联脚本承担（3 秒后强制 show 露出
 * boot-splash）。主窗口不含 newwin 参数，内联脚本对其是 no-op。
 */
const HIDDEN_AT_CREATION = { visible: false }

/** Web 端弹出新浏览器窗口；桌面端由 WebviewWindow 实现 */
function openPopup(url: string, title: string, width: number, height: number): void {
  window.open(url, title, `width=${width},height=${height},noopener`)
}

let seq = 0

/**
 * 把一个 tab 复制到独立的新窗口。
 *
 * 新窗口加载同一个 index.html（全新 Vue 实例 + 独立 Pinia store），通过 URL
 * query string 传递启动参数。后端 axum 是同进程共享的，新窗口经
 * invoke("get_api_info") 拿到相同的 addr/token，因此 SSH/SFTP 都能正常工作。
 *
 * SSH 会话（sid）绑定到前端 tab，不跨窗口迁移——新窗口会建立自己的新连接。
 */
export async function openTabInNewWindow(tab: TerminalTab): Promise<void> {
  seq += 1
  const label = `ashell-win-${Date.now()}-${seq}`

  const base = window.location.href.split("?")[0]
  const params = new URLSearchParams()
  params.set("newwin", "1")
  if (tab.kind === "local") {
    params.set("kind", "local")
    if (tab.shell) params.set("shell", tab.shell)
  } else {
    params.set("kind", "host")
    if (tab.hostId !== undefined) {
      params.set("hostId", String(tab.hostId))
    }
  }
  params.set("title", tab.title)
  const url = `${base}?${params.toString()}`

  if (!isTauri) {
    openPopup(url, tab.title, 1000, 700)
    return
  }

  const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow")
  const webview = new WebviewWindow(label, {
    url,
    title: tab.title,
    ...HIDDEN_AT_CREATION,
    width: 1000,
    height: 700,
    decorations: false,
    transparent: WINDOW_TRANSPARENT,
    shadow: false,
    center: true,
    // 与主窗口（tauri.conf.json）保持一致：开启 wry 原生拖放拦截，
    // OS 文件拖放经 tauri://drag-drop 派发真实路径（见 useFileDropBridge）
    dragDropEnabled: true,
  })

  webview.once("tauri://error", (e) => {
    console.error("[ashell] failed to create new window:", e)
  })
}

export interface OpenSftpWindowOptions {
  sid: string
  title: string
  addr?: string
  /** 关联主机 id（SFTP 面板"提权"等需要主机凭证上下文的功能依赖它） */
  hostId?: number | null
  /** 堡垒机（交互网关）模式：独立窗口内置灰提权/切换用户（store 为空须显式传入） */
  bastion?: boolean
}

/**
 * 把 SFTP 面板弹出到独立窗口。
 *
 * 与终端新窗口（重新建连）不同，SFTP 窗口直接复用当前 SSH 会话：会话
 * 存活在后端 axum 进程里，新窗口凭相同 token 用同一个 sid 调 SFTP 接口
 * 即可。因此独立窗口的生命周期跟随原终端 tab--tab 断开/关闭后，独立
 * 窗口内的 SFTP 操作会失败。
 */
export async function openSftpInNewWindow(opts: OpenSftpWindowOptions): Promise<void> {
  seq += 1
  const label = `ashell-sftp-${Date.now()}-${seq}`

  const base = window.location.href.split("?")[0]
  const params = new URLSearchParams()
  params.set("newwin", "1")
  params.set("kind", "sftp")
  params.set("sid", opts.sid)
  if (opts.addr) params.set("addr", opts.addr)
  if (opts.hostId != null) params.set("hostId", String(opts.hostId))
  if (opts.bastion) params.set("bastion", "1")
  params.set("title", opts.title)
  const url = `${base}?${params.toString()}`

  if (!isTauri) {
    openPopup(url, `SFTP - ${opts.title ?? "SFTP"}`, 1100, 720)
    return
  }

  const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow")
  const webview = new WebviewWindow(label, {
    url,
    title: opts.title ? `SFTP - ${opts.title}` : "SFTP",
    ...HIDDEN_AT_CREATION,
    width: 1100,
    height: 720,
    minWidth: 860,
    minHeight: 480,
    decorations: false,
    transparent: WINDOW_TRANSPARENT,
    shadow: false,
    center: true,
    // SFTP 独立窗口与主窗口一致：开启原生拖放拦截（tauri://drag-drop）
    dragDropEnabled: true,
  })

  webview.once("tauri://error", (e) => {
    console.error("[ashell] failed to create sftp window:", e)
  })
}

export interface OpenAiWindowOptions {
  ssid: string
  title?: string
  /** 弹出时移交的对话历史（新窗口经 localStorage 取回后删除） */
  history: ChatMessage[]
}

/**
 * 把 AI 助手面板弹出到独立窗口。
 *
 * 与 SFTP 窗口同策略：sidecar 进程按 ssid 存活于后端，不随窗口迁移；
 * 新窗口凭 has_sidecar 附着监听同一事件流（Tauri emit 广播到所有窗口），
 * 不重复拉起进程。对话历史经 localStorage 一次性移交。原终端 tab 关闭
 * 后 sidecar 被回收，本窗口继续发送会失败。
 */
export async function openAiInNewWindow(opts: OpenAiWindowOptions): Promise<void> {
  seq += 1
  const label = `ashell-ai-${Date.now()}-${seq}`

  try {
    localStorage.setItem(
      `ashell:ai-handover:${opts.ssid}`,
      JSON.stringify({ messages: opts.history }),
    )
  } catch {
    // localStorage 不可用时降级为新窗口空白历史
  }

  const base = window.location.href.split("?")[0]
  const params = new URLSearchParams()
  params.set("newwin", "1")
  params.set("kind", "ai")
  params.set("ssid", opts.ssid)
  if (opts.title) params.set("title", opts.title)
  const url = `${base}?${params.toString()}`

  if (!isTauri) {
    openPopup(url, `AI - ${opts.title ?? "AI"}`, 480, 720)
    return
  }

  const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow")
  const webview = new WebviewWindow(label, {
    url,
    title: opts.title ? `AI - ${opts.title}` : "AI",
    ...HIDDEN_AT_CREATION,
    width: 480,
    height: 720,
    minWidth: 360,
    minHeight: 480,
    decorations: false,
    transparent: WINDOW_TRANSPARENT,
    shadow: false,
    center: true,
    // 统一与主窗口一致：开启原生拖放拦截（tauri://drag-drop）
    dragDropEnabled: true,
  })

  webview.once("tauri://error", (e) => {
    console.error("[ashell] failed to create ai window:", e)
  })
}

export interface OpenHostInfoWindowOptions {
  sid: string
  title?: string
  addr?: string
}

/**
 * 把主机信息面板弹出到独立窗口。
 *
 * 与 SFTP 窗口同策略：SSH 会话按 sid 存活于后端 axum 进程，新窗口凭相同
 * token 用同一个 sid 轮询 sysinfo 即可，不重复建连。原终端 tab 关闭/断开
 * 后采集会失败（面板内显示错误与重试按钮）。
 */
export async function openHostInfoInNewWindow(opts: OpenHostInfoWindowOptions): Promise<void> {
  seq += 1
  const label = `ashell-hostinfo-${Date.now()}-${seq}`

  const base = window.location.href.split("?")[0]
  const params = new URLSearchParams()
  params.set("newwin", "1")
  params.set("kind", "hostinfo")
  params.set("sid", opts.sid)
  if (opts.title) params.set("title", opts.title)
  if (opts.addr) params.set("addr", opts.addr)
  const url = `${base}?${params.toString()}`
  const winTitle = opts.title ?? "Host Info"

  if (!isTauri) {
    openPopup(url, winTitle, 520, 760)
    return
  }

  const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow")
  const webview = new WebviewWindow(label, {
    url,
    title: winTitle,
    ...HIDDEN_AT_CREATION,
    width: 520,
    height: 760,
    minWidth: 400,
    minHeight: 480,
    decorations: false,
    transparent: WINDOW_TRANSPARENT,
    shadow: false,
    center: true,
    // 统一与主窗口一致：开启原生拖放拦截（tauri://drag-drop）
    dragDropEnabled: true,
  })

  webview.once("tauri://error", (e) => {
    console.error("[ashell] failed to create hostinfo window:", e)
  })
}

// ── 设置独立窗口 ──
// 全部设置入口（顶栏按钮/空状态/⌘,/供应商深链）统一弹独立窗口；单实例：
// 已存在则聚焦（带 tab 时经 ashell:settings-goto 广播跳分区），避免叠多窗。

export interface OpenSettingsWindowOptions {
  /** 打开/聚焦后定位到的分区 key（如 ai-providers 深链），未传保持上次位置 */
  tab?: string
  /** 窗口标题（调用方传 t("settings.title")，本模块不依赖 i18n） */
  title?: string
}

/** 存活设置窗口的 label；destroyed 时清空。Web 端弹窗不跟踪（浏览器按
 *  window.open 的 name 复用同名窗口，天然单实例） */
let settingsWindowLabel: string | null = null

/** 设置窗口当前是否存活（供 ⌘, 的开关切换语义判断） */
export function isSettingsWindowOpen(): boolean {
  return settingsWindowLabel !== null
}

/** 关闭设置窗口（若存活）。⌘, 在主窗口的 toggle 语义用 */
export async function closeSettingsWindow(): Promise<void> {
  const label = settingsWindowLabel
  if (!label) return
  try {
    const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow")
    const win = await WebviewWindow.getByLabel(label)
    if (win) await win.close()
  } catch {
    // 窗口可能已退出；label 由 tauri://destroyed 清理兜底
  }
}

export async function openSettingsInNewWindow(
  opts: OpenSettingsWindowOptions = {},
): Promise<void> {
  // 已有设置窗口：聚焦 + 跳分区，不再新建
  if (settingsWindowLabel && isTauri) {
    if (opts.tab) emitSettingsGoto(opts.tab)
    try {
      const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow")
      const existing = await WebviewWindow.getByLabel(settingsWindowLabel)
      if (existing) {
        // 窗口可能被最小化或压到其他窗口之下：还原/显示/置前三连。
        // 任一步失败都显式打日志——不要 void 吞掉，否则表现为"点了没反应"
        try {
          await existing.unminimize().catch(() => {})
          await existing.show().catch(() => {})
          await existing.setFocus()
        } catch (e) {
          console.error("[ashell] failed to focus settings window:", e)
        }
        return
      }
    } catch {
      // ignore：label 失效走重建
    }
    settingsWindowLabel = null
  }

  seq += 1
  const label = `ashell-settings-${Date.now()}-${seq}`

  // 轻量独立入口 settings.html：不挂主窗口重型设施，启动百毫秒级
  // （兼容 dev 相对路径 "/" 与打包后的 ".../index.html" 两种基址）
  const base = new URL("settings.html", window.location.href.split("?")[0]).href
  const params = new URLSearchParams()
  params.set("newwin", "1")
  params.set("kind", "settings")
  if (opts.tab) params.set("tab", opts.tab)
  const url = `${base}?${params.toString()}`
  const winTitle = opts.title ?? "Settings"

  if (!isTauri) {
    // 浏览器按 window name 复用同名弹窗：同名设置弹窗自动聚焦而非新开
    openPopup(url, winTitle, 980, 680)
    return
  }

  const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow")
  const webview = new WebviewWindow(label, {
    url,
    title: winTitle,
    ...HIDDEN_AT_CREATION,
    width: 980,
    height: 680,
    minWidth: 760,
    minHeight: 520,
    decorations: false,
    transparent: WINDOW_TRANSPARENT,
    shadow: false,
    center: true,
    // 统一与主窗口一致：开启原生拖放拦截（tauri://drag-drop）
    dragDropEnabled: true,
  })

  webview.once("tauri://destroyed", () => {
    if (settingsWindowLabel === label) settingsWindowLabel = null
  })
  webview.once("tauri://error", (e) => {
    console.error("[ashell] failed to create settings window:", e)
  })

  settingsWindowLabel = label
}
