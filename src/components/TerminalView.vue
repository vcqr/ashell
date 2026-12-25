<script setup lang="ts">
import {
  RiArrowDownLine as ArrowDownIcon,
  RiArrowUpLine as ArrowUpIcon,
  RiBookOpenLine as DictIcon,
  RiCloseLine as CloseIcon,
  RiRefreshLine,
  RiSendPlaneLine as SendIcon,
  RiSparklingLine as SparklesIcon,
  RiTimeLine as HistoryIcon,
} from "@remixicon/vue"
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue"
import { Terminal } from "@xterm/xterm"
import { FitAddon } from "@xterm/addon-fit"
import { WebglAddon } from "@xterm/addon-webgl"
import { WebLinksAddon } from "@xterm/addon-web-links"
import { Unicode11Addon } from "@xterm/addon-unicode11"
import { LigaturesAddon } from "@xterm/addon-ligatures"
import { SerializeAddon } from "@xterm/addon-serialize"
import { NCheckbox, NIcon, NInput, NModal, NTooltip, NButton, useMessage } from "naive-ui"

import { pasteText, copyText, sanitizePastedText } from "@/utils/clipboard"
import { openExternal } from "@/utils/platform"
import { buildTmuxCommand } from "@/utils/tmux"
import { useI18n } from "vue-i18n"
import { useApiStore } from "@/stores/api"
import {
  CURSOR_WIDTH_MIN,
  useTerminalStore,
} from "@/stores/terminal"
import { useBroadcastStore } from "@/stores/broadcast"
import { useStartupStore } from "@/stores/startup"
import { useHostStore } from "@/stores/hosts"
import { useKeybindingStore, matchesBinding } from "@/stores/keybindings"
import { useSudoFill } from "@/composables/useSudoFill"
import { useAiSelection } from "@/composables/useAiSelection"
import { useTerminalSearch } from "@/composables/useTerminalSearch"
import { useTerminalProgress } from "@/composables/useTerminalProgress"
import { useTerminalZmodem } from "@/composables/useTerminalZmodem"
import { useCommandSuggest } from "@/composables/useCommandSuggest"
import { useTerminalTimestamps } from "@/composables/useTerminalTimestamps"
import ZmodemTransferPanel from "@/components/ZmodemTransferPanel.vue"
import HostKeyConfirmModal, { type HostKeyInfo } from "@/components/HostKeyConfirmModal.vue"
import type { Locale } from "@/data/commandDict"
import { buildTerminalWsUrl } from "@/api/sftp"
import { buildLocalTerminalWsUrl } from "@/api/local"
import { buildTelnetTerminalWsUrl } from "@/api/telnet"
import { buildSerialTerminalWsUrl } from "@/api/serial"
import type { TerminalTab } from "@/types"

interface Props {
  tab: TerminalTab
  active: boolean
  autoConnect?: boolean
}

const props = withDefaults(defineProps<Props>(), {
  autoConnect: true,
})

type TermStatus = "connecting" | "connected" | "closed" | "error"

const emit = defineEmits<{
  (e: "sid-ready", tabKey: string, sid: string): void
  (e: "status-change", tabKey: string, status: TermStatus, meta?: { cause?: "user"; reason?: string }): void
  (e: "title-change", tabKey: string, title: string): void
  (e: "cwd-change", tabKey: string, cwd: string): void
  (e: "send-to-ai", tabKey: string, text: string): void
  (e: "close-tab", tabKey: string): void
}>()

const message = useMessage()

const containerRef = ref<HTMLDivElement | null>(null)
/** 包裹 .xterm 的内层盒：行时间戳开启时通过 margin-left 给左侧 gutter 让位，
 *  FitAddon 以它为测量基准（term.element.parentElement）自动缩小列数 */
const fitboxRef = ref<HTMLDivElement | null>(null)
/** 主题背景色（随壁纸/窗口透明度联动）：涂在 .terminal-host 上填补画布网格外余量 */
const terminalBackground = ref("transparent")

let term: Terminal | null = null
let fitAddon: FitAddon | null = null
let webglAddon: WebglAddon | null = null
let webLinksAddon: WebLinksAddon | null = null
let unicode11Addon: Unicode11Addon | null = null
let ligaturesAddon: LigaturesAddon | null = null
/** 行时间戳控制器：install 后接管 term.write 计账并维护左侧 gutter */
let timestamps: ReturnType<typeof useTerminalTimestamps> | null = null
// SerializeAddon 是按需加载（导出会话时才用），所以叫 ensure 拿，不在这里持久化
let serializeAddon: SerializeAddon | null = null
let ws: WebSocket | null = null
let resizeObserver: ResizeObserver | null = null
let themeObserver: MutationObserver | null = null
let heartbeatTimer: number | null = null
let reconnectTimer: number | null = null
let reconnectAttempts = 0
let disposed = false
// 广播投递失败提示的限频时间戳（fanout 按键级触发）
let lastBroadcastWarnAt = 0

const { t, te, locale } = useI18n()
const apiStore = useApiStore()
const termStore = useTerminalStore()
const broadcastStore = useBroadcastStore()
const startupStore = useStartupStore()
const hostStore = useHostStore()
const keybindingStore = useKeybindingStore()

const { sudoArmed, sudoStrongTier, armSudo, disarmSudo } = useSudoFill()

// 点击提示条 = 显式确认填充（替代回车确认：回车是最高频按键，误命中时
// 回车确认会把密码明文注入命令行，回显可见且进 shell history）。
// 后端会校验待填充状态是否仍有效（其后无新输出/按键且未超时）
function onSudoHintClick() {
  if (!sudoArmed.value) return
  disarmSudo()
  sendJson({ kind: "sudo_fill" })
}

const {
  aiButtonVisible,
  aiButtonX,
  aiButtonY,
  aiPromptVisible,
  aiPromptText,
  onMouseUp,
  openAiPrompt,
  submitAiPrompt,
  cancelAiPrompt,
  onAiPromptKeydown,
} = useAiSelection({
  getTerm: () => term,
  containerRef,
  onSend: (text) => emit("send-to-ai", props.tab.key, text),
  isEnabled: () => startupStore.aiAssistantEnabled,
})

const {
  searchOpen,
  searchKeyword,
  searchResultText,
  searchToggles,
  openSearchBar,
  closeSearchBar,
  runSearch,
  onSearchInput,
  onSearchKeydown,
  toggleSearchFlag,
} = useTerminalSearch(() => term)

const {
  progressState,
  progressValue,
  loadProgress,
  disposeProgress,
  writeToTerm,
  resetTextProgress,
  syncTaskbar,
  clearTaskbar,
} = useTerminalProgress({
  getTerm: () => term,
  isActive: () => props.active,
})

const {
  suggestVisible,
  suggestX,
  suggestY,
  visibleItems: suggestVisibleItems,
  visibleSelectedIndex: suggestVisibleSelectedIndex,
  totalMatches: suggestTotalMatches,
  selectedIndex: suggestSelectedIndex,
  handleOnData: onSuggestData,
  handleOutputParsed: onSuggestOutputParsed,
  handleKeydown: onSuggestKeydown,
  acceptAt: acceptSuggestAt,
  hoverAt: hoverSuggestAt,
  removeSuggestion,
  onSuggestMousedown,
} = useCommandSuggest({
  getTerm: () => term,
  containerRef,
  sendData: (data) => sendJson({ kind: "cmd", data }),
  getLocale: () => (locale.value === "zh-CN" ? "zh-CN" : "en-US") as Locale,
  isEnabled: () => termStore.commandSuggestEnabled,
  isSudoPromptActive: () => sudoArmed.value,
})

/** 发送 JSON 控制帧；连接不可用或发送失败时返回 false。 */
function sendJson(msg: unknown): boolean {
  if (!ws || ws.readyState !== WebSocket.OPEN) return false
  try {
    ws.send(JSON.stringify(msg))
    return true
  } catch {
    return false
  }
}

/**
 * 把任意输入字节注入本 tab 的 ws（不经过 term.onData）。
 * 给 broadcast fanout 用：作为目标 tab 收外部源 tab 的输入。
 * @returns ws 是否可用、字节是否已发出
 */
function sendInputToWs(data: string): boolean {
  return sendJson({ kind: "cmd", data })
}

/**
 * 向终端发送一条命令并执行（追加 \r）。
 * 供模板命令等外部调用方使用。
 */
function sendCommand(cmd: string) {
  sendJson({ kind: "cmd", data: cmd + "\r" })
}

/** 发送 ws 二进制帧（ZMODEM 协议字节载体；后端直通写入 PTY/SSH channel）。 */
function sendBinaryToWs(data: Uint8Array<ArrayBuffer>): boolean {
  if (!ws || ws.readyState !== WebSocket.OPEN) return false
  try {
    ws.send(data)
    return true
  } catch {
    return false
  }
}

// ===== ZMODEM（sz/rz）传输子系统 =====
// 在 writeToTerm 之前嗅探 ZMODEM 起始帧；会话期间接管输入/输出，
// 结束后自动恢复普通终端路径。仅 SSH 后端需要 zmodem_state 守卫帧。
const zmodem = useTerminalZmodem({
  writeToTerm,
  sendBinary: sendBinaryToWs,
  sendControl: (msg) => {
    sendJson(msg)
  },
  isSsh: () => props.tab.kind === "ssh",
  notify: (kind, content) => {
    message[kind](content)
  },
  t,
})

// 模板用顶层 ref(自动解包);zmodem 对象本身持有全部方法
const zmodemItems = zmodem.items
const zmodemBusy = zmodem.busy

// ===== 离线恢复状态浮层按钮 =====
const showReconnectBtn = ref(false)

// ===== 连接中状态浮层 =====
const currentStatus = ref<TermStatus>("connecting")
const showConnectingOverlay = ref(false)
let connectingOverlayTimer: number | null = null

// ===== 建连过程跟踪 =====
/** 本轮 ws 是否建立过会话（收到 ready）。区分"从未连上"与"连上后断开"：
 * 从未连上的失败保留标签页展示错误；每次 connectWs 开始时重置 */
let everConnected = false
/** 最近一次 fatal 帧的原文与错误码（从未连上的失败时用于全局提示） */
let lastFatalReason = ""
let lastFatalCode = ""
/** 会话建立后的中断原因码（session_end 帧）：心跳超时/服务器断开/网络错误/shell 退出 */
let lastSessionEndCode = ""
/** 建连阶段（SSH 由后端 progress 帧驱动；本地/串口/telnet 无阶段上报走默认文案） */
const progressStage = ref<"tcp" | "handshake" | "auth" | "shell">("tcp")
/** 建连已等待秒数：连接慢时回答"它是死了还是在努力" */
const connectElapsed = ref(0)
let connectElapsedTimer: number | null = null
/** 断开态输入是否已提示过：每个断开周期只提示一次，重连发起时重置 */
let deadInputHintShown = false
/** 远端 tmux 可用性（后端 shell 探测经 env 帧下发）：true/false = 探测成功，
 * null = 未知（堡垒机 / exec 失败或超时）。每次 connectWs 开始时重置 */
let tmuxInstalled: boolean | null = null

// ===== SSH 认证失败重试弹窗（密码过期 / 被修改后重新输入） =====
const authPromptVisible = ref(false)
const authPromptLabel = ref("")
const authPromptRetry = ref(false)
const authPasswordInput = ref("")
const authRememberPassword = ref(true)
const authSubmitting = ref(false)
/** 弹窗形态：password = 重新输入 SSH 密码；passphrase = 解码带口令私钥 */
const authPromptMode = ref<"password" | "passphrase">("password")
/** passphrase 模式下的原因提示（口令错误 / 密钥加密） */
const authPromptHint = ref("")
// 用户主动取消认证后，本轮断线不再自动重连，避免弹窗随退避反复出现
let authCancelledByUser = false

function showAuthPrompt(label: string) {
  // 提交后再次收到 auth_required：说明上一次密码错误
  if (authSubmitting.value) {
    authSubmitting.value = false
    authPromptRetry.value = true
  }
  authPromptMode.value = "password"
  authPromptHint.value = ""
  authPromptLabel.value = label
  authPasswordInput.value = ""
  authPromptVisible.value = true
}

function showPassphrasePrompt(label: string, hint: string) {
  if (authSubmitting.value) {
    authSubmitting.value = false
    authPromptRetry.value = true
  }
  authPromptMode.value = "passphrase"
  authPromptHint.value = hint
  authPromptLabel.value = label
  authPasswordInput.value = ""
  authPromptVisible.value = true
}

function submitAuthPassword() {
  if (!authPromptVisible.value || !authPasswordInput.value) return
  authSubmitting.value = true
  authPromptVisible.value = false
  sendJson({
    kind: "auth_response",
    password: authPasswordInput.value,
    remember: authRememberPassword.value,
  })
  authPasswordInput.value = ""
}

function cancelAuthPrompt() {
  if (!authPromptVisible.value && !authSubmitting.value) return
  authPromptVisible.value = false
  authSubmitting.value = false
  authCancelledByUser = true
  sendJson({ kind: "auth_cancel" })
}

// ===== SSH keyboard-interactive 认证（2FA/TOTP 等多因素逐条输入） =====
const kbPromptVisible = ref(false)
const kbLabel = ref("")
/** 设备/方法名（如 pam_google_authenticator），可为空 */
const kbName = ref("")
/** 服务器附带的说明文字，可为空 */
const kbInstructions = ref("")
/** 待用户输入的提示 [{prompt, echo}]（已自动应答项不含在内） */
const kbPrompts = ref<{ prompt: string; echo: boolean }[]>([])
/** 与 kbPrompts 按序对应的用户输入 */
const kbAnswers = ref<string[]>([])
const kbSubmitting = ref(false)
const kbRetry = ref(false)

function showKbPrompt(info: {
  label?: string
  name?: string
  instructions?: string
  prompts?: { prompt: string; echo: boolean }[]
}) {
  // 提交后再次收到 auth_kb_request：说明上一次应答未通过
  if (kbSubmitting.value) {
    kbSubmitting.value = false
    kbRetry.value = true
  }
  kbLabel.value = info.label ?? ""
  kbName.value = info.name ?? ""
  kbInstructions.value = info.instructions ?? ""
  kbPrompts.value = info.prompts ?? []
  kbAnswers.value = kbPrompts.value.map(() => "")
  kbPromptVisible.value = true
}

function submitKbAnswers() {
  if (!kbPromptVisible.value || kbPrompts.value.length === 0) return
  if (kbAnswers.value.some((a) => !a)) return
  kbSubmitting.value = true
  kbPromptVisible.value = false
  sendJson({ kind: "auth_kb_response", answers: kbAnswers.value })
}

function cancelKbPrompt() {
  if (!kbPromptVisible.value && !kbSubmitting.value) return
  kbPromptVisible.value = false
  kbSubmitting.value = false
  authCancelledByUser = true
  sendJson({ kind: "auth_cancel" })
}

// ===== SSH 主机密钥指纹确认（TOFU：首次连接/指纹变更） =====
const hostkeyVisible = ref(false)
const hostkeyInfo = ref<HostKeyInfo>({
  label: "",
  keyType: "",
  fingerprint: "",
  previous: null,
})
// 用户拒绝信任主机密钥后，本轮断线不再自动重连，避免弹窗随退避反复出现
let hostkeyDeclinedByUser = false

