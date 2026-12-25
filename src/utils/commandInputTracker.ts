/**
 * 命令建议的输入跟踪状态机（纯逻辑，不依赖 Vue / DOM / xterm 类实例）。
 *
 * 核心安全不变量：
 * 1. 密码提示行上（含 sudo/ssh/mysql/passwd/read -s 等）既不弹建议，也不累积候选命令；
 * 2. Enter 学习前必须确认输入确实被终端回显在命令行上（或从明确的 shell 提示符后读出）——
 *    ECHO 关闭时键入的密码不会出现在 xterm 屏幕缓冲里，因此即使提示文本不匹配任何正则
 *    （如 `sudo -p '>> '`、`read -s` 无提示）也不会被记成命令；
 * 3. 粘贴/多行块、Tab 补全、方向键等不直接逐行落库，避免把多行交互应答或粘贴的密码写进历史；
 * 4. 含内嵌密码/密钥的命令（isCommandSafeForHistory）一律不学习。
 */

import {
  extractShellCommandFromLine,
  isCommandSafeForHistory,
  isPasswordPromptLine,
  isSensitiveCommand,
  lineEchoesCandidate,
} from "./commandPrivacy"

export interface LineCapture {
  read: () => string | null
  dispose: () => void
}

export interface CommandInputEnv {
  isAlternateScreen: () => boolean
  isSudoPromptActive: () => boolean
  /** 光标所在逻辑行中光标之前的可见文本（含提示符、已回显输入） */
  getLineBeforeCursor: () => string
  /** 光标所在完整逻辑行（拼接折行） */
  getLogicalLine: () => string
  /** 用 xterm marker 锚定当前行，供延迟回显校验读取；不支持时返回 null */
  captureLogicalLine: () => LineCapture | null
}

export interface CommandInputTrackerOptions {
  env: CommandInputEnv
  onLearn: (cmd: string) => void
  /** Enter 时若输入回显尚未到达，在这些毫秒延迟后复查（默认 [120, 300]） */
  echoCheckDelaysMs?: readonly number[]
  setTimer?: (fn: () => void, ms: number) => unknown
  clearTimer?: (id: unknown) => void
}

/** "dismiss" = 关闭建议弹窗；"update" = 重新计算建议；"none" = 不改动弹窗 */
export type TrackerSignal = "dismiss" | "update" | "none"

const BRACKETED_PASTE_START = "\x1b[200~"
const BRACKETED_PASTE_END = "\x1b[201~"
const DEFAULT_ECHO_CHECK_DELAYS = [120, 300] as const

export class CommandInputTracker {
  private readonly env: CommandInputEnv
  private readonly onLearn: (cmd: string) => void
  private readonly echoCheckDelays: readonly number[]
  private readonly setTimer: (fn: () => void, ms: number) => unknown
  private readonly clearTimer: (id: unknown) => void

  private buffer = ""
  private reliable = true
  private disposed = false
  private readonly timers = new Set<unknown>()
  private readonly captureDisposers = new Set<() => void>()

  constructor(options: CommandInputTrackerOptions) {
    this.env = options.env
    this.onLearn = options.onLearn
    this.echoCheckDelays = options.echoCheckDelaysMs ?? DEFAULT_ECHO_CHECK_DELAYS
    this.setTimer =
      options.setTimer ??
      ((fn: () => void, ms: number): unknown => globalThis.setTimeout(fn, ms))
    this.clearTimer =
      options.clearTimer ??
      ((id: unknown): void => {
        globalThis.clearTimeout(id as ReturnType<typeof globalThis.setTimeout>)
      })
  }

  /** 当前输入框文本（供补全接受时计算后缀/退格数）。 */
  getInput(): string {
    return this.buffer
  }

  /** 补全接受后同步输入状态，使随后回车仍能学到完整命令。 */
  setInput(value: string): void {
    this.buffer = value
    this.reliable = true
  }

  /** 当前可用于匹配建议的查询串；null 表示应关闭弹窗。 */
  getSuggestQuery(): string | null {
    if (this.disposed || this.env.isAlternateScreen() || this.isInputBlocked()) {
      return null
    }
    if (!this.buffer || this.buffer.startsWith(" ")) return null
    // 正在键入含密命令时也不弹补全，避免把密码片段周边内容铺在屏幕上
    if (isSensitiveCommand(this.buffer)) return null
    return this.buffer
  }

