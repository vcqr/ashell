import { computed, onBeforeUnmount, ref } from "vue"
import type { Ref } from "vue"
import type { Terminal } from "@xterm/xterm"
import {
  COMMAND_DICT,
  extractFirstWord,
  getCommandDesc,
  isBuiltinCommand,
  type Locale,
} from "@/data/commandDict"
import { CommandTrie } from "@/data/commandTrie"
import { CommandInputTracker } from "@/utils/commandInputTracker"
import {
  isCommandSafeForHistory,
  sanitizeCommandHistory,
} from "@/utils/commandPrivacy"

const VISIBLE_COUNT = 5
const MAX_HISTORY = 500
const MAX_HISTORY_MATCHES = 3
const STORAGE_KEY = "ashell-command-history"
/** 旧版本黑名单数据（已废弃），加载时一次性清理 */
const LEGACY_BLOCKLIST_KEY = "ashell-command-blocklist"

export interface SuggestItem {
  cmd: string
  desc: string
  source: "history" | "dict" | "learned"
  /** 历史与学习项可单条移除；字典内置项不可 */
  deletable: boolean
}

// ---------------------------------------------------------------------------
// 字典命令名列表（静态）
// ---------------------------------------------------------------------------

const COMMON_COMMANDS = Object.keys(COMMAND_DICT)

// ---------------------------------------------------------------------------
// 模块级共享历史（所有终端 tab 共用同一份）
// ---------------------------------------------------------------------------

let commandHistory: string[] = []
let historySet = new Set<string>()
let loaded = false

function ensureLoaded() {
  if (loaded) return
  loaded = true
  try {
    localStorage.removeItem(LEGACY_BLOCKLIST_KEY)
  } catch {
    // ignore
  }
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (raw) {
      const arr = JSON.parse(raw) as unknown
      if (Array.isArray(arr)) {
        // 加载时清洗旧版本误记的含密命令并立即回写，避免继续留在 localStorage 或随备份导出
        commandHistory = sanitizeCommandHistory(arr)
        historySet = new Set(commandHistory)
        if (
          commandHistory.length !== arr.length ||
          commandHistory.some((c, i) => c !== arr[i])
        ) {
          persistHistoryNow()
        }
        for (const cmd of commandHistory) {
          learnCommand(cmd)
        }
      }
    }
  } catch {
    // ignore
  }
}

let saveTimer: ReturnType<typeof setTimeout> | null = null

function persistHistoryNow() {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(commandHistory))
  } catch {
    // ignore
  }
}

function cancelPendingSave() {
  if (saveTimer !== null) {
    clearTimeout(saveTimer)
    saveTimer = null
  }
}

function scheduleSave() {
  if (saveTimer !== null) return
  saveTimer = setTimeout(() => {
    saveTimer = null
    persistHistoryNow()
  }, 1000)
}

function addToHistory(cmd: string) {
  ensureLoaded()
  if (!isCommandSafeForHistory(cmd)) return
  const trimmed = cmd.trim()
  if (historySet.has(trimmed)) {
    commandHistory = commandHistory.filter((c) => c !== trimmed)
  }
  commandHistory.push(trimmed)
  historySet.add(trimmed)
  if (commandHistory.length > MAX_HISTORY) {
    const removed = commandHistory.shift()
    if (removed !== undefined) {
      historySet.delete(removed)
      pruneLearnedWord(extractFirstWord(removed))
    }
  }
  learnCommand(trimmed)
  scheduleSave()
}

// ---------------------------------------------------------------------------
// 字典树：字典命令（静态）+ 从历史中动态学习的首词，前缀查找 O(m + k)
// ---------------------------------------------------------------------------

const dictTrie = new CommandTrie()
const trieCommands = new Set<string>(COMMON_COMMANDS)

for (const cmd of COMMON_COMMANDS) {
  dictTrie.insert(cmd)
}

/**
 * 从一条完整命令中提取首词（命令名），不在 Trie 中则插入。
 * trieCommands Set 去重，同一首词只 insert 一次。
 * ensureLoaded 时从 localStorage 历史回放重建，无需额外持久化。
 */