function showHostKeyConfirm(info: HostKeyInfo) {
  hostkeyInfo.value = info
  hostkeyVisible.value = true
}

function trustHostKey() {
  hostkeyVisible.value = false
  sendJson({ kind: "hostkey_response", trust: true })
}

function declineHostKey() {
  if (!hostkeyVisible.value) return
  hostkeyVisible.value = false
  hostkeyDeclinedByUser = true
  sendJson({ kind: "hostkey_response", trust: false })
}

function applyTheme() {
  if (!term) return
  const theme = termStore.getActiveTerminalTheme()
  term.options.theme = theme
  // 画布只在字符网格范围内绘制主题背景，网格外余量（容器宽 - cols×cell 宽）
  // 会露出应用底色，在终端主题色与窗口底色不同的主题/透明度组合下形成一条
  // 可见竖缝。把同一份主题背景（壁纸模式下为全透明，语义不变）涂在宿主层，
  // 让余量与网格区走同一份合成。
  terminalBackground.value = String(theme.background ?? "transparent")
}

function setStatus(
  status: TermStatus,
  meta?: { cause?: "user"; reason?: string; code?: string },
) {
  currentStatus.value = status
  emit("status-change", props.tab.key, status, meta)
  if (status === "connecting") {
    connectElapsed.value = 0
    if (connectElapsedTimer === null) {
      connectElapsedTimer = window.setInterval(() => {
        connectElapsed.value += 1
      }, 1000)
    }
    if (connectingOverlayTimer === null) {
      connectingOverlayTimer = window.setTimeout(() => {
        if (currentStatus.value === "connecting") {
          showConnectingOverlay.value = true
        }
        connectingOverlayTimer = null
      }, 300)
    }
  } else {
    if (connectElapsedTimer !== null) {
      window.clearInterval(connectElapsedTimer)
      connectElapsedTimer = null
    }
    if (connectingOverlayTimer !== null) {
      window.clearTimeout(connectingOverlayTimer)
      connectingOverlayTimer = null
    }
    showConnectingOverlay.value = false
  }
}

/** 连接失败提示里的原因文案：优先错误码 i18n，其次后端原文，最后通用兜底 */
function connectFailReason(): string {
  if (lastFatalCode && te(`terminal.fatalCodes.${lastFatalCode}`)) {
    return t(`terminal.fatalCodes.${lastFatalCode}`)
  }
  if (lastFatalReason) return lastFatalReason
  return t("terminal.connectFailedUnknown")
}

const connectingLabel = computed(() => {
  const kind = props.tab.kind
  if (kind === "local") return t("terminal.connectingLocal")
  if (kind === "serial") return t("terminal.connectingSerial")
  if (kind === "telnet") return t("terminal.connecting")
  // SSH：按后端 progress 帧切换分阶段文案（tcp → handshake → auth → shell）
  return t(`terminal.progress.${progressStage.value}`)
})

/** 已等待秒数只在远程 SSH 连接且超过 3 秒后展示，避免快连场景闪一下 */
const showConnectElapsed = computed(() => {
  const kind = props.tab.kind
  return (
    connectElapsed.value >= 3 &&
    kind !== "local" &&
    kind !== "serial" &&
    kind !== "telnet"
  )
})

const connectingTarget = computed(() => {
  const tab = props.tab
  if (tab.kind === "local") {
    return tab.shell ? `Local · ${tab.shell}` : "Local"
  }
  if (tab.kind === "serial") return null
  const info = tab.hostInfo
  if (!info) return tab.title
  const user = info.username ? `${info.username}@` : ""
  const port = info.port && info.port !== "22" ? `:${info.port}` : ""
  return `${user}${info.addr}${port}`
})

function clearHeartbeat() {
  if (heartbeatTimer !== null) {
    window.clearInterval(heartbeatTimer)
    heartbeatTimer = null
  }
}

function startHeartbeat() {
  clearHeartbeat()
  heartbeatTimer = window.setInterval(() => {
    if (ws && ws.readyState === WebSocket.OPEN) {
      try {
        ws.send(JSON.stringify({ kind: "ping" }))
      } catch {
        // ignore
      }
    }
  }, 30_000)
}

function safeFit() {
  if (!fitAddon || !term) return
  const prevRows = term.rows
  try {
    fitAddon.fit()
  } catch {
    // 容器尺寸为 0 时 fit 会抛错，忽略
    return
  }
  // rows 增加（窗口最大化 / 还原到大尺寸）时主动滚到底。
  // 背景：开启 windowsPty 后 xterm 关闭自身 reflow，rows 增加时不会把 scrollback
  // 里的旧内容拉回 viewport，而是在 viewport 底部留出空白行——视觉上就是"最大化
  // 后底部多了一大片空、光标卡在中间偏上"。手动 scrollToBottom 把空白挤到顶部，
  // 光标贴底，这才是用户期望的"展开向下扩"行为。
  if (term.rows > prevRows) {
    try {
      term.scrollToBottom()
    } catch {
      // ignore
    }
  }
}

let lastSentCols = 0
let lastSentRows = 0

function sendResize() {
  if (!term) return
  const cols = term.cols
  const rows = term.rows
  // 去重：同样的尺寸不重复发。ConPTY 对反复传同尺寸/震荡尺寸敏感，PowerShell 一侧
  // 会出现 prompt 重绘与 xterm 渲染缓冲脱节、最大化-还原后光标错位。
  if (cols === lastSentCols && rows === lastSentRows) return
  if (sendJson({ kind: "resize", cols, rows })) {
    lastSentCols = cols
    lastSentRows = rows
  }
}

let fitRaf: number | null = null
let fitFocusAfter = false

/**
 * 统一的 rAF 节流 fit 入口：ResizeObserver / window.resize / Tauri onResized
 * 三条路径在一帧内无论触发多少次，最多只执行一次 fit。
 *
 * 最大化/还原动画期间这些事件源高频触发，若不收敛，终端会在一帧内被 fit 多次
 * （DOM 测量 + xterm reflow + WebGL 画布重建），是窗口缩放卡顿的主因。
 *
 * 只调用 fit；让 fit 内部的 cols/rows 变化驱动 term.onResize → sendResize。
 * 注意 *不要* 在这里强制 sendResize：ConPTY 对短时间内反复传同一尺寸/震荡尺寸非常敏感，
 * 重复或冗余的 resize 会让 PowerShell 的 prompt 重绘与 xterm 已渲染缓冲脱节，
 * 出现 "最大化-还原后输入位置错乱"。
 */
function scheduleFit(focusAfter = false) {
  if (focusAfter) fitFocusAfter = true
  if (fitRaf !== null) return
  fitRaf = window.requestAnimationFrame(() => {
    fitRaf = null
    // 容器尺寸可能已变化，先按新宽度收敛 gutter（再 fit，让 fit 用上最新 margin）
    timestamps?.refreshWidth()
    safeFit()
    // 最大化/最小化/还原后重新聚焦当前 tab，避免窗口控件抢走光标导致下一次输入无响应。
    // 仅激活 tab 才聚焦，否则后台 tab 的 TerminalView 会把焦点抢走。
    if (fitFocusAfter && props.active) term?.focus()
    fitFocusAfter = false
  })
}

/** 窗口最大化/还原/全屏/DPI 切换时调用（浏览器 window.resize 兜底路径）。 */
function onWindowResize() {
  scheduleFit(true)
}

async function readClipboard(): Promise<string> {
  // 优先走 Tauri clipboard-manager 插件（Rust 端直读 NSPasteboard / Win clipboard），
  // 这样 macOS WKWebView 不会弹"允许粘贴"系统提示，触摸板右键也能拿到内容
  // （WKWebView 下 navigator.clipboard.readText 对触摸板右键不算 user activation，会静默返回空串）。
  try {
    const text = await pasteText()
    if (typeof text === "string") return text
  } catch {
    // 剪贴板不可用或权限被拒
  }
  try {
    if (navigator.clipboard?.readText) {
      return await navigator.clipboard.readText()
    }
  } catch {
    // ignore
  }
  return ""
}

async function writeClipboard(text: string) {
  if (!text) return
  try {
    await copyText(text)
    return
  } catch {
    // ignore
  }
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text)
    }
  } catch {
    // ignore
  }
}

function pasteToTerminal(text: string) {
  if (!text || !term) return
  // 剪贴板文本可能混有字面 ESC 字节（复制自带色输出/日志/堡垒机页面），随回显被
  // xterm 当 SGR/CSI 解释后，粘贴内容会被反显/改色成看不清的色块；先剥掉全部
  // 转义序列只留纯文本（\r \n \t 保留）。
  const clean = sanitizePastedText(text)
  if (!clean) return
  // 必须经 term.paste() 而非直接 sendJson 裸发剪贴板原文：xterm 会把 \r?\n 规范化
  // 为 \r（CRLF 裸发到 vim 会 \r、\n 各换一行，多出空行），并在远端开启 bracketed
  // paste 时加 200/201 包裹（防 autoindent 重排缩进）。发送仍走 onData -> WS，与键盘一致。
  term.paste(clean)
}

/* ---------- OS 拖文件到终端 → 填充路径 ----------
 * 原生 drag-drop handler 开启后 HTML5 drop 不再触发，路径由 useFileDropBridge
 * 监听 tauri://drag-drop 拿到（wry 原生层读真实路径），经落点路由以
 * ashell-drop CustomEvent 回到这里，直接 paste 即可。
 * 断开态粘贴走 onData 的统一兜底（deadInputHint），此处无需额外守卫。 */

/** 含这些字符的路径插入时包双引号：空格必包（Windows Terminal 惯例），
 *  其余为 POSIX shell 元字符，防远端 bash 把路径当语法解析 */
