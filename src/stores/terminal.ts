import { defineStore } from "pinia"
import { reactive, ref, watch } from "vue"
import type { ITheme } from "@xterm/xterm"
import { getStoredToken, request } from "@/api/client"
import { detectMac, detectWindows, isTauri } from "@/utils/platform"
import { notifySettingsChanged } from "@/utils/settingsSync"
import {
  defaultTerminalTheme,
  mergeTerminalTheme,
  resolveCurrentTerminalTheme,
  type TerminalThemeName,
} from "@/theme/terminal"
import type { TerminalThemePreset } from "@/theme/terminalPresets"
import { guessVariant, toSchemeJson } from "@/theme/terminalImport"

export type CursorStyle = "block" | "underline" | "bar"
export type RightClickAction = "paste" | "smart" | "contextMenu" | "none"
export type LeftClickAction = "copyOnSelect" | "copyAndMiddlePaste" | "middlePasteOnly" | "none"
export type DisconnectAction = "keep" | "closeTab" | "closeWindow"

/** 毛玻璃风格（macOS）。light = 轻盈 NSVisualEffectView；rich = 浓郁 Liquid Glass（macOS 26+，旧系统自动降级）。 */
export type WindowBlurStyle = "light" | "rich"

export interface TerminalConfig {
  fontSize: number
  fontFamily: string
  cursorStyle: CursorStyle
  cursorBlink: boolean
  cursorWidth: number
  rightClickAction: RightClickAction
  leftClickAction: LeftClickAction
  disconnectAction: DisconnectAction
  darkTheme: ITheme
  lightTheme: ITheme
  webglEnabled: boolean
  webLinksEnabled: boolean
  unicode11Enabled: boolean
  searchHotkeyEnabled: boolean
  ligaturesEnabled: boolean
  /** 读屏模式（xterm screenReaderMode）：把终端输出同步到 aria-live 区域供屏幕阅读器朗读，开启后有少量性能开销 */
  screenReaderEnabled: boolean
  progressEnabled: boolean
  commandSuggestEnabled: boolean
  /** 行时间戳：在终端左侧 gutter 按行显示该行输出/指令到达的时间 */
  lineTimestampEnabled: boolean
  /** 行时间戳格式串，支持 YYYY MM DD HH mm ss SSS 记号与任意文字 */
  lineTimestampFormat: string
  /** 行时间戳文字颜色 */
  lineTimestampColor: string
  scrollback: number
  autoReconnect: boolean
  tabShortcutsEnabled: boolean
}

/** 用户导入的自定义终端主题（含名称与完整配色），持久化到 localStorage。 */
export interface CustomTerminalTheme {
  id: string
  name: string
  theme: ITheme
}

const STORAGE_KEY = "ashell:terminal-config"

/**
 * 字体预设列表。每个 value 是完整的 CSS font-family 回退链。
 *
 * CJK 回退说明：所有预设末尾都追加了跨平台中文字体（PingFang SC / Microsoft
 * YaHei / Noto Sans CJK SC），确保 xterm WebGL 渲染器在构建字形图集时能为
 * 中文找到合适的字形，而不是走浏览器兜底导致模糊、宽度错位、中英文高低不齐。
 * 顺序：英文等宽主字体 → 其他英文等宽 fallback → CJK 字体 → monospace 兜底。
 */
export const FONT_FAMILY_PRESETS: { label: string; value: string }[] = [
  { label: "Fira Code", value: "'Fira Code', 'JetBrains Mono', Menlo, Consolas, 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace" },
  { label: "JetBrains Mono", value: "'JetBrains Mono', 'Fira Code', Menlo, Consolas, 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace" },
  { label: "Cascadia Code", value: "'Cascadia Code', 'Cascadia Mono', Consolas, 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace" },
  { label: "Source Code Pro", value: "'Source Code Pro', Menlo, Consolas, 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace" },
  { label: "Menlo", value: "Menlo, Monaco, Consolas, 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace" },
  { label: "Consolas", value: "Consolas, 'Courier New', 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace" },
  { label: "System Monospace", value: "ui-monospace, SFMono-Regular, Menlo, Consolas, 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace" },
]

export const FONT_SIZE_MIN = 10
export const FONT_SIZE_MAX = 24
export const SCROLLBACK_MIN = 0
export const SCROLLBACK_MAX = 100000
/** 光标粗细（CSS px）：竖线光标的宽度 / 下划线光标的高度，方块光标不适用 */
export const CURSOR_WIDTH_MIN = 1
export const CURSOR_WIDTH_MAX = 6