  /** term.onData 入口：只观察输入，不修改发送给远端的数据流。 */
  handleInput(data: string): TrackerSignal {
    if (this.disposed) return "none"
    if (this.env.isAlternateScreen()) {
      this.resetLine()
      return "dismiss"
    }

    // Bracketed paste 包裹本身以 ESC 开头，必须先于普通 ESC 序列处理
    if (data.startsWith(BRACKETED_PASTE_START)) {
      let inner = data.slice(BRACKETED_PASTE_START.length)
      if (inner.endsWith(BRACKETED_PASTE_END)) {
        inner = inner.slice(0, -BRACKETED_PASTE_END.length)
      }
      if (/[\r\n]/.test(inner)) {
        this.buffer = ""
        this.reliable = false
        return "dismiss"
      }
      data = inner
      if (!data) return "dismiss"
    } else if (data.startsWith("\x1b")) {
      // 方向键 / Home / End / 函数键等：buffer 不再与屏幕光标位置同步
      this.buffer = ""
      this.reliable = false
      return "dismiss"
    }

    // 非单键 Enter 的换行块（未开启 bracketed paste 时的粘贴 "cmd\r"、多行脚本等）：
    // 每行可能是程序提示的应答甚至密码，不能逐行直接入库，也不在 onData 阶段学习。
    if (/[\r\n]/.test(data) && data !== "\r" && data !== "\n") {
      this.buffer = ""
      this.reliable = false
      return "dismiss"
    }

    if (data === "\r" || data === "\n") {
      this.submitCurrentLine()
      this.resetLine()
      return "dismiss"
    }

    if (data === "\x7f" || data === "\b") {
      if (this.reliable) this.buffer = this.buffer.slice(0, -1)
      return "update"
    }

    // Ctrl+C / Ctrl+U 清行
    if (data === "\x03" || data === "\x15") {
      this.resetLine()
      return "dismiss"
    }

    // Ctrl+W 删除前一个单词
    if (data === "\x17") {
      if (this.reliable) this.buffer = this.buffer.replace(/\S+\s*$/, "")
      return "update"
    }

    // Tab 补全或其余控制键（Ctrl+R 反搜、Ctrl+A/E 移光标等）会改写行内容：
    // 清空本地线性缓冲并标记不可靠，回车时改从终端提示符行提取
    if (data === "\t" || (data.length === 1 && data.charCodeAt(0) < 32)) {
      this.buffer = ""
      this.reliable = false
      return "dismiss"
    }

    const printable = data.replace(/[\x00-\x1f\x7f]/g, "")
    if (!printable) return "dismiss"

    if (this.isInputBlocked()) {
      this.buffer = ""
      this.reliable = false
      return "dismiss"
    }

    this.buffer += printable
    return "update"
  }

  /** xterm 输出解析完成回调：密码提示出现时立即撤掉建议并丢弃候选缓冲。 */
  handleOutput(): TrackerSignal {
    if (this.disposed) return "none"
    if (this.env.isAlternateScreen()) {
      this.resetLine()
      return "dismiss"
    }
    if (this.env.isSudoPromptActive() || isPasswordPromptLine(this.env.getLineBeforeCursor())) {
      this.buffer = ""
      this.reliable = false
      return "dismiss"
    }
    return "none"
  }

  dispose(): void {
    if (this.disposed) return
    this.disposed = true
    for (const id of this.timers) this.clearTimer(id)
    this.timers.clear()
    for (const disposeCapture of [...this.captureDisposers]) disposeCapture()
    this.captureDisposers.clear()
    this.resetLine()
  }

  private isInputBlocked(): boolean {
    return this.env.isSudoPromptActive() || isPasswordPromptLine(this.env.getLineBeforeCursor())
  }

  private resetLine(): void {
    this.buffer = ""
    this.reliable = true
  }

  private submitCurrentLine(): void {
    if (this.env.isAlternateScreen() || this.isInputBlocked()) return

    if (!this.reliable) {
      // 方向键召回 / 光标移动 / Tab 补全后：只从带明确 shell 提示符的可见行提取
      const fromScreen = extractShellCommandFromLine(this.env.getLogicalLine())
      if (fromScreen && isCommandSafeForHistory(fromScreen)) {
        this.onLearn(fromScreen)
      }
      return
    }

    if (!this.buffer || this.buffer.startsWith(" ")) return
    const candidate = this.buffer.trim()
    if (!isCommandSafeForHistory(candidate)) return

    // 常见路径：回车前回显已到，立即入库
    if (
      lineEchoesCandidate(this.env.getLineBeforeCursor(), candidate) ||
      lineEchoesCandidate(this.env.getLogicalLine(), candidate)
    ) {
      this.onLearn(candidate)
      return
    }

    // 高延迟链路下最后几个字符的回显可能还在途中：锚定当前行短窗口复查。
    // 密码输入因从未回显，永远不会通过此校验。
    this.scheduleEchoVerification(candidate)
  }

  private scheduleEchoVerification(candidate: string): void {
    const delays = this.echoCheckDelays
    if (delays.length === 0) return

    const capture = this.env.captureLogicalLine()
    const localTimers = new Set<unknown>()
    let remaining = delays.length
    let finished = false

    const cleanup = () => {
      if (finished) return
      finished = true
      for (const id of localTimers) {
        this.clearTimer(id)
        this.timers.delete(id)
      }
      localTimers.clear()
      if (capture) {
        this.captureDisposers.delete(cleanup)
        capture.dispose()
      }
    }

    if (capture) this.captureDisposers.add(cleanup)

    const readLine = (): string | null =>
      capture ? capture.read() : this.env.getLogicalLine()

    for (const delay of delays) {
      const id = this.setTimer(() => {
        localTimers.delete(id)
        this.timers.delete(id)
        if (finished || this.disposed) return

        remaining--
        const line = readLine()
        if (line === null) {
          // 屏幕被清屏等操作重建，锚定行已失效，放弃本次学习
          cleanup()
          return
        }

        if (!isPasswordPromptLine(line) && lineEchoesCandidate(line, candidate)) {
          this.onLearn(candidate)
          cleanup()
          return
        }

        if (remaining <= 0) cleanup()
      }, delay)
      localTimers.add(id)
      this.timers.add(id)
    }
  }
}