const TERM_PATH_QUOTE_RE = /[\s"'`$;&|()<>*?#]/

function formatPathsForTerminal(paths: string[]): string {
  return paths.map((p) => (TERM_PATH_QUOTE_RE.test(p) ? `"${p}"` : p)).join(" ")
}

function onDroppedPaths(e: Event) {
  const paths = (e as CustomEvent<{ paths: string[] }>).detail?.paths
  if (!paths || paths.length === 0 || !term) return
  pasteToTerminal(formatPathsForTerminal(paths))
}

/* 桌面端原生 drag-drop handler 拦截一切拖拽（HTML5 事件不再触发），此处理器
 * 仅在浏览器访问的 Web 形态生效：阻止浏览器对拖入文件的默认行为（打开/跳转） */
function onTermFileDrop(e: DragEvent) {
  e.preventDefault()
}

/** copyOnSelect 剪贴板写入的尾随防抖定时器 */
let copyOnSelectTimer: number | null = null

/**
 * 选区变化回调。拖拽选择期间 xterm 每次 mousemove 都触发本回调：
 * - AI 按钮显隐用 O(1) 的 hasSelection() 判断（显示/隐藏主路径在 onMouseUp，这里只是兜底），
 *   不能在这里做全量 getSelection() —— 那是 O(选区大小) 的逐行序列化，大选区拖动会发涩。
 * - copyOnSelect 的剪贴板写入防抖 200ms：选区停止变化后才序列化并写一次剪贴板
 *   （Tauri IPC），否则拖动全程每次 mousemove 都发一次跨进程写。
 */
function onSelectionChange() {
  if (!term) return
  if (!term.hasSelection()) {
    aiButtonVisible.value = false
  }
  const action = termStore.leftClickAction
  if (action !== "copyOnSelect" && action !== "copyAndMiddlePaste") return
  if (copyOnSelectTimer !== null) window.clearTimeout(copyOnSelectTimer)
  copyOnSelectTimer = window.setTimeout(() => {
    copyOnSelectTimer = null
    if (!term) return
    const sel = term.getSelection()
    if (sel) void writeClipboard(sel)
  }, 200)
}

async function onContextMenu(e: MouseEvent) {
  const action = termStore.rightClickAction
  if (action === "contextMenu") {
    // 放行 webview 默认菜单；stopPropagation 阻止 main.ts 里的全局 preventDefault
    e.stopPropagation()
    return
  }
  e.preventDefault()
  if (action === "none") return
  if (!term) return
  if (action === "smart") {
    const sel = term.getSelection()
    if (sel) {
      await writeClipboard(sel)
      term.clearSelection()
      return
    }
    const text = await readClipboard()
    pasteToTerminal(text)
    return
  }
  // action === "paste"
  const text = await readClipboard()
  pasteToTerminal(text)
}

/**
 * xterm 按键预处理器：终端复制/粘贴快捷键（可在设置的「快捷键」Tab 自定义，
 * 默认为终端惯例键位 Ctrl+Shift+C / Ctrl+Shift+V）。
 * - 有选区时 Ctrl+C = 复制（吞掉不发 ^C）；无选区时照常透传 SIGINT（此条固定不可配，
 *   避免与 SIGINT 语义冲突）
 * 返回 false 只让 xterm 跳过处理，不会阻止 WebView 默认行为——所以凡是
 * 被消费的分支必须显式 preventDefault()，否则原生 paste 事件会再贴一次
 * 造成内容重复。
 */
function onTermCustomKey(ev: KeyboardEvent): boolean {
  if (ev.type !== "keydown") return true
  if (keybindingStore.recording) return true
  // 复制 / 粘贴：按用户配置的键位匹配（null = 未绑定则透传）
  if (matchesBinding(keybindingStore.getBinding("term.copy"), ev)) {
    if (term?.hasSelection()) {
      void writeClipboard(term.getSelection())
      term.clearSelection()
    }
    ev.preventDefault()
    return false
  }
  if (matchesBinding(keybindingStore.getBinding("term.paste"), ev)) {
    ev.preventDefault()
    void readClipboard().then(pasteToTerminal)
    return false
  }
  // sudo 待填充状态的确认键 Ctrl+Enter：强置信命中时与回车等效（键盘
  // 备选），弱置信命中时是除点击提示条外唯一的键盘确认方式（见 onData
  // 内的待填充分支注释）。吞掉按键不发往 PTY
  if (
    sudoArmed.value &&
    ev.ctrlKey &&
    !ev.shiftKey &&
    !ev.altKey &&
    !ev.metaKey &&
    ev.key === "Enter" &&
    !ev.isComposing
  ) {
    ev.preventDefault()
    disarmSudo()
    sendJson({ kind: "sudo_fill" })
    return false
  }
  if (ev.ctrlKey || ev.metaKey || ev.altKey || ev.shiftKey) return true
  // 断开态回车重连：重连入口可见（closed/error/离线恢复）且无认证/主机密钥弹窗时，
  // 无修饰键 Enter 等价于点击"重新连接"按钮。拦截 keydown 而非 onData：
  // 粘贴含换行的文本不会产生 keydown，避免粘贴内容误触重连；
  // isComposing 排除输入法确认键。自动重连退避中按 Enter 即取消等待、立即重试
  // （reconnect 内部会 cancelAutoReconnect）
  if (
    ev.key === "Enter" &&
    !ev.isComposing &&
    showReconnectBtn.value &&
    currentStatus.value !== "connecting" &&
    !authPromptVisible.value &&
    !hostkeyVisible.value &&
    !kbPromptVisible.value
  ) {
    ev.preventDefault()
    void reconnect()
    return false
  }
  if (ev.key.toLowerCase() === "c" && term?.hasSelection()) {
    ev.preventDefault()
    void writeClipboard(term.getSelection())
    term.clearSelection()
    return false
  }
  return true
}

async function onAuxClick(e: MouseEvent) {
  if (e.button !== 1) return
  const action = termStore.leftClickAction
  if (action !== "copyAndMiddlePaste" && action !== "middlePasteOnly") return
  e.preventDefault()
  const text = await readClipboard()
  pasteToTerminal(text)
}

function onWheel(e: WheelEvent) {
  if (!(e.ctrlKey || e.metaKey)) return
  if (e.deltaY === 0) return
  e.preventDefault()
  const delta = e.deltaY < 0 ? 1 : -1
  termStore.setFontSize(termStore.fontSize + delta)
}

function applyTermOptions() {
  if (!term) return
  term.options.fontSize = termStore.fontSize
  term.options.fontFamily = termStore.fontFamily
  term.options.cursorStyle = termStore.cursorStyle
  term.options.cursorBlink = termStore.cursorBlink
  term.options.cursorWidth = termStore.cursorWidth
  // 下划线光标粗细经 CSS 变量传给 DOM 渲染器回退路径的覆盖规则（见文件末尾
  // 全局样式）；WebGL 路径由 updateCursor 包装实时读 store，不经过此变量
  containerRef.value?.style.setProperty(
    "--ashell-cursor-underline-width",
    `${termStore.cursorWidth}px`,
  )
  installCursorBlinkGuard()
  safeFit()
}

/**
 * 拦截 shell 发出的关闭光标闪烁的转义序列。
 *
 * 本地 shell（尤其是 zsh + p10k / oh-my-zsh 主题）启动时常发
 * DECSCUSR（ESC[2 q = steady block）或 DEC private mode（ESC[?12l
 * = disable blink）来关闭光标闪烁，覆盖用户在设置中
 * 开启的 cursorBlink。这里在 xterm parser 层拦截这些序列：
 *
 * - ESC[?12l（关闭闪烁）：当 cursorBlink=true 时吞掉
 * - ESC[N q（DECSCUSR）：将 steady 变体（2/4/6）转为
 *   对应的 blinking 变体（1/3/5），保留形状选择但强制闪烁
 *
 * vim 等应用在 cursorBlink=false 时仍可正常设置 steady 光标。
 *
 * 只注册一次：xterm 的 registerCsiHandler 是追加进数组、不去重的，而
 * applyTermOptions 会随字体设置变化高频触发（Ctrl+滚轮缩放），重复注册
 * 会让 parser handler 列表无界增长。回调内部动态读取 termStore.cursorBlink，
 * 设置变化无需重注册。
 */
let cursorGuardInstalled = false

function installCursorBlinkGuard() {
  if (!term || cursorGuardInstalled) return
  cursorGuardInstalled = true
  const t = term

  // 拦截 ESC[?12l（disable cursor blink）
  t.parser.registerCsiHandler(
    { intermediates: "", prefix: "?", final: "l" },
    (params) => {
      if (params[0] === 12 && termStore.cursorBlink) {
        return true // swallow
      }
      return false
    },
  )

  // 拦截 DECSCUSR ESC[{n} q：将 steady 变体转为 blinking
  // 必须返回 true 吞掉原序列，否则 xterm 默认 handler 会用
  // 原始参数（steady）再次关闭 blink。
  t.parser.registerCsiHandler(
    { intermediates: "", prefix: "", final: "q" },
    (params) => {
      if (!termStore.cursorBlink) return false
      const n = params[0] ?? 0
      if (n === 2) {
        t.options.cursorStyle = "block"
        t.options.cursorBlink = true
        return true
      }
      if (n === 4) {
        t.options.cursorStyle = "underline"
        t.options.cursorBlink = true
        return true
      }
      if (n === 6) {
        t.options.cursorStyle = "bar"
        t.options.cursorBlink = true
        return true
      }
      return false // 0/1/3/5 已是 blinking 变体，交给默认 handler
    },
  )
}

/**
 * 加粗 WebGL 渲染器的下划线光标。
 *
 * addon-webgl 把 underline 光标画成单元格底部一条 dpr 设备像素（即 1 CSS px）
 * 高的矩形，高度硬编码且没有暴露任何配置项，实际观感过细、几乎看不见；bar
 * 光标有 cursorWidth 可调，underline 没有对应选项。
 *
 * 这里包装 RectangleRenderer.updateCursor（私有 API，所有光标绘制的必经单一
 * 入口）：绘制前把传入模型的 dpr 抬到 cursorWidth 倍设备像素（= cursorWidth
 * CSS px，实时读 store，与竖线光标宽度共用同一设置），block/bar/outline 不
 * 受影响。两点关键：
 * - 必须挂钩绘制入口本身。渲染帧先 updateCursor 绘制、后 _updateModel 更新
 *   模型，且光标对象跨帧复用；改模型（或包装 _updateModel）赶不上本次绘制。
 * - 必须传浅拷贝、不能原地改模型：光标对象会跨帧复用，原地翻倍会逐帧累积。
 *
 * _rectangleRenderer 是懒注入引用，loadAddon 返回时可能尚未就绪，用 rAF
 * 有界重试；渲染器实例在 webgl 重载后会重建，loadWebgl 是唯一挂载点，每次
 * 加载后需重新调用。内部结构变化时静默放弃，仅退回原来的 1px 细线。
 * 升级 addon-webgl 后需检查 _renderService/_rectangleRenderer 是否变化。
 */
function thickenWebglUnderlineCursor() {
  if (!term) return
  const t = term
  let attempts = 0
  const tryInstall = () => {
    if (attempts++ > 120) return
    const core = (t as unknown as {
      _core?: {
        _renderService?: {
          // xterm 6 的 RenderService 以懒引用持有渲染器（_renderer.value）
          _renderer?: { value?: unknown } | unknown
        }
      }
    })._core
    const service = core?._renderService as
      | { _renderer?: { value?: Record<string, unknown> } }
      | undefined
    const renderer =
      service?._renderer?.value ?? (service?._renderer as Record<string, unknown> | undefined)
    const rect = (
      renderer as { _rectangleRenderer?: { value?: Record<string, unknown> } } | undefined
    )?._rectangleRenderer?.value
    if (!rect) {
      requestAnimationFrame(tryInstall)
      return
    }
    if (rect.__underlineCursorThickened) return
    if (typeof rect.updateCursor !== "function") return
    rect.__underlineCursorThickened = true
    const originalUpdateCursor = (rect.updateCursor as (m: unknown) => void).bind(rect)
    rect.updateCursor = (model: unknown) => {
      const cursor = (model as { cursor?: { style?: string; dpr?: number } } | undefined)?.cursor
      if (cursor?.style === "underline" && typeof cursor.dpr === "number" && cursor.dpr > 0) {
        // 实时读 store：粗细设置变化无需重装包装；下限 1 = xterm 原生 1px
        const thickness = Math.max(CURSOR_WIDTH_MIN, termStore.cursorWidth)
        originalUpdateCursor({
          ...(model as Record<string, unknown>),
          cursor: { ...cursor, dpr: cursor.dpr * thickness },
        })
        return
      }
      originalUpdateCursor(model)
    }
  }
  tryInstall()
}

/**
 * 解析 shell 的 cwd 上报序列并上抛 cwd-change（驱动本地文件抽屉目录跟随）。
 *
 * - OSC 9;9;<path>（ConEmu 风格）：本地 PTY 后端按 shell 注入（PowerShell 包
 *   prompt 函数 / cmd 改 PROMPT 环境变量 / bash 挂 PROMPT_COMMAND / zsh 走
 *   ZDOTDIR 垫片），每次出提示符上报当前目录。
 * - OSC 7（file:// URI 风格）：兼容用户自行配置的 shell 集成（如 bash/zsh 的
 *   osc7 插件），SSH 会话若也上报则由上层自行决定是否消费。
 *
 * 两个 handler 都返回 false：不吞序列，xterm 默认对未知 OSC 无动作。
 * 只注册一次：registerOscHandler 是追加不去重的，term 在组件生命周期内
 * 只建一次，与 installCursorBlinkGuard 同款兜底以防未来重复调用。
 */
let cwdReporterInstalled = false

function installCwdReporter() {
  if (!term || cwdReporterInstalled) return
  cwdReporterInstalled = true
  term.parser.registerOscHandler(9, (data) => {
    if (!data.startsWith("9;")) return false
    // ConEmu 允许路径带引号；去掉首尾引号后原样上报（Windows 反斜杠保留）
    const raw = data.slice(2).trim().replace(/^"(.*)"$/, "$1")
    if (raw) emit("cwd-change", props.tab.key, raw)
    return false
  })
  term.parser.registerOscHandler(7, (data) => {
    // file://[host]/path -> /path；Windows 盘符 "/C:/x" 归一为 "C:/x"
    const s = data.trim()
    if (!s.startsWith("file://")) return false
    let path = s.substring(7)
    const slash = path.indexOf("/")
    if (slash < 0) return false
    path = path.substring(slash)
    try {
      path = decodeURIComponent(path)
    } catch {
      // 非法百分号编码：保留原文
    }
    if (/^\/[a-zA-Z]:\//.test(path)) path = path.substring(1)
    if (path) emit("cwd-change", props.tab.key, path)
    return false
  })
}

/**
 * 覆盖 xterm Viewport._sync：在 alternate screen 上对 onScroll 触发的 _sync 加 rAF 节流。
 *
 * 问题：bufferService.onScroll 直接调用 _sync()（onResize / onBufferActivate 走
 * queueSync 的 rAF 节流，唯独 onScroll 不走），TUI 底部频繁输出时每次 buffer scroll
 * 都立即触发 setScrollDimensions -> Scrollable.onScroll -> 滚动条 render/reveal 循环，
 * 造成垂直抖动。
 *
 * 方案：alternate screen 上，ydisp === undefined（来自 onScroll 无参调用）时改走
 * 自定义 rAF 节流，一帧内多次 scroll 合并为一次；ydisp !== undefined（来自 queueSync
 * 的 rAF 回调）时直接执行，不阻断正常同步。normal screen 走原始 _sync。
 *
 * 通过 term._core 访问 xterm 内部 API。
 * 升级 xterm 7.x 后需检查 _viewport._sync 的内部结构是否变化。
 */
function installAltScreenScrollFix() {
  if (!term) return
  const core = (term as unknown as {
    _core?: {
      _viewport?: {
        _sync: (ydisp?: number) => void
      }
    }
  })._core

  const viewport = core?._viewport
  if (!viewport) return

  const originalSync = viewport._sync.bind(viewport)
  let scrollRaf: number | null = null

  // 安全包装：_renderService 在终端初始化/销毁期间可能处于不一致状态，
  // dimensions getter 会抛 TypeError。原始 _sync 的 !this._renderService guard
  // 只检查引用是否为 falsy，不覆盖对象存在但内部 renderer 未就绪的情况。
  function safeSync(ydisp?: number) {
    try {
      originalSync(ydisp)
    } catch {
      // ignore
    }
  }

  viewport._sync = function (ydisp?: number) {
    if (!term || term.buffer.active.type !== "alternate") {
      safeSync(ydisp)
      return
    }
    // ydisp !== undefined: 来自 queueSync 的 rAF 回调，直接执行
    if (ydisp !== undefined) {
      if (scrollRaf !== null) {
        cancelAnimationFrame(scrollRaf)
        scrollRaf = null
      }
      safeSync(ydisp)
      return
    }
    // ydisp === undefined: 来自 bufferService.onScroll，走 rAF 节流
    if (scrollRaf !== null) return
    scrollRaf = requestAnimationFrame(() => {
      scrollRaf = null
      safeSync()
    })
  }
}

// ===== Addon 生命周期 =====

function loadWebgl() {
  if (!term || webglAddon) return
  // 半透明背景下停用 WebGL（壁纸开启 / 窗口透明度 <100%）：WebGL 画布对主题
  // 背景多层叠加且只覆盖字符网格，会让终端区比面板更浑浊、网格外露底色，
  // 破坏窗口透明与亚克力效果。统一回退 DOM 渲染器：它只为显式背景色的单元格
  // 绘制背景，默认背景由窗口 CSS 层（--ashell-bg-alpha）呈现，与面板同源；
  // 反显内容的前景由其 opaque(background) 规则保证可读。
  if (termStore.wallpaperUrl || termStore.windowOpacity < 1) return
  try {
    const addon = new WebglAddon()
    // GPU 上下文丢失（如外接显示器切换、长时间休眠、驱动崩溃）时及时 dispose，
    // 让 xterm 自动回退到 DOM 渲染器；不处理会留一片黑画布直到刷新页面。
    addon.onContextLoss(() => {
      try {
        addon.dispose()
      } catch {
        // ignore
      }
      if (webglAddon === addon) webglAddon = null
    })
    term.loadAddon(addon)
    // 下划线光标在 addon-webgl 里硬编码 1px，包一层加粗到 2px（见函数说明）
    thickenWebglUnderlineCursor()
    webglAddon = addon
  } catch (e) {
    // 老 WebKit / 受限 GPU 环境会抛错，无声回退
    console.warn("[ashell] failed to enable WebGL renderer:", e)
    webglAddon = null
  }
}

function disposeWebgl() {
  if (!webglAddon) return
  try {
    webglAddon.dispose()
  } catch {
    // ignore
  }
  webglAddon = null
}

function loadWebLinks() {
  if (!term || webLinksAddon) return
  // 链接被点击时统一经 openExternal：桌面走 Tauri opener → 系统默认浏览器，
  // 避免 Tauri/wry 默认 window.open 在当前 scope 下被静默吞掉；Web 端开新标签页。
  webLinksAddon = new WebLinksAddon((event, uri) => {
    event.preventDefault()
    try {
      openExternal(uri)
    } catch (err) {
      console.error(t("common.openLinkFailed"), err)
    }
  })
  term.loadAddon(webLinksAddon)
}

function disposeWebLinks() {
  if (!webLinksAddon) return
  try {
    webLinksAddon.dispose()
  } catch {
    // ignore
  }
  webLinksAddon = null
}

function loadUnicode11() {
  if (!term || unicode11Addon) return
  unicode11Addon = new Unicode11Addon()
  term.loadAddon(unicode11Addon)
  term.unicode.activeVersion = "11"
}

function disposeUnicode11() {
  if (!unicode11Addon || !term) return
  // 切回默认 Unicode 6 表后再 dispose addon
  term.unicode.activeVersion = "6"
  try {
    unicode11Addon.dispose()
  } catch {
    // ignore
  }
  unicode11Addon = null
}

function loadLigatures() {
  if (!term || ligaturesAddon) return
  ligaturesAddon = new LigaturesAddon()
  term.loadAddon(ligaturesAddon)
  // ligatures 启用时 webgl 的字形 atlas 已经按"无连字"生成；必须重建 webgl 才能让
  // OpenType 连字 feature 落到贴图上（这个交互在 xterm 官方 demo 里也是同样处理）。
  if (webglAddon) {
    disposeWebgl()
    loadWebgl()
  }
}

function disposeLigatures() {
  if (!ligaturesAddon) return
  try {
    ligaturesAddon.dispose()
  } catch {
    // ignore
  }
  ligaturesAddon = null
  // 同样需要让 webgl 重建一次贴图，回退到无连字的字形 atlas
  if (webglAddon) {
    disposeWebgl()
    loadWebgl()
  }
}

/** 懒加载 SerializeAddon。仅在导出会话时调用。 */
function ensureSerializeAddon(): SerializeAddon | null {
  if (!term) return null
  if (serializeAddon) return serializeAddon
  const addon = new SerializeAddon()
  term.loadAddon(addon)
  serializeAddon = addon
  return addon
}

/** 由父组件触发：把当前终端缓冲区导出为带 ANSI 颜色的字符串。 */
function serializeSession(): string {
  const addon = ensureSerializeAddon()
  if (!addon) return ""
  return addon.serialize()
}

function onContainerKeydown(e: KeyboardEvent) {
  // 命令建议弹窗的导航/接受/关闭按键拦截
  if (onSuggestKeydown(e)) return
  // 搜索快捷键：从 keybinding store 读取当前绑定进行匹配。
  // 放在容器层级捕获，避免被 xterm 拦走。
  if (matchesBinding(keybindingStore.getBinding("search.toggle"), e)) {
    if (!termStore.searchHotkeyEnabled) return
    if (keybindingStore.recording) return
    e.preventDefault()
    e.stopPropagation()
    openSearchBar()
  }
}

/**
 * 拦截 composition 会话期间的普通字符 keydown（中文输入法路径）。
 *
 * xterm 6.0.0 的 CompositionHelper.keydown 在 isComposing 时遇到非特殊键
 * （非 CapsLock / 229 / Shift / Ctrl / Alt）会立即 _finalizeComposition(false)
 * 提前提交当前 marked text。中文输入法整句 composition 期间若字符 keydown
 * 以普通键码到达，会被它提前打断并绕过下方 onCompositionEndCapture 的提交接管，
 * 造成拼音/候选泄漏。这里在容器捕获阶段吞掉这些 keydown，让 composition
 * 完整走 compositionend 由接管逻辑一次性提交。
 *
 * 只拦 composition 会话期间（e.isComposing）的可打印字符键与空格；控制键
 * （方向键/Enter/Esc/退格）与修饰键组合放行，避免干扰候选窗导航与快捷键。
 * 英文联想输入法不走 composition（keyCode 229 路径），由 onImeKeydown 处理。
 */
function onCompositionKeydown(e: KeyboardEvent) {
  if (!e.isComposing) return
  if (e.ctrlKey || e.metaKey || e.altKey) return
  if (e.key === " " || e.key.length === 1) {
    e.stopPropagation()
  }
}

/**
 * 接管中文输入法 composition 提交。
 *
 * xterm 6.0.0 的 CompositionHelper 在 compositionend 时用 setTimeout(0) 异步读取
 * textarea.value 增量提交，且提交后不清空 textarea，快速连续输入时相邻
 * composition 事件与 setTimeout 竞争，marked text 切割错位、字符丢失。
 *
 * 提交文本来源：textarea.value（compositionend 时最完整），NBSP 还原 + 前导
 * 空格剥离后发送；value 为空时回退最后一次 compositionupdate 的 e.data
 * （个别输入法不派发 update、或联想 reflow 时 value 短暂不完整）。
 *
 * 注意不能用「剥空格后与 e.data 比对」做守卫：macOS WebKit 提交候选时不派发
 * 携带提交文本的 compositionupdate，最后一次 update 的 data 仍是拼音 marked
 * text（"nihao"），比对永远不等，守卫形同虚设（Windows Chromium 会补发带
 * 提交文本的 update，故彼处可用）。
 *
 * 发送走 term.input()（公开 API，与键盘输入同一 onData 通道），并清空
 * textarea.value：xterm 随后异步提交读到空串、自然不发，无双发；下一次
 * compositionstart 记录的起点也因 value 已清空而正确。
 *
 * 英文联想输入法不走 composition（keyCode 229 + input 事件路径），
 * 由 onImeKeydown / onTextInputCapture 处理。
 */
let lastCompositionText = ""
/** compositionstart → compositionend 之间为 true，是本侧维护的会话状态，不依赖事件标志。 */
let compositionSessionActive = false

function onCompositionStartCapture() {
  compositionSessionActive = true
  lastCompositionText = ""
}

function onCompositionUpdateCapture(e: CompositionEvent) {
  // e.data 与 value 同样可能含 NBSP（组词空格），先做一致还原，保证末尾比对成立
  lastCompositionText = (e.data ?? "").replace(/\u{a0}/gu, " ")
}

function onCompositionEndCapture() {
  if (!term) return
  compositionSessionActive = false
  const ta = term.textarea
  // value 优先：实测日志显示输入法联想 reflow 时 e.data 会回退（"ce"→"c"），
  // 而 textarea.value 不回退、compositionend 时最完整；data 仅作 value 为空时的回退。
  const raw = ta ? ta.value : ""
  // macOS 拼音把空格键编码成 NBSP（U+00A0）：组词里出现在 marked text 中，
  // 空格确认候选时还会落在 value 首部。统一先还原成 U+0020（全角空格 U+3000
  // 属于刻意输入，不动）。
  const normalized = raw.replace(/\u{a0}/gu, " ")
  // 前导空格一律剥离，不设比对守卫：composition 提交串（候选词/整句/回退的
  // 原拼音或原文）不可能以 ASCII 空格开头，value 首部的前导空格只会是确认键
  // 被透传的默认插入——Windows 实测 " 你"、"  你"，macOS 同样存在（后端日志
  // data=" 你好"，敲 echo "" 后引号间切中文打 nihao 空格确认）。刻意输入的
  // 半角空格不走 composition（空组合时输入法不接管，走 keypress 通道），不受影响。
  let text = normalized.replace(/^ +/, "")
  if (!text) {
    text = lastCompositionText.replace(/^ +/, "")
  }
  if (ta) ta.value = ""
  lastCompositionText = ""
  if (text) {
    term.input(text)
  }
}

/**
 * 输入法 keydown 拦截：keyCode 229 一律吞掉，不给 xterm 任何 229 处理机会。
 *
 * xterm 对「composition 尚未 start 的 229 keydown」（中文输入法首个按键，
 * e.key="Process"）会走 CompositionHelper.keydown → _handleAnyTextareaChanges
 * 的 setTimeout 异步 diff，抢在 compositionstart 之前把预编辑片段发给 shell
 * （实测 "ceshi" 的首字母 "c" 单独落进了 bash 命令行，用户被迫退格删字）。
 * 文本交付由 input 事件（onTextInputCapture）与 composition 接管
 * （onCompositionEndCapture）覆盖，无需 xterm 的 diff 路径。
 */
function onImeKeydown(e: KeyboardEvent) {
  if (e.keyCode !== 229) return
  e.stopPropagation()
}

/**
 * 接管 textarea 的 input 事件：英文联想输入法写入 textarea 时触发 insertText，
 * e.data 即本次插入的字符，同步发送并清空 value，绕开 xterm 的异步 diff 竞态。
 *
 * 普通键盘输入时字符已由 xterm 的 keypress 发送（_keyPressHandled=true），跳过
 * 避免双发；英文联想输入法 keydown 是 229、不产生 keypress（_keyPressHandled
 * 保持 false），才由这里接管。
 */
function onTextInputCapture(e: Event) {
  const ie = e as InputEvent
  if (!term) return
  // composition 会话存续期间（start→end 之间）textarea 的写入全部属于输入法，
  // 一律交给 onCompositionEndCapture 一次性提交。个别 WebKit 版本会把提交瞬间
  // 的 input 事件 isComposing 误报为 false，单看事件标志会漏拦，这里用
  // compositionstart/end 自己维护的会话状态兜底（提交后 value 已清空，end
  // 兜底读 lastCompositionText，不受影响）。
  if (compositionSessionActive) return
  if (ie.isComposing) return // composition 由 onCompositionEndCapture 接管
  if (ie.inputType !== "insertText") return
  const data = ie.data
  if (!data) return
  const core = (term as unknown as { _core?: { _keyPressHandled?: boolean } })._core
  if (core?._keyPressHandled) return
  const ta = term.textarea
  if (ta) ta.value = ""
  e.stopPropagation()
  term.input(data)
}

/** 自动重连退避上限（ms）。1s 起步指数退避：1s -> 2s -> 4s -> ... -> 30s 封顶。 */
const AUTO_RECONNECT_MAX_DELAY = 30_000
/** 自动重连连续失败止损上限：超过后停止重试并明确告知，不再无限循环刷屏 */
const AUTO_RECONNECT_MAX_ATTEMPTS = 10

function cancelAutoReconnect() {
  if (reconnectTimer !== null) {
    window.clearTimeout(reconnectTimer)
    reconnectTimer = null
  }
}

/**
 * 意外断线后安排自动重连。触发路径：
 * - socket.onclose（网络断开 / 服务端关闭 / 连接失败后必然跟随 close）
 * - connectWs 的建连失败分支（URL 构造失败、WebSocket 创建抛错）
 *
 * 不触发的路径：用户主动断开 / 关闭 tab / 手动重连（teardownWs 置空 onclose 且
 * 取消定时器）；本地 PTY shell 正常退出（onclose 里直接关 tab）。
 */
function scheduleAutoReconnect() {
  cancelAutoReconnect()
  if (disposed) return
  if (!termStore.autoReconnect) return
  // 与"断开自动关闭标签/窗口"策略互斥：标签马上要关了，重连没有意义，
  // 且重连定时器会随组件销毁失效。设置页选择关闭策略时会联动关掉此开关
  if (termStore.disconnectAction !== "keep") return
  if (props.tab.kind === "local") return
  // 止损：连续失败达到上限后停止（成功连接或手动重连会复位计数），
  // 明确告知用户而不是永远沉默地 30s 一轮刷红字
  if (reconnectAttempts >= AUTO_RECONNECT_MAX_ATTEMPTS) {
    term?.writeln(
      `\r\n\x1b[33m[ashell] ${t("terminal.autoReconnectStopped", { n: reconnectAttempts })}\x1b[0m`,
    )
    return
  }
  reconnectAttempts += 1
  const delay = Math.min(1000 * 2 ** (reconnectAttempts - 1), AUTO_RECONNECT_MAX_DELAY)
  term?.writeln(
    `\r\n\x1b[36m[ashell] ${t("terminal.autoReconnectWait", { sec: Math.round(delay / 1000), n: reconnectAttempts })}\x1b[0m`,
  )
  reconnectTimer = window.setTimeout(() => {
    reconnectTimer = null
    if (disposed) return
    void connectWs()
  }, delay)
}

/** 断开当前 ws 并置空事件回调，避免被替换的旧连接再触发 onclose 副作用或写终端。 */
function teardownWs() {
  cancelAutoReconnect()
  if (!ws) return
  try {
    ws.onmessage = null
    ws.onerror = null
    ws.onclose = null
    ws.onopen = null
    ws.close()
  } catch {
    // ignore
  }
  ws = null
}

/**
 * 组装 tmux 集成命令：`tmux new -A` 存在即 attach、不存在则新建。
 * 实现在 utils/tmux.ts（二期会话面板「接入」共用同一套转义规则）。
 */

/**
 * 连接就绪后注入初始命令（每次建连一次；PTY 会缓冲输入，shell 未出提示符也不丢字）。
 * 本地 tab 用启动设置的"本地终端初始命令"，在 ready 帧时注入；SSH tab 在 env 帧
 * （shell 探测完成）时注入：先 tmux 集成（远端确认未装则跳过并提示），后"连接后
 * 自动执行"——顺序保证后者在 tmux 会话内执行。
 */
function sendInitCommand() {
  if (props.tab.kind === "local") {
    const cmd = startupStore.localInitCommand.trim()
    if (cmd) sendCommand(cmd)
    return
  }
  if (props.tab.kind === "ssh") {
    const host =
      props.tab.hostId !== undefined
        ? hostStore.findHost(props.tab.hostId)
        : undefined
    if (host?.tmux_enabled) {
      if (tmuxInstalled === false) {
        // 探测确认远端没有 tmux：跳过注入（注入只会得到 command not found）
        term?.writeln(`\x1b[33m[ashell] ${t("terminal.tmuxMissing")}\x1b[0m`)
      } else {
        sendCommand(buildTmuxCommand(host.tmux_session))
      }
    }
    const cmd = host?.connect_command?.trim()
    if (cmd) sendCommand(cmd)
  }
}

async function connectWs(opts: { newSession?: boolean } = {}) {
  if (disposed) return
  // 防御性清理：正常调用方（onMounted / reconnect）此时 ws 应为 null
  teardownWs()
  showReconnectBtn.value = false
  // 新一轮建连：重置"是否建立过会话"与失败原因。
  // 重连失败按"从未连上"处理（保留标签页 + 错误提示），不视为会话被断开
  everConnected = false
  lastFatalReason = ""
  lastFatalCode = ""
  lastSessionEndCode = ""
  tmuxInstalled = null
  progressStage.value = "tcp"
  deadInputHintShown = false
  const isLocal = props.tab.kind === "local"
  const isTelnet = props.tab.kind === "telnet"
  const isSerial = props.tab.kind === "serial"
  if (!isLocal && (props.tab.hostId === undefined || props.tab.hostId === null)) {
    term?.writeln(`\x1b[31m[ashell] ${t("terminal.missingHostId")}\x1b[0m`)
    setStatus("error")
    showReconnectBtn.value = true
    return
  }

  // 等 ApiInfo 就绪
  if (!apiStore.ready) {
    try {
      await apiStore.init()
    } catch {
      // ignore，下方 buildXxxWsUrl 会再次尝试 getApiInfo
    }
  }

  const cols = term?.cols ?? 80
  const rows = term?.rows ?? 24

  let url: string
  try {
    if (isLocal) {
      url = await buildLocalTerminalWsUrl({
        sid: opts.newSession ? undefined : props.tab.sid,
        shell: props.tab.shell ?? undefined,
        shell_command: props.tab.shellCommand ?? undefined,
        initial_cwd: props.tab.initialCwd ?? undefined,
      })
    } else if (isTelnet) {
      url = await buildTelnetTerminalWsUrl(props.tab.hostId as number, {
        sid: opts.newSession ? undefined : props.tab.sid,
      })
    } else if (isSerial) {
      url = await buildSerialTerminalWsUrl(props.tab.hostId as number, {
        sid: opts.newSession ? undefined : props.tab.sid,
      })
    } else {
      url = await buildTerminalWsUrl(props.tab.hostId as number, {
        sid: opts.newSession ? undefined : props.tab.sid,
        cols,
        rows,
        // 连接时按「SFTP 远程栏目录跟随」全局开关声明上报：会话中途开启需重连生效
        cwd_report: startupStore.sftpCwdFollowEnabled || undefined,
      })
    }
  } catch (e) {
    term?.writeln(`\x1b[31m[ashell] ${t("terminal.wsUrlFailed", { error: String(e) })}\x1b[0m`)
    setStatus("error")
    showReconnectBtn.value = true
    scheduleAutoReconnect()
    return
  }

  if (disposed) return

  setStatus("connecting")
  let socket: WebSocket
  try {
    socket = new WebSocket(url)
  } catch (e) {
    term?.writeln(`\x1b[31m[ashell] ${t("terminal.wsOpenFailed", { error: String(e) })}\x1b[0m`)
    setStatus("error")
    showReconnectBtn.value = true
    scheduleAutoReconnect()
    return
  }
  socket.binaryType = "arraybuffer"
  ws = socket

  socket.onopen = () => {
    // 等待服务端推 ready
  }

  socket.onmessage = (event: MessageEvent) => {
    if (!term) return
    const data = event.data
    if (data instanceof ArrayBuffer) {
      // ZMODEM 嗅探入口:命中起始帧后由协议引擎接管,否则原样上屏
      zmodem.feedOutput(new Uint8Array(data))
      return
    }
    if (typeof data === "string") {
      try {
        const msg = JSON.parse(data) as {
          kind?: string
          sid?: string
          accepted?: boolean
          tier?: string
          tmux_installed?: boolean | null
        }
        if (msg.kind === "ready" && typeof msg.sid === "string") {
          emit("sid-ready", props.tab.key, msg.sid)
          everConnected = true
          setStatus("connected")
          // 认证重试成功：复位弹窗状态
          authSubmitting.value = false
          authPromptRetry.value = false
          kbSubmitting.value = false
          kbRetry.value = false
          authCancelledByUser = false
          hostkeyDeclinedByUser = false
          // 自动重连成功：清计数并提示（首次连接不计）
          if (reconnectAttempts > 0) {
            term?.writeln(`\x1b[32m[ashell] ${t("terminal.autoReconnected")}\x1b[0m`)
          }
          reconnectAttempts = 0
          cancelAutoReconnect()
          // 服务端可能采用了客户端建议的尺寸，确保再同步一次
          sendResize()
          startHeartbeat()
          // 连接就绪：注入本地终端初始命令。SSH 初始命令（tmux 集成 /
          // 主机连接后自动执行）等 env 帧（shell 探测完成）后再注入，
          // 以便远端未装 tmux 时跳过注入并提示
          if (props.tab.kind === "local") sendInitCommand()
          if (props.active) {
            requestAnimationFrame(() => term?.focus())
          }
          return
        }
        if (msg.kind === "progress") {
          // 建连阶段帧（tcp/handshake/auth/shell）：驱动连接中浮层的分阶段文案。
          // 必须在"未知帧写终端"兜底之前处理，否则会当文本打进终端
          const m = msg as { stage?: string }
          if (
            m.stage === "tcp" ||
            m.stage === "handshake" ||
            m.stage === "auth" ||
            m.stage === "shell"
          ) {
            progressStage.value = m.stage
          }
          return
        }
        if (msg.kind === "env") {
          // shell 探测结果帧（tmux 可用性；堡垒机/exec 失败或超时为 null）。
          // 同样必须在"未知帧写终端"兜底之前处理。SSH 初始命令的注入时点：
          // 注入行经 cmd 帧排队，中继循环启动后作为交互 channel 首笔数据
          // 写入 PTY，与探测完成时序天然衔接
          tmuxInstalled = msg.tmux_installed === true ? true : msg.tmux_installed === false ? false : null
          if (props.tab.kind === "ssh") sendInitCommand()
          return
        }
        if (msg.kind === "session_end") {
          // 会话建立后的断开原因帧：本地化写入终端，并随 status-change 透传给通知
          const m = msg as { code?: string }
          lastSessionEndCode = m.code ?? ""
          if (lastSessionEndCode && te(`terminal.sessionEndCodes.${lastSessionEndCode}`)) {
            const code = lastSessionEndCode
            // xterm 的 write 异步排队：此刻先到的数据帧（如退出时的 "logout\r\n"）
            // 可能尚未解析完，直接读 cursorX 拿到的是旧值。空 write 的回调按 FIFO
            // 在队列全部解析完后触发，作同步屏障后再按真实光标位决定是否换行：
            // 正常退出远端输出自带换行（光标已在行首），直接写不产生空行；
            // 异常断开常停在提示符行中，仍加 \r\n 避免提示拼在提示符后
            term?.write("", () => {
              const atLineStart = (term?.buffer.active.cursorX ?? 0) === 0
              term?.writeln(
                `${atLineStart ? "" : "\r\n"}\x1b[33m[ashell] ${t(`terminal.sessionEndCodes.${code}`)}\x1b[0m`,
              )
            })
          }
          return
        }
        if (msg.kind === "fatal") {
          const m = msg as { message?: string; code?: string }
          lastFatalReason = m.message ?? ""
          lastFatalCode = m.code ?? ""
          // 有分类码且已收录文案时优先 i18n（i18n 在前端做），否则展示后端原文
          const codeText =
            m.code && te(`terminal.fatalCodes.${m.code}`)
              ? t(`terminal.fatalCodes.${m.code}`)
              : null
          term?.writeln(
            `\r\n\x1b[31m[ashell] ${codeText ?? (m.message ?? t("terminal.connFatal"))}\x1b[0m`,
          )
          return
        }
        if (msg.kind === "auth_required") {
          const m = msg as { label?: string }
          term?.writeln(`\x1b[36m[ashell] ${t("terminal.authRequiredNotice")}\x1b[0m`)
          showAuthPrompt(m.label ?? "")
          return
        }
        if (msg.kind === "passphrase_required") {
          const m = msg as { label?: string; message?: string }
          term?.writeln(`\x1b[36m[ashell] ${t("terminal.passphraseRequiredNotice")}\x1b[0m`)
          showPassphrasePrompt(m.label ?? "", m.message ?? "")
          return
        }
        if (msg.kind === "auth_kb_request") {
          const m = msg as {
            label?: string
            name?: string
            instructions?: string
            prompts?: { prompt: string; echo: boolean }[]
          }
          term?.writeln(`\x1b[36m[ashell] ${t("terminal.kbRequiredNotice")}\x1b[0m`)
          showKbPrompt(m)
          return
        }
        if (msg.kind === "hostkey_confirm") {
          const m = msg as {
            label?: string
            key_type?: string
            fingerprint?: string
            previous?: string | null
          }
          term?.writeln(`\x1b[36m[ashell] ${t("terminal.hostKeyNotice")}\x1b[0m`)
          showHostKeyConfirm({
            label: m.label ?? "",
            keyType: m.key_type ?? "",
            fingerprint: m.fingerprint ?? "",
            previous: m.previous ?? null,
          })
          return
        }
        if (msg.kind === "banner") {
          // 服务器认证前横幅（RFC 4252 §5.4）：ssh CLI 在输密码前显示的欢迎/告警文本
          const m = msg as { text?: string }
          const text = (m.text ?? "").replace(/\r?\n/g, "\r\n")
          if (text) term.write(text.endsWith("\r\n") ? text : text + "\r\n")
          return
        }
        if (msg.kind === "pong") {
          return
        }
        if (msg.kind === "shell_respawned") {
          // 本地 PTY 控制台被子进程（如 opencode /exit）拆除后，后端已同会话重启 shell
          term?.write(`\r\n\x1b[33m[ashell] ${t("terminal.shellRespawned")}\x1b[0m\r\n`)
          return
        }
        if (msg.kind === "sudo_prompt") {
          armSudo(msg.tier !== "weak")
          return
        }
        if (msg.kind === "sudo_prompt_gone") {
          // 后端检测到待填充后有新输出：误报/回显瞬态，撤掉提示条
          disarmSudo()
          return
        }
        if (msg.kind === "sudo_fill_result") {
          // 后端已裁决（注入或拒绝）：无论如何退出待填充状态
          disarmSudo()
          return
        }
        // 兜底：未知 JSON 文本帧也写入终端
        writeToTerm(data)
      } catch {
        writeToTerm(data)
      }
      return
    }
    // Blob 等其他类型，尝试转 ArrayBuffer
    if (data instanceof Blob) {
      void data
        .arrayBuffer()
        .then((buf) => {
          if (term) zmodem.feedOutput(new Uint8Array(buf))
        })
        .catch(() => {
          // ignore
        })
    }
  }

  socket.onerror = () => {
    // 异常断开时 error 与 close 必然连发；会话已建立后上报权交给 onclose
    // （携带本地化 reason），避免同一次断开向 useTabs 发两次 status-change
    if (everConnected) return
    setStatus("error")
    showReconnectBtn.value = true
  }

  socket.onclose = (ev: CloseEvent) => {
    clearHeartbeat()
    resetTextProgress()
    disarmSudo()
    zmodem.reset()
    // 服务端断开时若认证弹窗还开着（如等待超时 fatal），一并收掉
    authPromptVisible.value = false
    authSubmitting.value = false
    hostkeyVisible.value = false
    const neverConnected = !everConnected
    // 从未连上的失败标为 error（区别于会话正常断开的 closed），保留标签页展示错误；
    // 会话建立后的断开把已本地化的原因随 meta 透传，供断开通知展示
    const sessionEndReason =
      lastSessionEndCode && te(`terminal.sessionEndCodes.${lastSessionEndCode}`)
        ? t(`terminal.sessionEndCodes.${lastSessionEndCode}`)
        : ""
    setStatus(
      neverConnected ? "error" : "closed",
      !neverConnected && sessionEndReason
        ? { reason: sessionEndReason, code: lastSessionEndCode }
        : undefined,
    )
    // local 终端 shell 进程已退出，无法重连，直接关闭 tab
    if (props.tab.kind === "local") {
      emit("close-tab", props.tab.key)
      return
    }
    showReconnectBtn.value = true
    if (term && !(neverConnected && lastFatalReason) && !lastSessionEndCode) {
      // fatal / session_end 帧已写过具体原因时不再重复写关闭码，避免同屏两行报错
      const reason = ev.reason ? `: ${ev.reason}` : ""
      term.writeln(`\r\n\x1b[31m[ashell] ${t("terminal.connClosed", { code: ev.code, reason })}\x1b[0m`)
      term.writeln(`\x1b[33m[ashell] ${t("terminal.sessionClosed")}\x1b[0m`)
    }
    if (authCancelledByUser || hostkeyDeclinedByUser) {
      // 用户在认证/主机密钥弹窗点了取消或拒绝：本轮不自动重连、不额外提示，
      // 避免弹窗随退避反复出现
      authCancelledByUser = false
      hostkeyDeclinedByUser = false
      return
    }
    if (neverConnected) {
      // 从未连上（服务器拒绝/超时/DNS 等）：全局 toast 带出原因。
      // 自动重连的静默重试（reconnectAttempts > 0）不提示，避免连点轰炸
      if (reconnectAttempts === 0) {
        message.error(
          t("terminal.connectFailedToast", {
            target: connectingTarget.value,
            reason: connectFailReason(),
          }),
        )
      }
    } else if (termStore.disconnectAction === "keep") {
      // 会话建立后被断开：仅 keep 策略保留自动重连；
      // 自动关闭策略下标签即将关闭，重连没有意义（关闭决策见 useTabs）
      scheduleAutoReconnect()
    }
  }
}

onMounted(() => {
  if (!containerRef.value) return

  // 仅当此 tab 是本地 PTY 且宿主是 Windows 时启用 windowsPty。
  // 这会让 xterm.js 关闭自身的 reflow，并修正 ConPTY 的 scrollback/rows 增长行为，
  // 解决 "小窗输入 → 最大化 → 还原 → 再最大化" 后光标位置与渲染缓冲漂移、错位的问题。
  // SSH tab 不要开：远端是 Linux/Mac PTY，xterm 自带 reflow 才是对的。
  const isLocalOnWindows =
    props.tab.kind === "local" &&
    typeof navigator !== "undefined" &&
    /Win/i.test(navigator.platform || "")

  term = new Terminal({
    fontFamily: termStore.fontFamily,
    fontSize: termStore.fontSize,
    cursorBlink: termStore.cursorBlink,
    cursorStyle: termStore.cursorStyle,
    // 光标粗细（CSS px）：竖线光标宽度 / 下划线光标高度（WebGL 经 updateCursor
    // 包装、DOM 经 CSS 变量生效），两条渲染路径都支持
    cursorWidth: termStore.cursorWidth,
    scrollback: termStore.scrollback,
    // 读屏模式：输出同步到 aria-live 区域，供屏幕阅读器朗读（设置里可开关）
    screenReaderMode: termStore.screenReaderEnabled,
    allowProposedApi: true,
    theme: termStore.getActiveTerminalTheme(),
    ...(isLocalOnWindows
      ? { windowsPty: { backend: "conpty" as const } }
      : {}),
  })
  fitAddon = new FitAddon()
  term.loadAddon(fitAddon)
  term.open(fitboxRef.value ?? containerRef.value)

  // 按用户设置加载可选 addon。webgl 必须在 term.open 之后才能 loadAddon。
  // ligatures 在 webgl 之后加载：先 webgl 建好渲染器，再 ligatures 触发一次 webgl 重建
  // 让贴图按连字 feature 重新出。
  if (termStore.webglEnabled) loadWebgl()
  if (termStore.ligaturesEnabled) loadLigatures()
  if (termStore.webLinksEnabled) loadWebLinks()
  if (termStore.unicode11Enabled) loadUnicode11()
  if (termStore.progressEnabled) loadProgress()

  // WebGL 渲染器加载（尤其是 ligatures 触发 dispose+reload）后会重建渲染器，
  // 新渲染器可能未正确继承构造函数里的 cursorBlink/cursorStyle 选项。
  // 显式重新设置一次，强制渲染器刷新光标状态。
  applyTermOptions()
  // 同步主题到 xterm 与容器描边（首次挂载时 watcher 不会触发，需显式调用）
  applyTheme()

  installAltScreenScrollFix()
  installCwdReporter()

  // 行时间戳栏：接管 term.write 计账。必须在首个 write（connectWs）之前安装，
  // 否则开场输出的行拿不到时间戳
  timestamps = useTerminalTimestamps({
    getTerm: () => term,
    hostEl: () => containerRef.value,
    fitboxEl: () => fitboxRef.value,
    requestFit: () => scheduleFit(),
  })
  timestamps.install()

  // 键盘复制粘贴（Ctrl+C 选区 / Ctrl+Shift+C / Ctrl+Shift+V），须在 onData 前注册
  term.attachCustomKeyEventHandler(onTermCustomKey)

  // 输出解析完成后同步一次建议状态：密码提示上屏立即撤掉弹窗并丢弃候选输入，
  // 且此时 xterm buffer 已是最新屏幕内容（用于非回显输入的判定）。
  term.onWriteParsed(() => {
    onSuggestOutputParsed()
  })

  term.onData((data: string) => {
    // ZMODEM 会话期间丢弃键入（协议传输不接受用户输入，与 XShell/SecureCRT
    // 一致）；用户取消后的冷却期里任意键入解除冷却
    if (zmodem.handleUserInput()) return
    // 断开态的输入无处可去：按 Enter 走上面的 keydown 拦截触发重连，
    // 其余输入（含粘贴）不静默吞掉，给一次暗色提示告知如何重连
    if (showReconnectBtn.value && currentStatus.value !== "connecting") {
      if (!deadInputHintShown) {
        deadInputHintShown = true
        term?.write(`\r\n\x1b[90m[ashell] ${t("terminal.deadInputHint")}\x1b[0m\r\n`)
      }
      return
    }
    if (sudoArmed.value) {
      if (data === "\r" && sudoStrongTier.value) {
        // 强置信命中（[sudo]/doas 锚定、紧邻回显的裸 Password:）→ 回车
        // 确认填充。弱置信（sudo -p 自定义短提示等）不走回车：回车是
        // 最高频按键，弱置信误命中时回车确认会把密码明文注入命令行，
        // 只认点击提示条（onSudoHintClick）/ Ctrl+Enter（onTermCustomKey）
        disarmSudo()
        sendJson({ kind: "sudo_fill" })
        return
      }
      // 待填充期间敲任意键（弱置信含回车）取消自动填充，输入照常透传
      disarmSudo()
    }

    // 先发送输入到 WebSocket，再做命令建议等同步处理。
    // onSuggestData 内部会同步执行 Trie 匹配 + Vue 响应式更新 + DOM 测量（getBoundingClientRect），
    // 快速打字时这些同步操作阻塞主线程，导致浏览器合并/丢弃后续键盘事件，表现为丢字。
    sendJson({ kind: "cmd", data })

    onSuggestData(data)

    // 广播：当本 tab 是当前 source（且广播已激活）时，把同一份输入复制到所有 target tab。
    // 经 ws 注入而非 term.onData，所以不会触发目标 tab 的回环。
    if (broadcastStore.enabled) {
      const source = broadcastStore.effectiveSource(
        props.active ? props.tab.key : null,
        props.active ? broadcastStore.windowId : null,
      )
      if (source === broadcastStore.globalKey(props.tab.key)) {
        const report = broadcastStore.fanout(props.tab.key, data)
        // 有目标未送达时在源终端内提示；fanout 按键级触发，限频防刷屏
        if (report.failed > 0 && Date.now() - lastBroadcastWarnAt > 3000) {
          lastBroadcastWarnAt = Date.now()
          term?.writeln(
            `\r\n\x1b[33m[ashell] ${t("terminal.broadcastUndelivered", { failed: report.failed, total: report.delivered + report.failed + report.unknown })}\x1b[0m`,
          )
        }
      }
    }
  })

  term.onResize(() => {
    sendResize()
  })

  // shell 通过 OSC 0/2 设置的窗口标题同步到 tab 标题
  term.onTitleChange((title) => {
    const trimmed = title.trim()
    if (trimmed) emit("title-change", props.tab.key, trimmed)
  })

  term.onSelectionChange(onSelectionChange)

  containerRef.value.addEventListener("contextmenu", onContextMenu)
  containerRef.value.addEventListener("auxclick", onAuxClick)
  containerRef.value.addEventListener("mouseup", onMouseUp)
  containerRef.value.addEventListener("mousedown", onSuggestMousedown)
  containerRef.value.addEventListener("wheel", onWheel, { passive: false })
  // Ctrl+F 在捕获阶段拦截：xterm 内部会处理一部分快捷键，必须比它先动手。
  containerRef.value.addEventListener("keydown", onContainerKeydown, true)
  // composition 期间的字符键在捕获阶段吞掉，避免 xterm 提前提交造成丢字（见 onCompositionKeydown）
  containerRef.value.addEventListener("keydown", onCompositionKeydown, true)
  // 英文联想输入法路径：拦 keyCode 229 的可打印键，input 事件同步接管（见 onImeKeydown/onTextInputCapture）
  containerRef.value.addEventListener("keydown", onImeKeydown, true)
  containerRef.value.addEventListener("input", onTextInputCapture, true)
  // composition 提交接管：捕获阶段先于 xterm 用 e.data 发送 marked text 并清空（见 onCompositionEndCapture）
  containerRef.value.addEventListener("compositionstart", onCompositionStartCapture, true)
  containerRef.value.addEventListener("compositionupdate", onCompositionUpdateCapture, true)
  containerRef.value.addEventListener("compositionend", onCompositionEndCapture, true)

  themeObserver = new MutationObserver(() => applyTheme())
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-ashell-theme"],
  })

  resizeObserver = new ResizeObserver(() => {
    // 所有 tab 都要 fit：窗口最大化/还原/外接显示器切换时，非激活 tab 的容器尺寸也会跟着改，
    // 切回去后必须是已经 fit 过的状态，否则光标位置与服务端实际行列不一致。
    // 走 scheduleFit 的 rAF 节流，避免动画期间高频 fit。
    scheduleFit()
  })
  resizeObserver.observe(containerRef.value)

  // 兜底：window 的 resize 事件覆盖最大化/还原/全屏/DPI 切换 — Chromium 在某些路径下
  // 容器尺寸变化时不一定会触发 ResizeObserver（尤其是 visibility 切换的瞬间）。
  window.addEventListener("resize", onWindowResize)

  if (props.active) {
    // rAF: 等浏览器完成首次 layout/paint 后再 focus，否则 xterm textarea
    // 未完成布局，focus 无效，cursor blink 不会启动。
    requestAnimationFrame(() => term?.focus())
  }

  // 把"向本 tab ws 注入字节"的能力注册到 broadcast store；所有 tab 都注册（不只是 target）
  // 是因为 source/target 分配可以在运行时切换，提前注册避免抖动时漏接首字节。
  broadcastStore.registerSender(props.tab.key, sendInputToWs)

  if (props.autoConnect) {
    void connectWs()
  } else {
    // 由持久化恢复出来的骨架 tab：先不发起 ws，提示用户手动连接。
    setStatus("closed")
    showReconnectBtn.value = true
    term.writeln(`\x1b[33m[ashell] ${t("terminal.sessionRestored")}\x1b[0m`)
  }
})