const DEFAULT_CONFIG: TerminalConfig = {
  fontSize: 13,
  fontFamily: FONT_FAMILY_PRESETS[0]!.value,
  cursorStyle: "block",
  cursorBlink: true,
  cursorWidth: 2,
  rightClickAction: "paste",
  leftClickAction: "copyOnSelect",
  disconnectAction: "keep",
  darkTheme: defaultTerminalTheme("dark"),
  lightTheme: defaultTerminalTheme("light"),
  webglEnabled: true,
  webLinksEnabled: true,
  unicode11Enabled: true,
  searchHotkeyEnabled: true,
  ligaturesEnabled: false,
  screenReaderEnabled: false,
  progressEnabled: true,
  commandSuggestEnabled: true,
  lineTimestampEnabled: false,
  lineTimestampFormat: "YYYY-MM-DD HH:mm:ss",
  lineTimestampColor: "#7d8590",
  scrollback: 5000,
  autoReconnect: false,
  tabShortcutsEnabled: true,
}

function clampFontSize(n: unknown): number {
  const v = typeof n === "number" && Number.isFinite(n) ? n : DEFAULT_CONFIG.fontSize
  return Math.min(FONT_SIZE_MAX, Math.max(FONT_SIZE_MIN, Math.round(v)))
}

function isCursorStyle(v: unknown): v is CursorStyle {
  return v === "block" || v === "underline" || v === "bar"
}

function clampCursorWidth(n: unknown): number {
  const v = typeof n === "number" && Number.isFinite(n) ? n : DEFAULT_CONFIG.cursorWidth
  return Math.min(CURSOR_WIDTH_MAX, Math.max(CURSOR_WIDTH_MIN, Math.round(v)))
}

function isRightClickAction(v: unknown): v is RightClickAction {
  return v === "paste" || v === "smart" || v === "contextMenu" || v === "none"
}

function isLeftClickAction(v: unknown): v is LeftClickAction {
  return (
    v === "copyOnSelect" ||
    v === "copyAndMiddlePaste" ||
    v === "middlePasteOnly" ||
    v === "none"
  )
}

function isDisconnectAction(v: unknown): v is DisconnectAction {
  return v === "keep" || v === "closeTab" || v === "closeWindow"
}

/** 行时间戳格式串：空/超长回退默认，其余原样保存（记号在渲染时解析） */
function normalizeTimestampFormat(v: unknown): string {
  if (typeof v !== "string") return DEFAULT_CONFIG.lineTimestampFormat
  const trimmed = v.trim()
  if (trimmed.length === 0 || trimmed.length > 64) return DEFAULT_CONFIG.lineTimestampFormat
  return trimmed
}

/** 行时间戳颜色：仅接受 #rgb / #rrggbb / #rrggbbaa */
function normalizeTimestampColor(v: unknown): string {
  if (typeof v !== "string") return DEFAULT_CONFIG.lineTimestampColor
  return /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(v.trim())
    ? v.trim()
    : DEFAULT_CONFIG.lineTimestampColor
}