function learnCommand(fullCmd: string) {
  const firstWord = extractFirstWord(fullCmd)
  if (!firstWord || trieCommands.has(firstWord)) return
  dictTrie.insert(firstWord)
  trieCommands.add(firstWord)
}

/** 首词不再被任何历史引用且非内置时从 Trie 移除，与历史的 LRU 生命周期保持一致。 */
function pruneLearnedWord(word: string) {
  if (!word || isBuiltinCommand(word) || !trieCommands.has(word)) return
  if (commandHistory.some((c) => extractFirstWord(c) === word)) return
  trieCommands.delete(word)
  dictTrie.delete(word)
}

/** 删除一条历史记录：首词不再被其他历史引用时同步清出 Trie。 */
function removeHistoryItem(cmd: string) {
  ensureLoaded()
  commandHistory = commandHistory.filter((c) => c !== cmd)
  historySet.delete(cmd)
  pruneLearnedWord(extractFirstWord(cmd))
  scheduleSave()
}

/** 删除一个学习到的首词：仅从 Trie 移除；历史保留，再次执行会重新学习。 */
function removeLearnedWord(word: string) {
  dictTrie.delete(word)
  trieCommands.delete(word)
}

/**
 * 清空全部命令历史与学习的首词（设置页"清空命令历史"入口）。
 * Trie 重置为仅内置命令。
 */
export function clearCommandSuggestData() {
  ensureLoaded()
  cancelPendingSave()
  commandHistory = []
  historySet = new Set()
  for (const word of [...trieCommands]) {
    if (!isBuiltinCommand(word)) {
      trieCommands.delete(word)
      dictTrie.delete(word)
    }
  }
  try {
    localStorage.removeItem(STORAGE_KEY)
  } catch {
    // ignore
  }
}

/** 供备份/导出读取当前干净的内存历史（不受 1s 落盘防抖延迟影响，也不含敏感项）。 */
export function getSafeCommandHistory(): string[] {
  ensureLoaded()
  return commandHistory.slice()
}

/** 备份恢复后替换命令历史：统一过滤敏感项、重建学习首词并立即落盘。 */
export function replaceCommandHistory(items: unknown): string[] {
  ensureLoaded()
  cancelPendingSave()
  commandHistory = sanitizeCommandHistory(items)
  historySet = new Set(commandHistory)
  for (const word of [...trieCommands]) {
    if (!isBuiltinCommand(word)) {
      trieCommands.delete(word)
      dictTrie.delete(word)
    }
  }
  for (const cmd of commandHistory) {
    learnCommand(cmd)
  }
  persistHistoryNow()
  return commandHistory.slice()
}

/**
 * 返回最近执行的命令列表（倒序，去重）。
 * 供模板命令"从历史选择"等功能使用。
 */
export function getRecentCommands(limit = 20): string[] {
  ensureLoaded()
  const result: string[] = []
  const seen = new Set<string>()
  for (let i = commandHistory.length - 1; i >= 0 && result.length < limit; i--) {
    const cmd = commandHistory[i]
    if (cmd && !seen.has(cmd)) {
      seen.add(cmd)
      result.push(cmd)
    }
  }
  return result
}

/**
 * 匹配策略：
 * - 历史命令：关键字子串匹配（includes），最近使用优先
 * - 字典命令：前缀匹配（Trie），字符序
 * 合并去重后返回。
 */
function matchCommands(prefix: string, locale: Locale): SuggestItem[] {
  ensureLoaded()
  const lower = prefix.toLowerCase()
  const result: SuggestItem[] = []
  const seen = new Set<string>()
  let historyCount = 0

  // 历史：子串匹配，倒序 = 最近使用优先，上限 MAX_HISTORY_MATCHES 条
  for (let i = commandHistory.length - 1; i >= 0; i--) {
    if (historyCount >= MAX_HISTORY_MATCHES) break
    const cmd = commandHistory[i]
    if (!cmd || seen.has(cmd) || cmd === prefix || !isCommandSafeForHistory(cmd)) continue
    if (cmd.toLowerCase().includes(lower)) {
      result.push({
        cmd,
        desc: getCommandDesc(cmd, locale),
        source: "history",
        deletable: true,
      })
      seen.add(cmd)
      historyCount++
    }
  }

  // 字典 + 学习：前缀匹配（Trie DFS 字符序）
  const dictMatches = dictTrie.search(prefix)
  for (const cmd of dictMatches) {
    if (seen.has(cmd) || cmd === prefix) continue
    const isBuiltin = isBuiltinCommand(cmd)
    result.push({
      cmd,
      desc: getCommandDesc(cmd, locale),
      source: isBuiltin ? "dict" : "learned",
      deletable: !isBuiltin,
    })
    seen.add(cmd)
  }

  return result
}