/** 用户取消正在建立的连接。 */
function cancelConnect() {
  teardownWs()
  clearHeartbeat()
  resetTextProgress()
  disarmSudo()
  zmodem.reset()
  setStatus("closed", { cause: "user" })
  showReconnectBtn.value = true
  reconnectAttempts = 0
  term?.writeln(`\r\n\x1b[33m[ashell] ${t("terminal.connectingCancelled")}\x1b[0m`)
}

/** 关闭当前 ws；由右键菜单"断开连接"调用。保留 xterm 实例和缓冲区。 */
function disconnect() {
  clearHeartbeat()
  resetTextProgress()
  disarmSudo()
  zmodem.reset()
  teardownWs()
  setStatus("closed", { cause: "user" })
  reconnectAttempts = 0
  term?.writeln("\r\n\x1b[33m[ashell] " + t("terminal.disconnectedByUser") + "\x1b[0m")
}

/** 重新建立 ws 与 ssh 会话。保留 xterm 输出缓冲区与历史。 */
async function reconnect() {
  showReconnectBtn.value = false
  // 先优雅断开旧连接（不要触发 onclose 的 setStatus 误覆盖）
  clearHeartbeat()
  resetTextProgress()
  disarmSudo()
  teardownWs()
  reconnectAttempts = 0
  // 新会话需要再发一次 resize，重置去重状态
  lastSentCols = 0
  lastSentRows = 0
  term?.writeln(`\r\n\x1b[36m[ashell] ${t("terminal.reconnecting")}\x1b[0m`)
  await connectWs({ newSession: true })
}