function loadConfig(): TerminalConfig {
  if (typeof localStorage === "undefined") return { ...DEFAULT_CONFIG }
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return { ...DEFAULT_CONFIG }
    const parsed = JSON.parse(raw) as Partial<TerminalConfig>
    return {
      fontSize: clampFontSize(parsed.fontSize),
      fontFamily:
        typeof parsed.fontFamily === "string" && parsed.fontFamily.trim().length > 0
          ? parsed.fontFamily
          : DEFAULT_CONFIG.fontFamily,
      cursorStyle: isCursorStyle(parsed.cursorStyle)
        ? parsed.cursorStyle
        : DEFAULT_CONFIG.cursorStyle,
      cursorBlink:
        typeof parsed.cursorBlink === "boolean"
          ? parsed.cursorBlink
          : DEFAULT_CONFIG.cursorBlink,
      cursorWidth: clampCursorWidth(parsed.cursorWidth),
      rightClickAction: isRightClickAction(parsed.rightClickAction)
        ? parsed.rightClickAction
        : DEFAULT_CONFIG.rightClickAction,
      leftClickAction: isLeftClickAction(parsed.leftClickAction)
        ? parsed.leftClickAction
        : DEFAULT_CONFIG.leftClickAction,
      disconnectAction: isDisconnectAction(parsed.disconnectAction)
        ? parsed.disconnectAction
        : DEFAULT_CONFIG.disconnectAction,
      darkTheme: mergeTerminalTheme("dark", parsed.darkTheme as Partial<ITheme> | undefined),
      lightTheme: mergeTerminalTheme("light", parsed.lightTheme as Partial<ITheme> | undefined),
      webglEnabled:
        typeof parsed.webglEnabled === "boolean"
          ? parsed.webglEnabled
          : DEFAULT_CONFIG.webglEnabled,
      webLinksEnabled:
        typeof parsed.webLinksEnabled === "boolean"
          ? parsed.webLinksEnabled
          : DEFAULT_CONFIG.webLinksEnabled,
      unicode11Enabled:
        typeof parsed.unicode11Enabled === "boolean"
          ? parsed.unicode11Enabled
          : DEFAULT_CONFIG.unicode11Enabled,
      searchHotkeyEnabled:
        typeof parsed.searchHotkeyEnabled === "boolean"
          ? parsed.searchHotkeyEnabled
          : DEFAULT_CONFIG.searchHotkeyEnabled,
      ligaturesEnabled:
        typeof parsed.ligaturesEnabled === "boolean"
          ? parsed.ligaturesEnabled
          : DEFAULT_CONFIG.ligaturesEnabled,
      screenReaderEnabled:
        typeof parsed.screenReaderEnabled === "boolean"
          ? parsed.screenReaderEnabled
          : DEFAULT_CONFIG.screenReaderEnabled,
      progressEnabled:
        typeof parsed.progressEnabled === "boolean"
          ? parsed.progressEnabled
          : DEFAULT_CONFIG.progressEnabled,
      commandSuggestEnabled:
        typeof parsed.commandSuggestEnabled === "boolean"
          ? parsed.commandSuggestEnabled
          : DEFAULT_CONFIG.commandSuggestEnabled,
      lineTimestampEnabled:
        typeof parsed.lineTimestampEnabled === "boolean"
          ? parsed.lineTimestampEnabled
          : DEFAULT_CONFIG.lineTimestampEnabled,
      lineTimestampFormat: normalizeTimestampFormat(parsed.lineTimestampFormat),
      lineTimestampColor: normalizeTimestampColor(parsed.lineTimestampColor),
      scrollback:
        typeof parsed.scrollback === "number" &&
        Number.isFinite(parsed.scrollback) &&
        parsed.scrollback >= 0
          ? Math.min(SCROLLBACK_MAX, Math.round(parsed.scrollback))
          : DEFAULT_CONFIG.scrollback,
      autoReconnect:
        typeof parsed.autoReconnect === "boolean"
          ? parsed.autoReconnect
          : DEFAULT_CONFIG.autoReconnect,
      tabShortcutsEnabled:
        typeof parsed.tabShortcutsEnabled === "boolean"
          ? parsed.tabShortcutsEnabled
          : DEFAULT_CONFIG.tabShortcutsEnabled,
    }
  } catch {
    return { ...DEFAULT_CONFIG }
  }
}