// 模块随主入口加载时立即清洗一次存量 localStorage（剔除旧版误记的密码/含密命令并回写），
// 不等首次弹出建议或首次打开备份页才清理。
ensureLoaded()

// ---------------------------------------------------------------------------
// 组合式函数
// ---------------------------------------------------------------------------

export function useCommandSuggest(options: {
  getTerm: () => Terminal | null
  containerRef: Ref<HTMLDivElement | null>
  sendData: (data: string) => boolean
  getLocale: () => Locale
  isEnabled: () => boolean
  /** 后端 sudo 密码提示待确认状态（辅助信号；主要防线是提示行识别 + 回显校验） */
  isSudoPromptActive?: () => boolean
}) {
  const { getTerm, containerRef, sendData, getLocale, isEnabled } = options

  const suggestVisible = ref(false)
  const suggestX = ref(0)
  const suggestY = ref(0)
  /** 在 allMatches 中的全局选中下标 */
  const selectedIndex = ref(0)
  /** 可视窗口第一条在 allMatches 中的下标 */
  const scrollOffset = ref(0)
  /** 全部匹配结果（响应式，驱动 visibleItems 重算） */
  const allMatches = ref<SuggestItem[]>([])

  type ActiveBuffer = Terminal["buffer"]["active"]

  /** 合并软换行（isWrapped）行，找到包含 row 的完整逻辑行范围 */
  function logicalBounds(buffer: ActiveBuffer, row: number): { startY: number; endY: number } {
    let startY = row
    let endY = row
    while (startY > 0 && startY > row - 200) {
      const cur = buffer.getLine(startY)
      if (!cur || !cur.isWrapped) break
      startY--
    }
    while (endY < buffer.length - 1 && endY < row + 200) {
      const next = buffer.getLine(endY + 1)
      if (!next || !next.isWrapped) break
      endY++
    }
    return { startY, endY }
  }

  function readLogicalLineAt(row: number): string {
    const t = getTerm()
    if (!t) return ""
    const buffer = t.buffer.active
    const { startY, endY } = logicalBounds(buffer, row)
    let out = ""
    for (let y = startY; y <= endY; y++) {
      const line = buffer.getLine(y)
      if (!line) break
      out += line.translateToString(true)
    }
    return out
  }

  const tracker = new CommandInputTracker({
    env: {
      isAlternateScreen: () => getTerm()?.buffer.active.type === "alternate",
      isSudoPromptActive: () => options.isSudoPromptActive?.() === true,
      getLineBeforeCursor: () => {
        const t = getTerm()
        if (!t) return ""
        const buffer = t.buffer.active
        // cursorY 相对视口，getLine 使用缓冲区绝对行号，须加 baseY
        const cursorRow = buffer.baseY + buffer.cursorY
        const { startY } = logicalBounds(buffer, cursorRow)
        const parts: string[] = []
        for (let y = startY; y <= cursorRow; y++) {
          const line = buffer.getLine(y)
          if (!line) break
          if (y < cursorRow) parts.push(line.translateToString(true))
          else parts.push(line.translateToString(false, 0, buffer.cursorX))
        }
        return parts.join("")
      },
      getLogicalLine: () => {
        const t = getTerm()
        if (!t) return ""
        return readLogicalLineAt(t.buffer.active.baseY + t.buffer.active.cursorY)
      },
      captureLogicalLine: () => {
        const t = getTerm()
        if (!t || t.buffer.active.type !== "normal") return null
        const marker = t.registerMarker(0)
        return {
          read: () => (marker.line >= 0 ? readLogicalLineAt(marker.line) : null),
          dispose: () => marker.dispose(),
        }
      },
    },
    onLearn: addToHistory,
  })

  const visibleItems = computed(() =>
    allMatches.value.slice(scrollOffset.value, scrollOffset.value + VISIBLE_COUNT),
  )
  const totalMatches = computed(() => allMatches.value.length)
  /** 可视窗口内的选中下标（0-based） */
  const visibleSelectedIndex = computed(() => selectedIndex.value - scrollOffset.value)

  // ---- 定位 ----

  function updatePosition() {
    const t = getTerm()
    const container = containerRef.value
    if (!t || !container) return

    const screenEl = container.querySelector(".xterm-screen")
    if (!screenEl) return

    const containerRect = container.getBoundingClientRect()
    const screenRect = screenEl.getBoundingClientRect()

    const core = (t as unknown as {
      _core?: {
        _renderService?: {
          dimensions?: { css?: { cell?: { width: number; height: number } } }
        }
      }
    })._core
    const cell = core?._renderService?.dimensions?.css?.cell
    if (!cell) return

    const offsetX = screenRect.left - containerRect.left
    const offsetY = screenRect.top - containerRect.top
    const cursorX = t.buffer.active.cursorX
    const cursorY = t.buffer.active.cursorY

    let x = offsetX + cursorX * cell.width
    let y = offsetY + (cursorY + 1) * cell.height

    // 实际弹窗高度 = 实际可见项数 × 行高 + footer + 容器 padding
    const visibleCount = Math.min(allMatches.value.length, VISIBLE_COUNT)
    const hasFooter = allMatches.value.length > VISIBLE_COUNT
    const popupH = visibleCount * 28 + (hasFooter ? 20 : 0) + 8

    // 超出底部时翻到光标上方，底边贴齐光标行
    if (y + popupH > containerRect.height) {
      y = offsetY + cursorY * cell.height - popupH
      if (y < 0) y = 4
    }
    // 右侧溢出
    const popupW = 360
    if (x + popupW > containerRect.width) {
      x = containerRect.width - popupW - 8
    }
    if (x < 4) x = 4

    suggestX.value = x
    suggestY.value = y
  }

  // ---- 核心逻辑 ----

  let suggestRaf: number | null = null

  function cancelSuggestRaf() {
    if (suggestRaf !== null) {
      cancelAnimationFrame(suggestRaf)
      suggestRaf = null
    }
  }

  /**
   * rAF 节流的建议刷新入口。快速打字时每帧只做一次 Trie 匹配 + DOM 定位，
   * 避免每次按键都同步执行 matchCommands + getBoundingClientRect 阻塞主线程。
   */
  function updateSuggestions() {
    if (suggestRaf !== null) return
    suggestRaf = requestAnimationFrame(() => {
      suggestRaf = null
      doUpdateSuggestions()
    })
  }

  function doUpdateSuggestions() {
    if (!isEnabled()) {
      dismiss()
      return
    }
    const query = tracker.getSuggestQuery()
    if (query === null) {
      dismiss()
      return
    }

    allMatches.value = matchCommands(query, getLocale())
    if (allMatches.value.length === 0) {
      dismiss()
      return
    }

    selectedIndex.value = 0
    scrollOffset.value = 0
    suggestVisible.value = true
    updatePosition()
  }

  function dismiss() {
    cancelSuggestRaf()
    suggestVisible.value = false
    allMatches.value = []
    selectedIndex.value = 0
    scrollOffset.value = 0
  }

  function moveSelection(delta: number) {
    if (allMatches.value.length === 0) return
    let next = selectedIndex.value + delta
    if (next < 0) next = allMatches.value.length - 1
    if (next >= allMatches.value.length) next = 0
    selectedIndex.value = next

    if (next < scrollOffset.value) {
      scrollOffset.value = next
    } else if (next >= scrollOffset.value + VISIBLE_COUNT) {
      scrollOffset.value = next - VISIBLE_COUNT + 1
    }
  }

  /**
   * 接受当前选中项，把补全内容发送到 shell。
   *
   * - 前缀精确匹配（含大小写）：只补后缀，如 "gi" -> "git" 发送 "t"
   * - 其他情况（子串匹配 / 大小写不同）：发退格删掉已输入内容，再发完整命令
   */
  function acceptSelected(): boolean {
    if (!suggestVisible.value || allMatches.value.length === 0) return false
    const selected = allMatches.value[selectedIndex.value]
    if (selected === undefined) return false

    const input = tracker.getInput()
    if (selected.cmd.startsWith(input)) {
      const suffix = selected.cmd.slice(input.length)
      if (suffix) sendData(suffix)
    } else {
      const backspaces = "\x7f".repeat(input.length)
      sendData(backspaces + selected.cmd)
    }
    tracker.setInput(selected.cmd)
    dismiss()
    return true
  }

  /** 鼠标点击指定可视项 */
  function acceptAt(visibleIdx: number) {
    const globalIdx = scrollOffset.value + visibleIdx
    if (globalIdx >= 0 && globalIdx < allMatches.value.length) {
      selectedIndex.value = globalIdx
      acceptSelected()
      getTerm()?.focus()
    }
  }

  /** 鼠标悬停高亮 */
  function hoverAt(visibleIdx: number) {
    const globalIdx = scrollOffset.value + visibleIdx
    if (globalIdx >= 0 && globalIdx < allMatches.value.length) {
      selectedIndex.value = globalIdx
    }
  }

  /**
   * 移除单条建议：历史项仅删该条记录，学习项仅从 Trie 删该首词。
   * 学习项的首词若因历史清理而离开 Trie，一并从列表移除。
   */
  function removeSuggestion(item: SuggestItem) {
    if (item.source === "history") {
      removeHistoryItem(item.cmd)
    } else if (item.source === "learned") {
      removeLearnedWord(item.cmd)
    } else {
      return
    }
    allMatches.value = allMatches.value.filter(
      (m) => m.cmd !== item.cmd && (m.source !== "learned" || trieCommands.has(m.cmd)),
    )
    if (allMatches.value.length === 0) {
      dismiss()
    } else if (selectedIndex.value >= allMatches.value.length) {
      selectedIndex.value = allMatches.value.length - 1
    }
    getTerm()?.focus()
  }

  // ---- 事件处理 ----

  /** term.onData：只观察输入，是否可学习由提示行与回显校验决定。 */
  function handleOnData(data: string) {
    const signal = tracker.handleInput(data)
    if (signal === "update") updateSuggestions()
    else if (signal === "dismiss") dismiss()
  }

  /** xterm onWriteParsed：密码提示一上屏立即撤掉建议并丢弃候选缓冲。 */
  function handleOutputParsed() {
    if (tracker.handleOutput() === "dismiss") dismiss()
  }

  /**
   * 容器捕获阶段 keydown。弹窗可见时拦截导航 / 接受 / 关闭按键。
   * 返回 true 表示事件已消费（调用方无需再处理）。
   */
  function handleKeydown(e: KeyboardEvent): boolean {
    if (!suggestVisible.value) return false

    switch (e.key) {
      case "ArrowUp":
        e.preventDefault()
        e.stopPropagation()
        moveSelection(-1)
        return true
      case "ArrowDown":
        e.preventDefault()
        e.stopPropagation()
        moveSelection(1)
        return true
      case "Tab":
        e.preventDefault()
        e.stopPropagation()
        acceptSelected()
        return true
      case "Escape":
        e.preventDefault()
        e.stopPropagation()
        dismiss()
        return true
      case "Enter":
        // 回车直接执行用户已输入的内容，同时关闭弹窗
        dismiss()
        return false
      default:
        return false
    }
  }

  /** 鼠标点击终端区域时关闭弹窗 */
  function onMousedown() {
    dismiss()
  }

  onBeforeUnmount(() => {
    cancelSuggestRaf()
    tracker.dispose()
  })

  return {
    suggestVisible,
    suggestX,
    suggestY,
    visibleItems,
    visibleSelectedIndex,
    totalMatches,
    selectedIndex,
    handleOnData,
    handleOutputParsed,
    handleKeydown,
    acceptSelected,
    acceptAt,
    hoverAt,
    removeSuggestion,
    dismissSuggest: dismiss,
    onSuggestMousedown: onMousedown,
  }
}