/** 由 App.vue 在 Tauri 窗口尺寸/状态变化（最大化/最小化/还原）时调用：
 * 重新 fit、并把焦点找回当前激活的终端。
 *
 * 单独走这条路径是因为 Tauri/wry 在最大化/还原时 *不一定* 派发浏览器 window.resize
 * 事件——只有 Tauri 自己的 appWindow.onResized 才是权威事件源。
 */
function relayout() {
  scheduleFit(true)
}

defineExpose({ disconnect, reconnect, relayout, serializeSession, sendCommand })

watch(
  () => props.active,
  (active) => {
    if (active) {
      // 切回当前 tab 时重新 fit + focus；fit 内部如果 cols/rows 变了会自动触发
      // term.onResize → sendResize，不要在这里手动重发，避免给 ConPTY 重复尺寸。
      // flush:'post' 确保 v-show 已 patch DOM；rAF 等浏览器完成 layout/paint 后再 fit/focus，
      // 否则容器从 display:none 切回后 xterm textarea 未完成布局，focus 无效。
      requestAnimationFrame(() => {
        // 隐藏期间 gutter 宽度按估算值限制，激活后按实际容器宽度重新收敛
        timestamps?.refreshWidth()
        safeFit()
        term?.focus()
      })
      // 切回当前 tab：把它当前的进度状态重新推到任务栏（前一个 tab 切走时已清零）
      syncTaskbar()
    } else {
      // 切走时清任务栏进度，避免后台 tab 的旧进度残留在 Windows 任务栏图标上
      clearTaskbar()
    }
  },
  { flush: "post" },
)