export const useTerminalStore = defineStore("terminal", () => {
  const initial = loadConfig()
  const fontSize = ref<number>(initial.fontSize)
  const fontFamily = ref<string>(initial.fontFamily)
  const cursorStyle = ref<CursorStyle>(initial.cursorStyle)
  const cursorBlink = ref<boolean>(initial.cursorBlink)
  const cursorWidth = ref<number>(initial.cursorWidth)
  const rightClickAction = ref<RightClickAction>(initial.rightClickAction)
  const leftClickAction = ref<LeftClickAction>(initial.leftClickAction)
  const disconnectAction = ref<DisconnectAction>(initial.disconnectAction)

  const darkTheme = reactive<ITheme>({ ...initial.darkTheme })
  const lightTheme = reactive<ITheme>({ ...initial.lightTheme })

  const webglEnabled = ref<boolean>(initial.webglEnabled)
  const webLinksEnabled = ref<boolean>(initial.webLinksEnabled)
  const unicode11Enabled = ref<boolean>(initial.unicode11Enabled)
  const searchHotkeyEnabled = ref<boolean>(initial.searchHotkeyEnabled)
  const ligaturesEnabled = ref<boolean>(initial.ligaturesEnabled)
  const screenReaderEnabled = ref<boolean>(initial.screenReaderEnabled)
  const progressEnabled = ref<boolean>(initial.progressEnabled)
  const commandSuggestEnabled = ref<boolean>(initial.commandSuggestEnabled)
  const lineTimestampEnabled = ref<boolean>(initial.lineTimestampEnabled)
  const lineTimestampFormat = ref<string>(initial.lineTimestampFormat)
  const lineTimestampColor = ref<string>(initial.lineTimestampColor)
  const scrollback = ref<number>(initial.scrollback)
  const autoReconnect = ref<boolean>(initial.autoReconnect)
  const tabShortcutsEnabled = ref<boolean>(initial.tabShortcutsEnabled)

  /** 窗口透明度 (0.3 – 1.0)。1 = 完全不透明。控制 WebView 内容层 alpha。 */
  const WINDOW_OPACITY_KEY = "ashell:window-opacity"
  const windowOpacity = ref<number>(loadWindowOpacity())

  /** 毛玻璃模糊开关。true = 原生模糊（Windows Acrylic / macOS Liquid Glass 或 NSVisualEffectView），false = 纯透明无模糊。 */
  const WINDOW_BLUR_KEY = "ashell:window-blur"
  const windowBlur = ref<boolean>(loadWindowBlur())

  /** 毛玻璃风格（仅 macOS 生效）。默认浓郁（Liquid Glass），模糊观感明显；轻盈档为传统 NSVisualEffectView 磨砂。 */
  const WINDOW_BLUR_STYLE_KEY = "ashell:window-blur-style"
  const windowBlurStyle = ref<WindowBlurStyle>(loadWindowBlurStyle())

  /** 毛玻璃色罩浓度 (0 – 1)。0 = 纯模糊无色罩，1 = 色罩完全不透明（模糊被盖死）。 */
  const ACRYLIC_TINT_KEY = "ashell:acrylic-tint"
  const acrylicTint = ref<number>(loadAcrylicTint())

  /** 壁纸透明度 (0 – 1)。1 = 完全不透明，0 = 完全透明。 */
  const WALLPAPER_OPACITY_KEY = "ashell:wallpaper-opacity"
  const wallpaperOpacity = ref<number>(loadWallpaperOpacity())

  function loadWindowOpacity(): number {
    if (typeof localStorage === "undefined") return 1
    const raw = localStorage.getItem(WINDOW_OPACITY_KEY)
    const n = raw ? Number(raw) : NaN
    if (!Number.isFinite(n)) return 1
    return Math.min(1, Math.max(0.3, n))
  }

  function loadWindowBlur(): boolean {
    if (typeof localStorage === "undefined") return true
    return localStorage.getItem(WINDOW_BLUR_KEY) !== "false"
  }

  function loadWindowBlurStyle(): WindowBlurStyle {
    if (typeof localStorage === "undefined") return "rich"
    return localStorage.getItem(WINDOW_BLUR_STYLE_KEY) === "light" ? "light" : "rich"
  }

  function loadAcrylicTint(): number {
    // 默认 0.27 ≈ alpha 70，朦胧磨砂观感（历史未配置用户与旧版固定值对齐）
    if (typeof localStorage === "undefined") return 0.27
    const raw = localStorage.getItem(ACRYLIC_TINT_KEY)
    const n = raw ? Number(raw) : NaN
    if (!Number.isFinite(n)) return 0.27
    return Math.min(1, Math.max(0, n))
  }

  function loadWallpaperOpacity(): number {
    if (typeof localStorage === "undefined") return 1
    const raw = localStorage.getItem(WALLPAPER_OPACITY_KEY)
    const n = raw ? Number(raw) : NaN
    if (!Number.isFinite(n)) return 1
    return Math.min(1, Math.max(0, n))
  }

  function setWindowOpacity(v: number) {
    const clamped = Math.min(1, Math.max(0.3, v))
    // 启动自应用（useWindowControls）传入当前值，未变化时不广播
    const changed = clamped !== windowOpacity.value
    windowOpacity.value = clamped
    try {
      localStorage.setItem(WINDOW_OPACITY_KEY, String(clamped))
    } catch {
      // ignore
    }
    document.documentElement.style.setProperty(
      "--ashell-bg-alpha",
      String(clamped),
    )
    applyWindowEffect()
    if (changed) notifySettingsChanged()
  }

  function setWindowBlur(v: boolean) {
    const changed = v !== windowBlur.value
    windowBlur.value = v
    try {
      localStorage.setItem(WINDOW_BLUR_KEY, String(v))
    } catch {
      // ignore
    }
    applyWindowEffect()
    if (changed) notifySettingsChanged()
  }

  function setWindowBlurStyle(v: WindowBlurStyle) {
    const changed = v !== windowBlurStyle.value
    windowBlurStyle.value = v
    try {
      localStorage.setItem(WINDOW_BLUR_STYLE_KEY, v)
    } catch {
      // ignore
    }
    applyWindowEffect()
    if (changed) notifySettingsChanged()
  }

  function setAcrylicTint(v: number) {
    const clamped = Math.min(1, Math.max(0, v))
    const changed = clamped !== acrylicTint.value
    acrylicTint.value = clamped
    try {
      localStorage.setItem(ACRYLIC_TINT_KEY, String(clamped))
    } catch {
      // ignore
    }
    applyWindowEffect()
    if (changed) notifySettingsChanged()
  }

  function setWallpaperOpacity(v: number) {
    const clamped = Math.min(1, Math.max(0, v))
    const changed = clamped !== wallpaperOpacity.value
    wallpaperOpacity.value = clamped
    try {
      localStorage.setItem(WALLPAPER_OPACITY_KEY, String(clamped))
    } catch {
      // ignore
    }
    document.documentElement.style.setProperty(
      "--ashell-wallpaper-opacity",
      String(clamped),
    )
    if (changed) notifySettingsChanged()
  }

  /**
   * 根据当前 blur + opacity 配置应用原生窗口效果。
   *
   * - blur === false：清除效果（纯透明，无模糊）
   * - blur === true：按平台启用原生毛玻璃
   *   - Windows：Acrylic（DWM 系统背景路径）
   *   - macOS：按毛玻璃风格选择材质——浓郁 = Liquid Glass（macOS 26+，
   *     模糊观感最强；旧系统由 tauri 自动降级到同数组的
   *     UnderWindowBackground），轻盈 = UnderWindowBackground
   *     （NSVisualEffectView behind-window 混合模式）。state 跟随窗口
   *     激活态（失焦自动降饱和变暗，与系统原生应用一致）
   *   - Linux：无原生模糊支持，清除效果退化为纯透明
   *
   * 色罩 alpha 不能跟随窗口透明度（1.0 → 255 会让色罩完全不透明，把亚克力
   * 模糊背景整个盖死，表现为"开启毛玻璃后窗口透明失效"）。模糊的浓淡由
   * App.vue 的 .acrylic-tint-layer DOM 色罩层控制；内容层的透明度仍由
   * --ashell-bg-alpha 控制。
   */
  async function applyWindowEffect() {
    if (!isTauri) return
    try {
      const { getCurrentWindow, Effect, EffectState } = await import(
        "@tauri-apps/api/window"
      )
      const win = getCurrentWindow()
      if (!windowBlur.value) {
        await win.clearEffects()
        return
      }
      if (detectWindows()) {
        // 只传 effects 不传 color：Windows 11 的 DWM 系统背景路径
        // （window-vibrancy 的 DWMSBT_TRANSIENTWINDOW）完全忽略 color，
        // 各 Windows 版本行为一致。
        await win.setEffects({ effects: [Effect.Acrylic] })
      } else if (detectMac()) {
        // acrylic 是 Windows 独有效果，macOS 传它会被 tao 静默过滤，
        // 表现为"只有透明没有模糊"的假毛玻璃。
        // 浓郁档同时声明 Liquid Glass 与 UnderWindowBackground：
        // macOS 26+ 应用前者，15 及以下自动降级为后者。
        const effects =
          windowBlurStyle.value === "rich"
            ? [Effect.LiquidGlassRegular, Effect.UnderWindowBackground]
            : [Effect.UnderWindowBackground]
        await win.setEffects({
          effects,
          state: EffectState.FollowsWindowActiveState,
        })
      } else {
        // Linux / 其他平台无原生模糊支持，退化为纯透明
        await win.clearEffects()
      }
    } catch {
      // 效果调用失败 — 静默忽略，CSS 透明仍生效
    }
  }

  /** hex(#rrggbb) → rgba(r, g, b, alpha)。用于终端背景注入透明度。 */
  function hexToRgba(hex: string, alpha: number): string {
    const m = /^#([0-9a-f]{6})$/i.exec(hex)
    if (!m) return hex
    const r = parseInt(m[1]!.slice(0, 2), 16)
    const g = parseInt(m[1]!.slice(2, 4), 16)
    const b = parseInt(m[1]!.slice(4, 6), 16)
    return `rgba(${r}, ${g}, ${b}, ${alpha})`
  }

  /** 通过 Tauri 命令枚举到的系统字体族名（仅家族名，不含 fallback 链）。空数组表示未加载或加载失败。 */
  const systemFonts = ref<string[]>([])
  const systemFontsLoading = ref(false)
  let systemFontsLoaded = false

  async function loadSystemFonts(force = false): Promise<string[]> {
    if (!force && systemFontsLoaded) return systemFonts.value
    if (systemFontsLoading.value) return systemFonts.value
    systemFontsLoading.value = true
    try {
      const list = isTauri
        ? await (async () => {
            const { invoke } = await import("@tauri-apps/api/core")
            return invoke<string[]>("list_system_fonts")
          })()
        : await request<string[]>("/api/system/fonts")
      systemFonts.value = Array.isArray(list) ? list : []
      systemFontsLoaded = true
    } catch {
      systemFonts.value = []
    } finally {
      systemFontsLoading.value = false
    }
    return systemFonts.value
  }

  // 200ms 防抖：darkTheme/lightTheme 被 deep watch 且主题色选择器拖动时逐帧
  // 触发，未防抖时每帧都要全量 stringify + 同步写 localStorage
  let persistTimer: number | null = null
  function persist() {
    if (typeof localStorage === "undefined") return
    if (persistTimer !== null) window.clearTimeout(persistTimer)
    persistTimer = window.setTimeout(() => {
      persistTimer = null
      doPersist()
    }, 200)
  }

  function doPersist() {
    try {
      const data: TerminalConfig = {
        fontSize: fontSize.value,
        fontFamily: fontFamily.value,
        cursorStyle: cursorStyle.value,
        cursorBlink: cursorBlink.value,
        cursorWidth: cursorWidth.value,
        rightClickAction: rightClickAction.value,
        leftClickAction: leftClickAction.value,
        disconnectAction: disconnectAction.value,
        darkTheme: { ...darkTheme },
        lightTheme: { ...lightTheme },
        webglEnabled: webglEnabled.value,
        webLinksEnabled: webLinksEnabled.value,
        unicode11Enabled: unicode11Enabled.value,
        searchHotkeyEnabled: searchHotkeyEnabled.value,
        ligaturesEnabled: ligaturesEnabled.value,
        screenReaderEnabled: screenReaderEnabled.value,
        progressEnabled: progressEnabled.value,
        commandSuggestEnabled: commandSuggestEnabled.value,
        lineTimestampEnabled: lineTimestampEnabled.value,
        lineTimestampFormat: lineTimestampFormat.value,
        lineTimestampColor: lineTimestampColor.value,
        scrollback: scrollback.value,
        autoReconnect: autoReconnect.value,
        tabShortcutsEnabled: tabShortcutsEnabled.value,
      }
      localStorage.setItem(STORAGE_KEY, JSON.stringify(data))
    } catch {
      // ignore
    }
  }

  watch(
    [
      fontSize,
      fontFamily,
      cursorStyle,
      cursorBlink,
      cursorWidth,
      rightClickAction,
      leftClickAction,
      disconnectAction,
      webglEnabled,
      webLinksEnabled,
      unicode11Enabled,
      searchHotkeyEnabled,
      ligaturesEnabled,
      screenReaderEnabled,
      progressEnabled,
      commandSuggestEnabled,
      lineTimestampEnabled,
      lineTimestampFormat,
      lineTimestampColor,
      scrollback,
      autoReconnect,
      tabShortcutsEnabled,
    ],
    persist,
  )
  watch(darkTheme, persist, { deep: true })
  watch(lightTheme, persist, { deep: true })

  function resetDefaults() {
    fontSize.value = DEFAULT_CONFIG.fontSize
    fontFamily.value = DEFAULT_CONFIG.fontFamily
    cursorStyle.value = DEFAULT_CONFIG.cursorStyle
    cursorBlink.value = DEFAULT_CONFIG.cursorBlink
    cursorWidth.value = DEFAULT_CONFIG.cursorWidth
    rightClickAction.value = DEFAULT_CONFIG.rightClickAction
    leftClickAction.value = DEFAULT_CONFIG.leftClickAction
    disconnectAction.value = DEFAULT_CONFIG.disconnectAction
    webglEnabled.value = DEFAULT_CONFIG.webglEnabled
    webLinksEnabled.value = DEFAULT_CONFIG.webLinksEnabled
    unicode11Enabled.value = DEFAULT_CONFIG.unicode11Enabled
    searchHotkeyEnabled.value = DEFAULT_CONFIG.searchHotkeyEnabled
    ligaturesEnabled.value = DEFAULT_CONFIG.ligaturesEnabled
    screenReaderEnabled.value = DEFAULT_CONFIG.screenReaderEnabled
    progressEnabled.value = DEFAULT_CONFIG.progressEnabled
    commandSuggestEnabled.value = DEFAULT_CONFIG.commandSuggestEnabled
    lineTimestampEnabled.value = DEFAULT_CONFIG.lineTimestampEnabled
    lineTimestampFormat.value = DEFAULT_CONFIG.lineTimestampFormat
    lineTimestampColor.value = DEFAULT_CONFIG.lineTimestampColor
    scrollback.value = DEFAULT_CONFIG.scrollback
    autoReconnect.value = DEFAULT_CONFIG.autoReconnect
    tabShortcutsEnabled.value = DEFAULT_CONFIG.tabShortcutsEnabled
    resetTerminalThemes()
  }

  function setFontSize(n: number) {
    fontSize.value = clampFontSize(n)
  }

  /** 恢复默认字号（快捷键 font.zoomReset 使用） */
  function resetFontSize() {
    fontSize.value = DEFAULT_CONFIG.fontSize
  }

  function resetTerminalTheme(name: TerminalThemeName) {
    Object.assign(name === "dark" ? darkTheme : lightTheme, defaultTerminalTheme(name))
  }

  function resetTerminalThemes() {
    resetTerminalTheme("dark")
    resetTerminalTheme("light")
  }

  /**
   * 把预设 / 自定义主题的完整配色覆盖到目标（dark 或 light）上。
   * 写入 reactive 主题后由既有 watch 自动持久化并实时应用到所有终端。
   */
  function applyPresetTheme(preset: TerminalThemePreset, target: TerminalThemeName) {
    Object.assign(target === "dark" ? darkTheme : lightTheme, preset.theme)
  }

  /** 自定义主题（导入产生），持久化到 localStorage。 */
  const CUSTOM_THEMES_KEY = "ashell:terminal-custom-themes"

  function loadCustomThemes(): CustomTerminalTheme[] {
    if (typeof localStorage === "undefined") return []
    try {
      const raw = localStorage.getItem(CUSTOM_THEMES_KEY)
      if (!raw) return []
      const parsed = JSON.parse(raw) as unknown
      if (!Array.isArray(parsed)) return []
      const list: CustomTerminalTheme[] = []
      for (const item of parsed) {
        if (typeof item !== "object" || item === null) continue
        const { id, name, theme } = item as Record<string, unknown>
        if (typeof id !== "string" || typeof name !== "string") continue
        if (typeof theme !== "object" || theme === null) continue
        // 用亮度归属补全缺失键，过滤非法历史数据
        const variant = guessVariant(theme as Partial<ITheme>)
        list.push({
          id,
          name,
          theme: mergeTerminalTheme(variant, theme as Partial<ITheme>),
        })
      }
      return list
    } catch {
      return []
    }
  }

  const customThemes = ref<CustomTerminalTheme[]>(loadCustomThemes())

  watch(customThemes, persistCustomThemes, { deep: true })

  function persistCustomThemes() {
    if (typeof localStorage === "undefined") return
    try {
      localStorage.setItem(CUSTOM_THEMES_KEY, JSON.stringify(customThemes.value))
    } catch {
      // ignore
    }
  }

  /** 保存导入的主题到自定义列表并立即应用到目标。返回生成的 id。 */
  function addCustomTheme(name: string, theme: ITheme, target: TerminalThemeName): string {
    const id = `custom-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`
    customThemes.value.unshift({ id, name, theme: { ...theme } })
    applyPresetTheme({ id, name, variant: guessVariant(theme), theme }, target)
    return id
  }

  function removeCustomTheme(id: string) {
    customThemes.value = customThemes.value.filter((t) => t.id !== id)
  }

  /** 导出目标主题为 Windows Terminal 风格 scheme JSON 字符串。 */
  function exportThemeJson(name: string, target: TerminalThemeName): string {
    return toSchemeJson(name, target === "dark" ? darkTheme : lightTheme)
  }

  /** 给 TerminalView 用：返回当前已解析主题的快照。背景色注入窗口透明度。 */
  function getActiveTerminalTheme(): ITheme {
    const base = resolveCurrentTerminalTheme() === "dark" ? darkTheme : lightTheme
    const theme = { ...base }
    if (wallpaperUrl.value) {
      // 壁纸模式下背景完全透明，让壁纸透过显示，且终端区域与窗口其余部分
      // 使用同一份壁纸透明度（wallpaperOpacity），不再额外叠暗层。
      // 反显（standout，如 bash bracketed paste 的粘贴高亮、vim 可视选择）的
      // 可读性由 DOM 渲染器保证：它对反显默认色用 opaque(background) 作为前景
      // （TerminalView 会在此模式下停用 WebGL 渲染器——WebGL 不做该处理，
      // 透明前景会直接隐形，且其画布只在字符网格范围内绘制，边缘会露出亮带）。
      theme.background = "#00000000"
    } else if (windowOpacity.value < 1 && theme.background) {
      theme.background = hexToRgba(theme.background, windowOpacity.value)
    }
    return theme
  }

  /** 窗口背景壁纸 URL（asset protocol），null = 无壁纸 */
  const wallpaperUrl = ref<string | null>(null)

  /** Web 端壁纸图片 URL：带 token 的后端静态路由（替代 asset protocol） */
  function webWallpaperUrl(): string {
    return `/api/wallpaper/file?token=${encodeURIComponent(getStoredToken())}&t=${Date.now()}`
  }

  async function loadWallpaper() {
    try {
      if (!isTauri) {
        const info = await request<{ path: string | null }>("/api/wallpaper")
        wallpaperUrl.value = info?.path ? webWallpaperUrl() : null
        return
      }
      const { invoke, convertFileSrc } = await import("@tauri-apps/api/core")
      const path = await invoke<string | null>("get_wallpaper")
      wallpaperUrl.value = path ? convertFileSrc(path) : null
    } catch {
      // ignore
    }
  }

  /** 桌面端：设置本地图片路径为壁纸（文件对话框拿路径）；Web 端走 uploadWallpaper */
  async function setWallpaper(path: string) {
    const { invoke, convertFileSrc } = await import("@tauri-apps/api/core")
    const filePath = await invoke<string>("set_wallpaper", { sourcePath: path })
    wallpaperUrl.value = convertFileSrc(filePath)
    // 壁纸路径存后端，其他窗口需重跑 loadWallpaper 才能看到（用户动作唯一入口）
    notifySettingsChanged()
  }

  /** Web 端：multipart 上传图片内容设置壁纸 */
  async function uploadWallpaper(file: File) {
    const form = new FormData()
    form.append("file", file)
    await request<{ path: string }>("/api/wallpaper", {
      method: "POST",
      body: form,
      timeout: 0,
    })
    wallpaperUrl.value = webWallpaperUrl()
    notifySettingsChanged()
  }

  async function clearWallpaper() {
    if (isTauri) {
      const { invoke } = await import("@tauri-apps/api/core")
      await invoke("clear_wallpaper")
    } else {
      await request("/api/wallpaper", { method: "DELETE" })
    }
    wallpaperUrl.value = null
    notifySettingsChanged()
  }

  /**
   * 跨窗口设置重放：重读持久化的窗口外观（透明度/毛玻璃/色罩/壁纸透明度）
   * 并重新应用。仅由其他窗口的设置变更广播触发（utils/settingsSync），
   * 直接给 ref 赋值——不走 set* 动作入口，避免再次广播形成 A→B→A 风暴。
   */
  function reloadWindowAppearance() {
    windowOpacity.value = loadWindowOpacity()
    windowBlur.value = loadWindowBlur()
    windowBlurStyle.value = loadWindowBlurStyle()
    acrylicTint.value = loadAcrylicTint()
    wallpaperOpacity.value = loadWallpaperOpacity()
    document.documentElement.style.setProperty(
      "--ashell-bg-alpha",
      String(windowOpacity.value),
    )
    document.documentElement.style.setProperty(
      "--ashell-wallpaper-opacity",
      String(wallpaperOpacity.value),
    )
    void applyWindowEffect()
    // 壁纸路径存后端：设置窗口 set/clear 后本窗口需重新拉取
    void loadWallpaper()
  }

  return {
    fontSize,
    fontFamily,
    cursorStyle,
    cursorBlink,
    cursorWidth,
    rightClickAction,
    leftClickAction,
    disconnectAction,
    darkTheme,
    lightTheme,
    webglEnabled,
    webLinksEnabled,
    unicode11Enabled,
    searchHotkeyEnabled,
    ligaturesEnabled,
    screenReaderEnabled,
    progressEnabled,
    commandSuggestEnabled,
    lineTimestampEnabled,
    lineTimestampFormat,
    lineTimestampColor,
    scrollback,
    autoReconnect,
    tabShortcutsEnabled,
    windowOpacity,
    setWindowOpacity,
    windowBlur,
    setWindowBlur,
    windowBlurStyle,
    setWindowBlurStyle,
    acrylicTint,
    setAcrylicTint,
    wallpaperOpacity,
    setWallpaperOpacity,
    wallpaperUrl,
    loadWallpaper,
    setWallpaper,
    uploadWallpaper,
    clearWallpaper,
    reloadWindowAppearance,
    systemFonts,
    systemFontsLoading,
    loadSystemFonts,
    resetDefaults,
    resetTerminalTheme,
    resetTerminalThemes,
    applyPresetTheme,
    customThemes,
    addCustomTheme,
    removeCustomTheme,
    exportThemeJson,
    getActiveTerminalTheme,
    setFontSize,
    resetFontSize,
  }
})