watch(
  () => [
    termStore.fontSize,
    termStore.fontFamily,
    termStore.cursorStyle,
    termStore.cursorBlink,
    termStore.cursorWidth,
  ],
  () => {
    applyTermOptions()
  },
)

watch(
  [
    () => termStore.darkTheme,
    () => termStore.lightTheme,
    () => termStore.windowOpacity,
    () => termStore.wallpaperUrl,
  ],
  () => {
    applyTheme()
    // 主题背景半透明（壁纸开启 / 窗口透明度 <100%）时切换渲染器（见 loadWebgl
    // 内的守卫）：停用 WebGL 回退 DOM 渲染器，恢复不透明后按设置恢复 WebGL。
    // dispose/load 自身有幂等保护。
    if (termStore.wallpaperUrl || termStore.windowOpacity < 1) disposeWebgl()
    else if (termStore.webglEnabled) loadWebgl()
  },
  { deep: true },
)

watch(
  () => termStore.webglEnabled,
  (enabled) => {
    if (enabled) loadWebgl()
    else disposeWebgl()
  },
)

watch(
  () => termStore.webLinksEnabled,
  (enabled) => {
    if (enabled) loadWebLinks()
    else disposeWebLinks()
  },
)

watch(
  () => termStore.unicode11Enabled,
  (enabled) => {
    if (enabled) loadUnicode11()
    else disposeUnicode11()
  },
)

watch(
  () => termStore.ligaturesEnabled,
  (enabled) => {
    if (enabled) loadLigatures()
    else disposeLigatures()
  },
)

// 读屏模式是 xterm 原生支持运行时切换的 option，直接赋值即可生效
watch(
  () => termStore.screenReaderEnabled,
  (enabled) => {
    if (term) term.options.screenReaderMode = enabled
  },
)

watch(
  () => termStore.progressEnabled,
  (enabled) => {
    if (enabled) loadProgress()
    else disposeProgress()
  },
)

onBeforeUnmount(() => {
  disposed = true
  clearHeartbeat()
  cancelAutoReconnect()
  if (connectingOverlayTimer !== null) {
    window.clearTimeout(connectingOverlayTimer)
    connectingOverlayTimer = null
  }
  if (connectElapsedTimer !== null) {
    window.clearInterval(connectElapsedTimer)
    connectElapsedTimer = null
  }
  if (copyOnSelectTimer !== null) {
    window.clearTimeout(copyOnSelectTimer)
    copyOnSelectTimer = null
  }
  // 撤销 broadcast 注册，让广播配置面板里残留的 key 失效（store.purgeKey 也会顺带由 App.vue 调）
  broadcastStore.unregisterSender(props.tab.key)
  window.removeEventListener("resize", onWindowResize)
  if (fitRaf !== null) {
    window.cancelAnimationFrame(fitRaf)
    fitRaf = null
  }
  if (containerRef.value) {
    containerRef.value.removeEventListener("contextmenu", onContextMenu)
    containerRef.value.removeEventListener("auxclick", onAuxClick)
    containerRef.value.removeEventListener("mouseup", onMouseUp)
    containerRef.value.removeEventListener("mousedown", onSuggestMousedown)
    containerRef.value.removeEventListener("wheel", onWheel)
    containerRef.value.removeEventListener("keydown", onContainerKeydown, true)
    containerRef.value.removeEventListener("keydown", onCompositionKeydown, true)
    containerRef.value.removeEventListener("keydown", onImeKeydown, true)
    containerRef.value.removeEventListener("input", onTextInputCapture, true)
    containerRef.value.removeEventListener("compositionstart", onCompositionStartCapture, true)
    containerRef.value.removeEventListener("compositionupdate", onCompositionUpdateCapture, true)
    containerRef.value.removeEventListener("compositionend", onCompositionEndCapture, true)
  }
  if (resizeObserver) {
    try {
      resizeObserver.disconnect()
    } catch {
      // ignore
    }
    resizeObserver = null
  }
  if (themeObserver) {
    try {
      themeObserver.disconnect()
    } catch {
      // ignore
    }
    themeObserver = null
  }
  teardownWs()
  timestamps?.dispose()
  timestamps = null
  if (term) {
    // term.dispose 会释放 fit/search/webgl/webLinks/unicode11 等已加载的 addon。
    // 这里把模块级 ref 主动置 null，避免重新挂载时复用到陈旧引用。
    try {
      term.dispose()
    } catch {
      // ignore
    }
    term = null
  }
  fitAddon = null
  webglAddon = null
  webLinksAddon = null
  unicode11Addon = null
  ligaturesAddon = null
  serializeAddon = null
})
</script>

<template>
  <div class="terminal-wrap">
    <!--
      OSC 9;4 进度条覆盖在终端区域顶部 3px 高位置。
      - state=0 None：整条隐藏
      - state=1 Normal：accent 色填充到 value%
      - state=2 Error：红色填充
      - state=4 Paused/Warning：琥珀色填充
      - state=3 Indeterminate：渐变条左右循环（CSS keyframes）
      数据源：优先 ProgressAddon 解析的 OSC 9;4；无 OSC 时回退到文本进度解析
      （tqdm / pip / cargo / git / pnpm / apt / dnf / yum / apk / docker / curl 等），每个 tab 独立。
    -->
    <div
      v-if="progressState !== 0"
      class="terminal-progress"
      :class="[
        `state-${progressState}`,
        progressState === 3 ? 'is-indeterminate' : '',
      ]"
      :aria-valuenow="progressState === 3 ? undefined : progressValue"
      aria-valuemin="0"
      aria-valuemax="100"
      role="progressbar"
    >
      <div
        class="terminal-progress-fill"
        :style="progressState === 3 ? undefined : { width: `${progressValue}%` }"
      />
    </div>
    <div
      ref="containerRef"
      class="terminal-host"
      :style="{ background: terminalBackground }"
      data-drop-zone="terminal"
      @dragover.prevent
      @drop="onTermFileDrop"
      @ashell-drop="onDroppedPaths"
    >
      <div ref="fitboxRef" class="terminal-fitbox"></div>
    </div>
    <Transition name="search-fade">
      <div
        v-if="searchOpen"
        class="search-bar"
        :class="{ 'below-reconnect': showReconnectBtn }"
        @keydown.stop
      >
        <NInput
          ref="searchInputRef"
          v-model:value="searchKeyword"
          size="small"
          :placeholder="t('terminal.search.placeholder')"
          clearable
          class="search-input"
          @keydown="onSearchKeydown"
          @update:value="onSearchInput"
        />
        <span class="search-counter">{{ searchResultText }}</span>
        <NTooltip v-for="opt in searchToggles" :key="opt.key" trigger="hover">
          <template #trigger>
            <button
              type="button"
              class="search-toggle"
              :class="{ active: opt.active }"
              @click="toggleSearchFlag(opt.key)"
            >
              {{ opt.label }}
            </button>
          </template>
          {{ opt.tooltip }}
        </NTooltip>
        <NTooltip trigger="hover">
          <template #trigger>
            <button
              type="button"
              class="search-icon-btn"
              :aria-label="t('terminal.search.previous')"
              @click="runSearch('previous')"
            >
              <NIcon :size="14"><ArrowUpIcon /></NIcon>
            </button>
          </template>
          {{ t('terminal.search.previous') }}
        </NTooltip>
        <NTooltip trigger="hover">
          <template #trigger>
            <button
              type="button"
              class="search-icon-btn"
              :aria-label="t('terminal.search.next')"
              @click="runSearch('next')"
            >
              <NIcon :size="14"><ArrowDownIcon /></NIcon>
            </button>
          </template>
          {{ t('terminal.search.next') }}
        </NTooltip>
        <NTooltip trigger="hover">
          <template #trigger>
            <button
              type="button"
              class="search-icon-btn"
              :aria-label="t('terminal.search.close')"
              @click="closeSearchBar"
            >
              <NIcon :size="14"><CloseIcon /></NIcon>
            </button>
          </template>
          {{ t('terminal.search.close') }}
        </NTooltip>
      </div>
    </Transition>

    <!-- NTooltip 根节点非普通元素，包在 Transition 里无法动画（Vue warn）。
         悬浮按钮用原生 title 提示，让 Transition 直接作用于按钮本身。 -->
    <Transition name="ai-btn-fade">
      <button
        v-if="aiButtonVisible && !aiPromptVisible"
        type="button"
        class="ai-send-btn"
        :title="t('terminal.sendToAi')"
        :style="{ left: `${aiButtonX}px`, top: `${aiButtonY}px` }"
        @mousedown.prevent
        @click="openAiPrompt"
      >
        <NIcon :size="14">
          <SparklesIcon />
        </NIcon>
      </button>
    </Transition>

    <Transition name="ai-btn-fade">
      <div
        v-if="aiPromptVisible"
        class="ai-prompt-popover"
        :style="{ left: `${aiButtonX}px`, top: `${aiButtonY}px` }"
        @keydown.stop
      >
        <NInput
          v-model:value="aiPromptText"
          size="small"
          :placeholder="t('terminal.aiPromptPlaceholder')"
          clearable
          class="ai-prompt-input"
          @keydown="onAiPromptKeydown"
        />
        <NTooltip placement="top">
          <template #trigger>
            <NButton
              size="small"
              quaternary
              class="ai-prompt-send"
              :aria-label="t('terminal.sendToAi')"
              @click="submitAiPrompt"
            >
              <NIcon :size="14">
                <SendIcon />
              </NIcon>
            </NButton>
          </template>
          {{ t('terminal.sendToAi') }}
        </NTooltip>
        <NTooltip placement="top">
          <template #trigger>
            <NButton
              size="small"
              quaternary
              class="ai-prompt-close"
              :aria-label="t('common.close')"
              @click="cancelAiPrompt"
            >
              <NIcon :size="14">
                <CloseIcon />
              </NIcon>
            </NButton>
          </template>
          {{ t('terminal.search.close') }}
        </NTooltip>
      </div>
    </Transition>

    <Transition name="suggest-fade">
      <div
        v-if="suggestVisible"
        class="cmd-suggest"
        :style="{ left: `${suggestX}px`, top: `${suggestY}px` }"
        @mousedown.prevent
      >
        <div
          v-for="(item, idx) in suggestVisibleItems"
          :key="item.cmd"
          class="cmd-suggest-item"
          :class="{ active: idx === suggestVisibleSelectedIndex }"
          @mousedown.prevent="acceptSuggestAt(idx)"
          @mouseenter="hoverSuggestAt(idx)"
        >
          <NIcon :size="12" class="cmd-suggest-icon" :class="item.source">
            <HistoryIcon v-if="item.source === 'history'" />
            <DictIcon v-else />
          </NIcon>
          <span class="cmd-suggest-cmd" :style="{ fontFamily: termStore.fontFamily }">{{ item.cmd }}</span>
          <span class="cmd-suggest-desc" :class="{ muted: !item.desc }">{{ item.desc || (item.source === 'learned' ? t('terminal.commandSuggest.learned') : '') }}</span>
          <button
            v-if="item.deletable"
            type="button"
            class="cmd-suggest-block"
            :title="t('terminal.commandSuggest.block')"
            @mousedown.prevent.stop="removeSuggestion(item)"
          >×</button>
        </div>
        <div v-if="suggestTotalMatches > 5" class="cmd-suggest-footer">
          {{ suggestSelectedIndex + 1 }}/{{ suggestTotalMatches }}
        </div>
      </div>
    </Transition>

    <Transition name="sudo-fade">
      <div
        v-if="sudoArmed"
        class="sudo-hint"
        role="button"
        @click="onSudoHintClick"
      >
        {{ t(sudoStrongTier ? 'terminal.sudoHint' : 'terminal.sudoHintWeak') }}
      </div>
    </Transition>

    <Transition name="reconnect-fade">
      <button
        v-if="showReconnectBtn"
        type="button"
        class="reconnect-btn"
        :title="t('terminal.tabBar.reconnectTip')"
        @click="reconnect"
      >
        <NIcon :size="14">
          <RiRefreshLine />
        </NIcon>
        {{ t('terminal.tabBar.reconnect') }}
      </button>
    </Transition>

    <!-- ZMODEM(sz/rz)传输进度面板:会话期间/结束后展示逐文件进度 -->
    <ZmodemTransferPanel
      :items="zmodemItems"
      :busy="zmodemBusy"
      @cancel="zmodem.cancelSession()"
      @clear="zmodem.clearFinished()"
    />

    <Transition name="connecting-fade">
      <div v-if="showConnectingOverlay" class="connecting-overlay">
        <div class="connecting-spinner">
          <div class="connecting-spinner-ring"></div>
          <div class="connecting-spinner-dot"></div>
        </div>
        <div class="connecting-info">
          <span class="connecting-label">{{ connectingLabel }}</span>
          <span v-if="showConnectElapsed" class="connecting-elapsed">
            {{ t('terminal.connectingElapsed', { sec: connectElapsed }) }}
          </span>
          <span v-if="connectingTarget" class="connecting-target">{{ connectingTarget }}</span>
        </div>
        <div class="connecting-dots">
          <span></span>
          <span></span>
          <span></span>
        </div>
        <button type="button" class="connecting-cancel" @click="cancelConnect">
          {{ t('terminal.connectingCancel') }}
        </button>
      </div>
    </Transition>

    <!-- SSH 认证失败重试：密码过期/被修改后重新输入，或私钥 passphrase 输入，可选记住 -->
    <NModal
      v-model:show="authPromptVisible"
      preset="card"
      :title="authPromptMode === 'passphrase'
        ? t('terminal.passphrasePromptTitle')
        : t('terminal.authPromptTitle')"
      class="auth-prompt-modal"
      style="max-width: 440px; width: calc(100vw - 32px)"
      :mask-closable="false"
      :bordered="false"
      size="small"
      @update:show="(v) => { if (!v) cancelAuthPrompt() }"
    >
      <div class="auth-prompt-desc">
        {{ authPromptMode === 'passphrase'
          ? t('terminal.passphrasePromptDesc', { label: authPromptLabel })
          : t('terminal.authPromptDesc', { label: authPromptLabel }) }}
      </div>
      <div v-if="authPromptMode === 'passphrase' && authPromptHint" class="auth-prompt-retry">
        {{ authPromptHint }}
      </div>
      <div v-else-if="authPromptRetry" class="auth-prompt-retry">
        {{ t('terminal.authPromptRetry') }}
      </div>
      <NInput
        v-model:value="authPasswordInput"
        type="password"
        show-password-on="click"
        :placeholder="authPromptMode === 'passphrase'
          ? t('terminal.passphrasePromptPlaceholder')
          : t('terminal.authPromptPlaceholder')"
        :disabled="authSubmitting"
        @keydown.enter.prevent="submitAuthPassword"
      />
      <NCheckbox v-model:checked="authRememberPassword" class="auth-prompt-remember">
        {{ authPromptMode === 'passphrase'
          ? t('terminal.passphrasePromptRemember')
          : t('terminal.authPromptRemember') }}
      </NCheckbox>
      <template #footer>
        <div class="auth-prompt-actions">
          <NButton size="small" :disabled="authSubmitting" @click="cancelAuthPrompt">
            {{ t('common.cancel') }}
          </NButton>
          <NButton
            size="small"
            type="primary"
            :loading="authSubmitting"
            :disabled="!authPasswordInput"
            @click="submitAuthPassword"
          >
            {{ t('terminal.authPromptConfirm') }}
          </NButton>
        </div>
      </template>
    </NModal>

    <!-- SSH keyboard-interactive 认证：2FA/TOTP 等多因素按服务器提示逐条输入 -->
    <NModal
      v-model:show="kbPromptVisible"
      preset="card"
      :title="t('terminal.kbPromptTitle')"
      class="auth-prompt-modal"
      style="max-width: 440px; width: calc(100vw - 32px)"
      :mask-closable="false"
      :bordered="false"
      size="small"
      @update:show="(v) => { if (!v) cancelKbPrompt() }"
    >
      <div class="auth-prompt-desc">{{ t('terminal.kbPromptDesc', { label: kbLabel }) }}</div>
      <div v-if="kbName || kbInstructions" class="auth-prompt-retry">
        {{ [kbName, kbInstructions].filter(Boolean).join(' · ') }}
      </div>
      <div v-if="kbRetry" class="auth-prompt-retry">
        {{ t('terminal.kbPromptRetry') }}
      </div>
      <div v-for="(p, i) in kbPrompts" :key="i" class="auth-kb-item">
        <NInput
          v-model:value="kbAnswers[i]"
          :type="p.echo ? 'text' : 'password'"
          :show-password-on="p.echo ? undefined : 'click'"
          :placeholder="p.prompt"
          :disabled="kbSubmitting"
          @keydown.enter.prevent="submitKbAnswers"
        />
      </div>
      <template #footer>
        <div class="auth-prompt-actions">
          <NButton size="small" :disabled="kbSubmitting" @click="cancelKbPrompt">
            {{ t('common.cancel') }}
          </NButton>
          <NButton
            size="small"
            type="primary"
            :loading="kbSubmitting"
            :disabled="kbAnswers.some((a) => !a)"
            @click="submitKbAnswers"
          >
            {{ t('terminal.authPromptConfirm') }}
          </NButton>
        </div>
      </template>
    </NModal>

    <!-- SSH 主机密钥指纹确认（首次连接/指纹变更，TOFU） -->
    <HostKeyConfirmModal
      v-model:show="hostkeyVisible"
      :info="hostkeyInfo"
      @trust="trustHostKey"
      @decline="declineHostKey"
    />
  </div>
</template>

<style scoped>
.terminal-wrap {
  position: relative;
  height: 100%;
  width: 100%;
  display: flex;
  flex-direction: column;
  background: transparent;
  box-sizing: border-box;
  overflow: hidden;
}

.terminal-host {
  position: relative;
  flex: 1;
  width: 100%;
  min-height: 0;
  overflow: hidden;
  /* DOM 渲染器（壁纸模式）的背景是整块连续的 CSS 层，8px 内缩区域与字符网格
     区域亮度一致，不会再出现 WebGL 画布网格外的亮带 */
  padding-left: 8px;
  box-sizing: border-box;
  contain: layout paint;
  /* 终端滚动条 thumb 颜色，与全局 ::-webkit-scrollbar 同色系（src/assets/main.css），
     浅色主题用 :root[data-ashell-theme="light"] 覆盖 */
  --term-scrollbar-thumb: rgba(255, 255, 255, 0.12);
  --term-scrollbar-thumb-hover: rgba(255, 255, 255, 0.22);
  --term-scrollbar-thumb-active: rgba(255, 255, 255, 0.32);
}

:root[data-ashell-theme="light"] .terminal-host {
  --term-scrollbar-thumb: rgba(20, 24, 33, 0.18);
  --term-scrollbar-thumb-hover: rgba(20, 24, 33, 0.3);
  --term-scrollbar-thumb-active: rgba(20, 24, 33, 0.4);
}

/* SFTP 面板行拖入终端时的落点提示（useFileDrag 拖拽期给 body 加的 class）：
   纯 CSS 即可，按住左键拖动时 :hover 依然跟随指针 */
:global(body.ashell-dragging) .terminal-host:hover {
  outline: 2px dashed var(--ashell-primary, #6d5ae8);
  outline-offset: -2px;
}

.terminal-host :deep(.xterm) {
  height: 100%;
  width: 100%;
  -webkit-font-smoothing: antialiased;
  -moz-osx-font-smoothing: grayscale;
}

/* 包裹 .xterm 的内层盒：行时间戳开启时给左侧 gutter 让位（margin-left 动态设置） */
.terminal-fitbox {
  height: 100%;
}

.terminal-host :deep(.xterm canvas) {
  image-rendering: auto;
  will-change: transform;
}

/* Viewport.ts 会把主题背景色内联写到 .xterm-viewport 及其子元素
   .xterm-scrollable-element 上（前者还有 xterm.css 的 #000 兜底）。半透明窗口
   （壁纸/窗口透明度/亚克力）下这层内联背景会在窗口 CSS 层之上再叠一层暗色，
   使终端区比面板更浑浊——强制一并透明，让终端与窗口共用同一份背景层。 */
.terminal-host :deep(.xterm-viewport),
.terminal-host :deep(.xterm-scrollable-element) {
  background: transparent !important;
}

/* TUI 应用（.enable-mouse-events 状态）下隐藏 xterm 自定义 overlay 滚动条。
   滚动条是 position:absolute overlay，显隐仅通过 opacity 控制（100ms 出 / 800ms 隐 transition），
   不直接影响终端布局，但其 transition 动画和鼠标事件拦截会加剧 TUI 全屏重绘时的视觉抖动。
   opacity:0 中和 transition，pointer-events:none 防止滚动条拦截本应发给 TUI 的鼠标事件。 */
.terminal-host :deep(.xterm.enable-mouse-events .xterm-scrollable-element > .scrollbar) {
  opacity: 0 !important;
  pointer-events: none !important;
}

/* TUI 模式下隐藏 .xterm-viewport 的原生滚动条。
   .xterm-viewport 有 overflow-y:scroll，会显示原生滚动条；TUI 频繁触发 scroll 时
   原生滚动条的 thumb 上下跳动是视觉抖动的直接来源之一。 */
.terminal-host :deep(.xterm.enable-mouse-events .xterm-viewport) {
  overflow: hidden !important;
}

/* xterm 6 自绘滚动条（VS Code ScrollableElement 移植）默认是 14px 方角矩形铺满
   轨道，观感生硬。改成胶囊 thumb：透明 border + background-clip:padding-box 让视觉
   宽度只剩 8px（与全局 ::-webkit-scrollbar 一致），命中区仍是 JS 设定的整条 14px 轨道。
   颜色必须 !important——xterm 运行时会注入运行时样式表按 .slider/.slider:hover/.slider.active
   写 background，普通优先级盖不过它。 */
.terminal-host :deep(.xterm .xterm-scrollable-element > .scrollbar > .slider) {
  box-sizing: border-box;
  border: 3px solid transparent;
  background-clip: padding-box;
  border-radius: 999px;
  background-color: var(--term-scrollbar-thumb) !important;
  transition: background-color 120ms ease;
}

.terminal-host :deep(.xterm .xterm-scrollable-element > .scrollbar > .slider:hover),
.terminal-host :deep(.xterm .xterm-scrollable-element > .scrollbar:hover > .slider) {
  background-color: var(--term-scrollbar-thumb-hover) !important;
}

/* 拖拽中（.active 由 JS 在 pointerdown 时加到 thumb 上）。两档都要：拖拽把指针移出
   thumb 仍在轨道内时，仅有 :hover 的版本会盖掉单写 .slider.active 的低优先级规则 */
.terminal-host :deep(.xterm .xterm-scrollable-element > .scrollbar > .slider.active),
.terminal-host :deep(.xterm .xterm-scrollable-element > .scrollbar:hover > .slider.active) {
  background-color: var(--term-scrollbar-thumb-active) !important;
}

.search-bar {
  position: absolute;
  top: 10px;
  right: 18px;
  z-index: 5;
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 4px 6px;
  background: var(--ashell-bg-elevated, #2c2f36);
  border: 1px solid var(--ashell-border, #3a3f4b);
  border-radius: 6px;
  box-shadow: 0 4px 14px rgba(0, 0, 0, 0.25);
}

/* 断线状态下重连按钮占据右上角，搜索条下移让位避免遮挡 */
.search-bar.below-reconnect {
  top: 52px;
}

.search-input {
  width: 220px;
}

.search-counter {
  min-width: 56px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-secondary, #98a2b3);
  text-align: center;
  user-select: none;
}

.auth-prompt-desc {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  line-height: 1.6;
  color: var(--ashell-text-secondary, #98a2b3);
  margin-bottom: 12px;
  word-break: break-all;
}

.auth-prompt-retry {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-danger);
  margin-bottom: 8px;
}

/* keyboard-interactive 多提示输入：提示框之间留间隙 */
.auth-kb-item {
  margin-top: 8px;
}

.auth-prompt-remember {
  margin-top: 10px;
}

.auth-prompt-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

.search-toggle,
.search-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  padding: 0;
  background: transparent;
  border: 1px solid transparent;
  border-radius: 4px;
  color: var(--ashell-text-secondary, #98a2b3);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  font-family: inherit;
  cursor: pointer;
  transition: background 120ms ease, color 120ms ease, border-color 120ms ease;
}

.search-toggle:hover,
.search-icon-btn:hover {
  background: var(--ashell-bg-hover, rgba(128, 181, 255, 0.12));
  color: var(--ashell-text-strong, #e6e6e6);
}

.search-toggle.active {
  background: color-mix(in srgb, var(--ashell-primary) 18%, transparent);
  border-color: var(--ashell-primary, #80b5ff);
  color: var(--ashell-primary, #80b5ff);
}

.search-fade-enter-active,
.search-fade-leave-active {
  transition: opacity 120ms ease, transform 120ms ease;
}
.search-fade-enter-from,
.search-fade-leave-to {
  opacity: 0;
  transform: translateY(-4px);
}

/* ===== OSC 9;4 顶部进度条 ===== */
.terminal-progress {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  height: 3px;
  /* 跨在 padding 区上方，紧贴 .terminal-wrap 顶 */
  z-index: 4;
  overflow: hidden;
  background: rgba(255, 255, 255, 0.05);
  pointer-events: none;
}

.terminal-progress-fill {
  height: 100%;
  width: 0;
  /* 进度数值的过渡：让 25 → 50 这种步进看起来平滑，不抖 */
  transition: width 180ms ease-out, background-color 180ms ease;
  background: var(--ashell-primary, #80b5ff);
}

.terminal-progress.state-1 .terminal-progress-fill {
  background: var(--ashell-primary, #80b5ff);
}
.terminal-progress.state-2 .terminal-progress-fill {
  background: var(--ashell-danger);
}
.terminal-progress.state-4 .terminal-progress-fill {
  background: var(--ashell-warning);
}

/* Indeterminate：固定宽度 + 横向往返动画（参照 Material indeterminate） */
.terminal-progress.is-indeterminate .terminal-progress-fill {
  width: 40%;
  background: linear-gradient(
    90deg,
    transparent,
    var(--ashell-primary, #80b5ff),
    transparent
  );
  /* 关掉宽度过渡，避免和 keyframes 打架 */
  transition: none;
  animation: terminal-progress-indet 1.4s ease-in-out infinite;
}

@keyframes terminal-progress-indet {
  0% {
    transform: translateX(-100%);
  }
  100% {
    transform: translateX(250%);
  }
}

/* ===== 选中文字悬浮"发送给 AI"按钮 ===== */
.ai-send-btn {
  position: absolute;
  z-index: 6;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  background: var(--ashell-bg-elevated, #2c2f36);
  border: 1px solid var(--ashell-border, #3a3f4b);
  border-radius: 6px;
  color: var(--ashell-primary, #80b5ff);
  cursor: pointer;
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.25);
  transition: background 120ms ease, border-color 120ms ease, color 120ms ease;
}

.ai-send-btn:hover {
  background: color-mix(in srgb, var(--ashell-primary) 18%, transparent);
  border-color: var(--ashell-primary, #80b5ff);
}

.ai-btn-fade-enter-active,
.ai-btn-fade-leave-active {
  transition: opacity 120ms ease, transform 120ms ease;
}
.ai-btn-fade-enter-from,
.ai-btn-fade-leave-to {
  opacity: 0;
  transform: scale(0.8);
}

.ai-prompt-popover {
  position: absolute;
  z-index: 6;
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 4px 6px;
  background: var(--ashell-bg-elevated, #2c2f36);
  border: 1px solid var(--ashell-border, #3a3f4b);
  border-radius: 6px;
  box-shadow: 0 4px 14px rgba(0, 0, 0, 0.25);
}

.ai-prompt-input {
  width: 260px;
}

.ai-prompt-send,
.ai-prompt-close {
  flex-shrink: 0;
}

/* ===== 离线恢复"重新连接"按钮 ===== */
.reconnect-btn {
  position: absolute;
  top: 12px;
  right: 12px;
  z-index: 6;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 6px 16px;
  background: var(--ashell-bg-elevated, #2c2f36);
  border: 1px solid var(--ashell-border, #3a3f4b);
  border-radius: 6px;
  color: var(--ashell-primary, #80b5ff);
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  cursor: pointer;
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.25);
  transition: background 120ms ease, border-color 120ms ease;
}

.reconnect-btn:hover {
  background: color-mix(in srgb, var(--ashell-primary) 18%, transparent);
  border-color: var(--ashell-primary, #80b5ff);
}

.reconnect-fade-enter-active,
.reconnect-fade-leave-active {
  transition: opacity 200ms ease, transform 200ms ease;
}
.reconnect-fade-enter-from,
.reconnect-fade-leave-to {
  opacity: 0;
  transform: translateY(-8px);
}

/* ===== sudo 密码自动填充提示条 ===== */
.sudo-hint {
  position: absolute;
  bottom: 12px;
  left: 50%;
  transform: translateX(-50%);
  z-index: 6;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 6px 16px;
  background: var(--ashell-bg-elevated, #2c2f36);
  border: 1px solid var(--ashell-primary, #80b5ff);
  border-radius: 6px;
  color: var(--ashell-primary, #80b5ff);
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  white-space: nowrap;
  /* 提示条即确认入口：可点击 */
  pointer-events: auto;
  cursor: pointer;
  user-select: none;
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.25);
}
.sudo-hint:hover {
  filter: brightness(1.15);
}

.sudo-fade-enter-active,
.sudo-fade-leave-active {
  transition: opacity 200ms ease, transform 200ms ease;
}
.sudo-fade-enter-from,
.sudo-fade-leave-to {
  opacity: 0;
  transform: translateX(-50%) translateY(8px);
}

/* ===== 命令建议浮层 ===== */
.cmd-suggest {
  position: absolute;
  z-index: 7;
  min-width: 200px;
  max-width: 360px;
  background: var(--ashell-bg-elevated, #2c2f36);
  border: 1px solid var(--ashell-border, #3a3f4b);
  border-radius: 6px;
  box-shadow: 0 4px 14px var(--ashell-shadow, rgba(0, 0, 0, 0.35));
  overflow: hidden;
  padding: 4px 0;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  user-select: none;
}

.cmd-suggest-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 12px;
  cursor: pointer;
  transition: background 80ms ease;
}

.cmd-suggest-icon {
  flex-shrink: 0;
  opacity: 0.55;
  transition: opacity 80ms ease, color 80ms ease;
}

.cmd-suggest-icon.history {
  color: var(--ashell-primary, #80b5ff);
}

.cmd-suggest-icon.dict {
  color: var(--ashell-text-muted, rgba(255, 255, 255, 0.55));
}

.cmd-suggest-icon.learned {
  color: var(--ashell-text-subtle, rgba(255, 255, 255, 0.4));
}

.cmd-suggest-item.active .cmd-suggest-icon {
  opacity: 1;
}

.cmd-suggest-item:hover {
  background: var(--ashell-hover, rgba(255, 255, 255, 0.06));
}

.cmd-suggest-item.active {
  background: color-mix(in srgb, var(--ashell-primary) 18%, transparent);
}

.cmd-suggest-cmd {
  color: var(--ashell-text-strong, #e6e6e6);
  white-space: nowrap;
  flex-shrink: 0;
  min-width: 60px;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
}

.cmd-suggest-item.active .cmd-suggest-cmd {
  color: var(--ashell-primary, #80b5ff);
}

.cmd-suggest-desc {
  color: var(--ashell-text-muted, rgba(255, 255, 255, 0.55));
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  flex: 1;
  min-width: 0;
}

.cmd-suggest-desc.muted {
  color: var(--ashell-text-subtle, rgba(255, 255, 255, 0.4));
  font-style: italic;
}

.cmd-suggest-block {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 0;
  margin-left: 4px;
  background: var(--ashell-hover, rgba(255, 255, 255, 0.06));
  border: none;
  border-radius: 4px;
  color: var(--ashell-text-muted, rgba(255, 255, 255, 0.55));
  font-size: calc(15px * var(--ashell-ui-font-scale, 1));
  line-height: 1;
  cursor: pointer;
  opacity: 0.85;
  transition: opacity 80ms ease, background 80ms ease, color 80ms ease;
}

.cmd-suggest-item:hover .cmd-suggest-block,
.cmd-suggest-item.active .cmd-suggest-block {
  opacity: 1;
}

.cmd-suggest-block:hover {
  background: color-mix(in srgb, var(--ashell-danger) 15%, transparent);
  color: var(--ashell-danger);
}

.cmd-suggest-footer {
  display: flex;
  justify-content: flex-end;
  padding: 2px 12px 0;
  margin-top: 2px;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle, rgba(255, 255, 255, 0.4));
  border-top: 1px solid var(--ashell-border-soft, rgba(255, 255, 255, 0.06));
}

.suggest-fade-enter-active,
.suggest-fade-leave-active {
  transition: opacity 100ms ease, transform 100ms ease;
}
.suggest-fade-enter-from,
.suggest-fade-leave-to {
  opacity: 0;
  transform: translateY(-4px);
}

/* ===== 连接中浮层 ===== */
.connecting-overlay {
  position: absolute;
  inset: 0;
  z-index: 8;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 20px;
  background: rgba(0, 0, 0, 0.38);
  backdrop-filter: blur(12px);
  -webkit-backdrop-filter: blur(12px);
}

.connecting-spinner {
  position: relative;
  width: 56px;
  height: 56px;
  display: flex;
  align-items: center;
  justify-content: center;
}

.connecting-spinner-ring {
  position: absolute;
  inset: 0;
  border-radius: 50%;
  border: 2px solid transparent;
  border-top-color: var(--ashell-primary, #80b5ff);
  border-right-color: var(--ashell-primary, #80b5ff);
  animation: connecting-spin 0.9s linear infinite;
}

.connecting-spinner-dot {
  width: 10px;
  height: 10px;
  border-radius: 50%;
  background: var(--ashell-primary, #80b5ff);
  opacity: 0.35;
  animation: connecting-pulse 1.8s ease-in-out infinite;
}

@keyframes connecting-spin {
  to {
    transform: rotate(360deg);
  }
}

@keyframes connecting-pulse {
  0%, 100% {
    opacity: 0.15;
    transform: scale(0.75);
  }
  50% {
    opacity: 0.5;
    transform: scale(1.15);
  }
}

.connecting-info {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 5px;
}

.connecting-label {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, rgba(255, 255, 255, 0.55));
  letter-spacing: 0.4px;
}

.connecting-elapsed {
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, rgba(255, 255, 255, 0.55));
  opacity: 0.7;
  font-variant-numeric: tabular-nums;
}

.connecting-target {
  font-size: calc(14px * var(--ashell-ui-font-scale, 1));
  font-family: var(--ashell-mono);
  color: var(--ashell-text-strong, #e6e6e6);
  font-weight: 500;
}

.connecting-dots {
  display: flex;
  gap: 6px;
  height: 8px;
  align-items: center;
}

.connecting-dots span {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--ashell-primary, #80b5ff);
  animation: connecting-wave 1.4s ease-in-out infinite;
}

.connecting-dots span:nth-child(2) {
  animation-delay: 0.2s;
}

.connecting-dots span:nth-child(3) {
  animation-delay: 0.4s;
}

@keyframes connecting-wave {
  0%, 60%, 100% {
    opacity: 0.3;
    transform: translateY(0);
  }
  30% {
    opacity: 1;
    transform: translateY(-4px);
  }
}

.connecting-cancel {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 5px 16px;
  background: transparent;
  border: 1px solid var(--ashell-border, rgba(255, 255, 255, 0.12));
  border-radius: 6px;
  color: var(--ashell-text-muted, rgba(255, 255, 255, 0.55));
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  cursor: pointer;
  transition: background 120ms ease, border-color 120ms ease,
    color 120ms ease;
}

.connecting-cancel:hover {
  border-color: var(--ashell-primary, #80b5ff);
  color: var(--ashell-primary, #80b5ff);
  background: color-mix(in srgb, var(--ashell-primary) 10%, transparent);
}

.connecting-fade-enter-active,
.connecting-fade-leave-active {
  transition: opacity 250ms ease;
}
.connecting-fade-enter-from,
.connecting-fade-leave-to {
  opacity: 0;
}
</style>

<style>
/*
 * DOM 渲染器回退路径（壁纸/窗口透明/WebGL 不可用时）的下划线光标加粗。
 * xterm DomRenderer 在运行时生成的样式表把 underline 光标硬编码为
 * border-bottom 1px，同样没有配置项；这里用 !important 覆盖，粗细取容器上
 * 的 --ashell-cursor-underline-width（applyTermOptions 随设置写入），未设置
 * 时回退 2px（与默认配置一致）。颜色与 solid 样式仍沿用生成规则中的光标色。
 */
.xterm .xterm-cursor.xterm-cursor-underline {
  border-bottom-width: var(--ashell-cursor-underline-width, 2px) !important;
  height: calc(100% - var(--ashell-cursor-underline-width, 2px)) !important;
}
</style>
