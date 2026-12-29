<script setup lang="ts">
import {
  RiAddLine,
  RiArrowLeftRightLine,
  RiArrowUpDownLine,
  RiCloseLine,
  RiDeleteBinLine,
  RiDownloadLine,
  RiEditLine,
  RiExternalLinkLine,
  RiFileCopyLine,
  RiFileCopyLine as DuplicateOutline,
  RiGridLine,
  RiMegaphoneLine,
  RiRefreshLine,
  RiServerLine,
  RiShutDownLine,
  RiTerminalBoxLine,
} from '@remixicon/vue'
import { computed, h, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { saveTextFile } from '@/utils/fileInterop'
import { useI18n } from 'vue-i18n'
import {
  NButton,
  NDropdown,
  NIcon,
  NInput,
  useDialog,
  useMessage,
  useThemeVars,
  type DropdownOption,
} from 'naive-ui'

import { useIconStore } from '@/stores/icons'
import { useBroadcastStore } from '@/stores/broadcast'
import { shellOptionsForPlatform, useStartupStore } from '@/stores/startup'
import { useTerminalProfilesStore } from '@/stores/terminalProfiles'
import { useLocalPtyCapable } from '@/composables/useLocalPtyCapable'
import {
  formatBinding,
  useKeybindingStore,
  type ShortcutActionId,
} from '@/stores/keybindings'
import type { TerminalTab } from '@/types'

const props = defineProps<{
  tabs: TerminalTab[]
  activeKey: string
  /** 当前是否处于分屏视图（右键菜单据此切换分屏项的形态） */
  splitEnabled?: boolean
  /** 当前是否为四分屏（2×2）布局 */
  splitGrid?: boolean
  /**
   * App.vue 注入的"取出指定 tab 的会话快照"回调。
   * tab 的 xterm 实例在 App.vue 持有，TabBar 自己拿不到，因此通过 prop 注入。
   * 返回 SerializeAddon.serialize() 的结果（带 ANSI 颜色），失败/不存在时返回 null。
   */
  getSessionContent?: (key: string) => string | null
}>()

const emit = defineEmits<{
  'update:active-key': [key: string]
  close: [key: string]
  new: [kind: 'host' | 'local' | 'profile', value?: string]
  reorder: [tabs: TerminalTab[]]
  reconnect: [key: string]
  disconnect: [key: string]
  duplicate: [key: string]
  rename: [key: string, title: string]
  'open-in-new-window': [key: string]
  'close-others': [key: string]
  'close-left': [key: string]
  'close-right': [key: string]
  /** 向右 / 向下分屏（dir: h = 左右并排，v = 上下堆叠） */
  split: [key: string, dir: 'h' | 'v']
  /** 四分屏（2×2），携带右键的 tab key 优先放入第二槽位 */
  'split-grid': [key: string]
  'split-close': []
}>()

const vars = useThemeVars()
const message = useMessage()
const dialog = useDialog()

const iconStore = useIconStore()
const broadcastStore = useBroadcastStore()
const startupStore = useStartupStore()
const profilesStore = useTerminalProfilesStore()
const keybindingStore = useKeybindingStore()

function renderMenuIcon(comp: unknown) {
  return () => h(NIcon, null, { default: () => h(comp as never) })
}

/** 菜单文案 + 键位段：动作有绑定时在文案后追加右对齐的键位（⌘W 等，
 * 跟随用户自定义键位与平台差异），无绑定/未传动作返回原文案。
 * 与 TipWithKeys 的 tooltip 键位提示同一设计语言 */
function labelWithKeys(label: string, action?: ShortcutActionId) {
  const keys = action
    ? formatBinding(keybindingStore.getBinding(action)).join("+")
    : ""
  if (!keys) return label
  return () =>
    h("span", { class: "menu-keys-row" }, [
      label,
      h("span", { class: "menu-keys" }, keys),
    ])
}

/** 图标库文件名 → <img>（shell 类型/自定义启动项的菜单图标）；无图标回退默认终端图标 */
function renderLibraryMenuIcon(name?: string | null) {
  const url = name ? iconStore.urlOf(name) : undefined
  if (url) {
    return () =>
      h("img", {
        src: url,
        width: 16,
        height: 16,
        style: { borderRadius: "3px", objectFit: "contain", flexShrink: 0 },
      })
  }
  return renderMenuIcon(RiTerminalBoxLine)
}

onMounted(() => {
  // 菜单里 host/profile 图标依赖图标库 URL 映射
  void iconStore.ensureLoaded()
  // Windows 下自动补充本机 WSL 发行版到 + 菜单
  void startupStore.refreshWslDistros()
})
const { t } = useI18n()

/** 当前生效的广播源全局 key（依赖 props.activeKey 实时计算）。 */
const broadcastSourceKey = computed(() =>
  broadcastStore.effectiveSource(
    props.activeKey ?? null,
    broadcastStore.windowId || null,
  ),
)
/** 某个本地 tab 是否是广播源。 */
function isBroadcastSource(tabKey: string): boolean {
  return broadcastSourceKey.value === broadcastStore.globalKey(tabKey)
}
/** 某个本地 tab 是否是广播目标。 */
function isBroadcastTarget(tabKey: string): boolean {
  return broadcastStore.targetKeys.has(broadcastStore.globalKey(tabKey))
}
onMounted(() => {
  void iconStore.ensureLoaded()
})

const scrollEl = ref<HTMLDivElement | null>(null)

function onWheel(e: WheelEvent) {
  if (!scrollEl.value) return
  if (e.deltaY !== 0 && e.deltaX === 0) {
    scrollEl.value.scrollLeft += e.deltaY
    e.preventDefault()
  }
}

/* ---- pointer-based drag (HTML5 dnd is unreliable in Tauri/wry) ---- */
const DRAG_THRESHOLD = 5
const dragIndex = ref<number | null>(null)
// Insertion slot: a number in [0, tabs.length]; visualised as a vertical bar
// before the tab at this index (or after the last one if === tabs.length).
const insertIndex = ref<number | null>(null)

// Floating preview (a snapshot of the dragged tab that follows the cursor).
const preview = ref<{
  title: string
  active: boolean
  width: number
  height: number
  x: number
  y: number
  offsetX: number
  offsetY: number
  color?: string | null
} | null>(null)

let pendingIdx: number | null = null
let pendingX = 0
let pendingY = 0
let pendingPointerId: number | null = null
let pendingItemRect: DOMRect | null = null
let dragStarted = false
let suppressClick = false

function computeInsertIndex(clientX: number, clientY: number): number | null {
  const strip = scrollEl.value
  if (!strip) return null
  const items = strip.querySelectorAll<HTMLElement>('.tab-item')
  if (items.length === 0) return 0
  const stripRect = strip.getBoundingClientRect()
  // Outside the strip vertically -> no slot.
  if (clientY < stripRect.top - 24 || clientY > stripRect.bottom + 24) {
    return null
  }
  for (let i = 0; i < items.length; i++) {
    const r = items[i]!.getBoundingClientRect()
    const mid = r.left + r.width / 2
    if (clientX < mid) return i
  }
  return items.length
}

function onItemPointerDown(e: PointerEvent, idx: number) {
  if (e.button !== 0) return
  pendingIdx = idx
  pendingX = e.clientX
  pendingY = e.clientY
  pendingPointerId = e.pointerId
  pendingItemRect = (e.currentTarget as HTMLElement).getBoundingClientRect()
  dragStarted = false
  suppressClick = false
  window.addEventListener('pointermove', onWindowPointerMove)
  window.addEventListener('pointerup', onWindowPointerUp)
  window.addEventListener('pointercancel', onWindowPointerUp)
}

function onWindowPointerMove(e: PointerEvent) {
  if (pendingIdx === null) return
  if (pendingPointerId !== null && e.pointerId !== pendingPointerId) return
  if (!dragStarted) {
    const dx = e.clientX - pendingX
    const dy = e.clientY - pendingY
    if (dx * dx + dy * dy < DRAG_THRESHOLD * DRAG_THRESHOLD) return
    dragStarted = true
    suppressClick = true
    dragIndex.value = pendingIdx
    document.body.classList.add('ashell-tab-dragging')
    if (pendingItemRect) {
      const tab = props.tabs[pendingIdx]
      preview.value = {
        title: tab?.title ?? '',
        active: tab ? tab.key === props.activeKey : false,
        width: pendingItemRect.width,
        height: pendingItemRect.height,
        x: e.clientX,
        y: e.clientY,
        offsetX: pendingX - pendingItemRect.left,
        offsetY: pendingY - pendingItemRect.top,
        color: tab?.color ?? null,
      }
    }
  }
  if (preview.value) {
    preview.value.x = e.clientX
    preview.value.y = e.clientY
  }
  insertIndex.value = computeInsertIndex(e.clientX, e.clientY)
}

function onWindowPointerUp(e: PointerEvent) {
  window.removeEventListener('pointermove', onWindowPointerMove)
  window.removeEventListener('pointerup', onWindowPointerUp)
  window.removeEventListener('pointercancel', onWindowPointerUp)
  document.body.classList.remove('ashell-tab-dragging')
  if (dragStarted && dragIndex.value !== null) {
    const slot = computeInsertIndex(e.clientX, e.clientY)
    const from = dragIndex.value
    if (slot !== null) {
      // Slot N means "insert before tab N"; if from < slot we drop one because removing
      // the source first shifts indices left.
      let to = slot
      if (from < slot) to -= 1
      if (to !== from && to >= 0 && to < props.tabs.length) {
        const copy = [...props.tabs]
        const [moved] = copy.splice(from, 1)
        copy.splice(to, 0, moved!)
        emit('reorder', copy)
      }
    }
  }
  pendingIdx = null
  pendingPointerId = null
  pendingItemRect = null
  dragStarted = false
  dragIndex.value = null
  insertIndex.value = null
  preview.value = null
}

function onItemClick(e: MouseEvent, key: string) {
  if (suppressClick) {
    suppressClick = false
    e.preventDefault()
    e.stopPropagation()
    return
  }
  if (key !== props.activeKey) pointerActivated.value = true
  emit('update:active-key', key)
}

/* 激活态形变动画（胶囊 → 连通面板）只跟随指针点击：键盘快捷键、恢复会话等
   程序化切换跳过过渡，避免快速循环切标签时面板反复伸缩。 */
const pointerActivated = ref(false)
watch(
  () => props.activeKey,
  () => {
    if (pointerActivated.value) {
      pointerActivated.value = false
      return
    }
    const strip = scrollEl.value
    if (!strip) return
    strip.classList.add('anim-off')
    requestAnimationFrame(() => {
      requestAnimationFrame(() => strip.classList.remove('anim-off'))
    })
  },
)

/* ---- Right-click context menu ---- */
const ctxMenuShow = ref(false)
const ctxMenuX = ref(0)
const ctxMenuY = ref(0)
const ctxMenuKey = ref<string | null>(null)

function onItemContextMenu(e: MouseEvent, key: string) {
  e.preventDefault()
  e.stopPropagation()
  ctxMenuKey.value = key
  ctxMenuX.value = e.clientX
  ctxMenuY.value = e.clientY
  ctxMenuShow.value = false
  requestAnimationFrame(() => {
    ctxMenuShow.value = true
  })
}

// 无 ConPTY 的系统（Win10 1809 前 / Server 2016 / Wine）：所有走本地 PTY 的
// 菜单项（local / shell:* / profile:*）置灰，后端连接侧另有 fatal 兜底
const localPtyCapable = useLocalPtyCapable()

const newTabOptions = computed<DropdownOption[]>(() => [
  {
    label: t('terminal.tabBar.openHost'),
    key: 'host',
    icon: renderMenuIcon(RiServerLine),
  },
  {
    label: labelWithKeys(t('terminal.tabBar.newLocal'), 'tab.new'),
    key: 'local',
    icon: renderMenuIcon(RiTerminalBoxLine),
    disabled: !localPtyCapable.value,
  },
  // 平台可用的 shell 类型直开项（Windows Terminal 风格）：
  // 按类型新开 tab，用平台默认参数，不套用设置的「启动命令」覆盖；
  // 图标来自图标库（ShellOption.icon），缺省回退终端图标
  { type: 'divider', key: 'new-tab-divider' },
  ...shellOptionsForPlatform(startupStore.wslDistros).map(
    (o): DropdownOption => ({
      label: o.label,
      key: `shell:${o.value}`,
      icon: renderLibraryMenuIcon(o.icon),
      disabled: !localPtyCapable.value,
    }),
  ),
  // 用户自定义启动项（设置→启动 维护；name/command 缺一的不展示）
  { type: 'divider', key: 'new-tab-profiles-divider' },
  ...profilesStore.list
    .filter((p) => p.name.trim() && p.command.trim())
    .map(
      (p): DropdownOption => ({
        label: p.name.trim(),
        key: `profile:${p.id}`,
        icon: renderLibraryMenuIcon(p.icon),
        disabled: !localPtyCapable.value,
      }),
    ),
])

function onNewSelect(action: string) {
  if (action === 'host' || action === 'local') {
    emit('new', action)
  } else if (action.startsWith('shell:')) {
    emit('new', 'local', action.slice('shell:'.length))
  } else if (action.startsWith('profile:')) {
    emit('new', 'profile', action.slice('profile:'.length))
  }
}

function statusText(status?: string): string {
  switch (status) {
    case 'connecting': return t('terminal.tabBar.statusConnecting')
    case 'error': return t('terminal.tabBar.statusError')
    case 'closed': return t('terminal.tabBar.statusClosed')
    default: return t('terminal.tabBar.statusConnected')
  }
}

const ctxMenuOptions = computed<DropdownOption[]>(() => {
  const key = ctxMenuKey.value
  if (!key) return []
  const idx = props.tabs.findIndex((t) => t.key === key)
  if (idx < 0) return []
  const tab = props.tabs[idx]!
  const isConnected = tab.status === 'connected' || tab.status === 'connecting'
  const total = props.tabs.length
  const hasLeft = idx > 0
  const hasRight = idx < total - 1
  const hasOthers = total > 1
  const canCopyAddr = !!tab.hostInfo?.addr

  return [
    {
      label: t('terminal.tabBar.reconnect'),
      key: 'reconnect',
      icon: renderMenuIcon(RiRefreshLine),
    },
    {
      label: t('terminal.tabBar.disconnect'),
      key: 'disconnect',
      icon: renderMenuIcon(RiShutDownLine),
      disabled: !isConnected,
    },
    { type: 'divider', key: 'd1' },
    {
      label: t('terminal.tabBar.duplicate'),
      key: 'duplicate',
      icon: renderMenuIcon(DuplicateOutline),
      disabled: tab.hostId === undefined || tab.hostId === null,
    },
    {
      label: t('terminal.tabBar.openInNewWindow'),
      key: 'open-in-new-window',
      icon: renderMenuIcon(RiExternalLinkLine),
    },
    // 分屏：未分屏时是"把该 tab 放到旁边格"，已分屏时变成切换布局 / 取消分屏
    {
      label: labelWithKeys(
        props.splitEnabled
          ? t('terminal.tabBar.switchSideBySide')
          : t('terminal.tabBar.splitRight'),
        'view.splitRight',
      ),
      key: 'split-h',
      icon: renderMenuIcon(RiArrowLeftRightLine),
    },
    {
      label: labelWithKeys(
        props.splitEnabled
          ? t('terminal.tabBar.switchTopBottom')
          : t('terminal.tabBar.splitDown'),
        'view.splitDown',
      ),
      key: 'split-v',
      icon: renderMenuIcon(RiArrowUpDownLine),
    },
    ...(props.splitEnabled && props.splitGrid
      ? []
      : [
          {
            label: labelWithKeys(
              props.splitEnabled
                ? t('terminal.tabBar.switchGrid')
                : t('terminal.tabBar.splitGrid'),
              'view.splitGrid',
            ),
            key: 'split-grid',
            icon: renderMenuIcon(RiGridLine),
          },
        ]),
    ...(props.splitEnabled
      ? [
          {
            label: labelWithKeys(t('terminal.tabBar.splitClose'), 'view.splitClose'),
            key: 'split-close',
            icon: renderMenuIcon(RiCloseLine),
          },
        ]
      : []),
    {
      label: t('terminal.tabBar.copySshAddr'),
      key: 'copy-addr',
      icon: renderMenuIcon(RiFileCopyLine),
      disabled: !canCopyAddr,
    },
    {
      label: t('terminal.tabBar.rename'),
      key: 'rename',
      icon: renderMenuIcon(RiEditLine),
    },
    {
      label: t('terminal.tabBar.exportSession'),
      key: 'export-session',
      icon: renderMenuIcon(RiDownloadLine),
    },
    { type: 'divider', key: 'd2' },
    {
      label: labelWithKeys(t('terminal.tabBar.closeCurrent'), 'tab.close'),
      key: 'close',
      icon: renderMenuIcon(RiCloseLine),
    },
    {
      label: t('terminal.tabBar.closeRight'),
      key: 'close-right',
      icon: renderMenuIcon(RiDeleteBinLine),
      disabled: !hasRight,
    },
    {
      label: t('terminal.tabBar.closeLeft'),
      key: 'close-left',
      icon: renderMenuIcon(RiDeleteBinLine),
      disabled: !hasLeft,
    },
    {
      label: t('terminal.tabBar.closeOthers'),
      key: 'close-others',
      icon: renderMenuIcon(RiDeleteBinLine),
      disabled: !hasOthers,
    },
  ]
})

async function copyToClipboard(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text)
      return true
    }
  } catch {
    // fallback
  }
  try {
    const ta = document.createElement('textarea')
    ta.value = text
    ta.style.position = 'fixed'
    ta.style.left = '-9999px'
    document.body.appendChild(ta)
    ta.select()
    const ok = document.execCommand('copy')
    document.body.removeChild(ta)
    return ok
  } catch {
    return false
  }
}

function onCtxSelect(action: string) {
  ctxMenuShow.value = false
  const key = ctxMenuKey.value
  if (!key) return
  const tab = props.tabs.find((t) => t.key === key)
  if (!tab) return
  switch (action) {
    case 'reconnect':
      emit('reconnect', key)
      break
    case 'disconnect':
      emit('disconnect', key)
      break
    case 'duplicate':
      emit('duplicate', key)
      break
    case 'open-in-new-window':
      emit('open-in-new-window', key)
      break
    case 'split-h':
      emit('split', key, 'h')
      break
    case 'split-v':
      emit('split', key, 'v')
      break
    case 'split-grid':
      emit('split-grid', key)
      break
    case 'split-close':
      emit('split-close')
      break
    case 'copy-addr': {
      const info = tab.hostInfo
      if (!info?.addr) return
      const user = info.username ? `${info.username}@` : ''
      const port = info.port && info.port !== '22' ? ` -p ${info.port}` : ''
      const text = `ssh ${user}${info.addr}${port}`.trim()
      void copyToClipboard(text).then((ok) => {
        if (ok) message.success(t('terminal.tabBar.copiedToClipboard'))
        else message.error(t('terminal.tabBar.copyFailed'))
      })
      break
    }
    case 'rename':
      startRename(key, tab.title)
      break
    case 'export-session':
      void exportSession(key, tab.title)
      break
    case 'close':
      confirmCloseSingle(key)
      break
    case 'close-others':
      confirmCloseBulk('close-others', key)
      break
    case 'close-left':
      confirmCloseBulk('close-left', key)
      break
    case 'close-right':
      confirmCloseBulk('close-right', key)
      break
  }
}

/* ---- Close confirmation ---- */
function confirmCloseSingle(key: string) {
  const tab = props.tabs.find((t) => t.key === key)
  // 仅在会话进行中（已连接或正在握手）时弹确认；closed/error 直接关。
  // 是否激活不影响判断——后台 tab 同样可能在跑长任务。
  const live = tab?.status === 'connected' || tab?.status === 'connecting'
  if (!live) {
    emit('close', key)
    return
  }
  const name = tab?.title ?? ''
  dialog.warning({
    title: t('terminal.tabBar.closeConfirmTitle'),
    content: t('terminal.tabBar.closeCurrentConfirm', { name }),
    positiveText: t('common.close'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => emit('close', key),
  })
}

function confirmCloseBulk(
  action: 'close-others' | 'close-left' | 'close-right',
  key: string,
) {
  const idx = props.tabs.findIndex((t) => t.key === key)
  if (idx < 0) return
  let count: number
  let content: string
  if (action === 'close-others') {
    count = props.tabs.length - 1
    content = t('terminal.tabBar.closeOthersConfirm', { count })
  } else if (action === 'close-left') {
    count = idx
    content = t('terminal.tabBar.closeLeftConfirm', { count })
  } else {
    count = props.tabs.length - idx - 1
    content = t('terminal.tabBar.closeRightConfirm', { count })
  }
  if (count <= 0) return
  const onPositive = () => {
    if (action === 'close-others') emit('close-others', key)
    else if (action === 'close-left') emit('close-left', key)
    else emit('close-right', key)
  }
  dialog.warning({
    title: t('terminal.tabBar.closeConfirmTitle'),
    content,
    positiveText: t('common.close'),
    negativeText: t('common.cancel'),
    onPositiveClick: onPositive,
  })
}

/* ---- Inline rename ---- */
const renamingKey = ref<string | null>(null)
const renameDraft = ref('')

async function exportSession(key: string, title: string) {
  if (!props.getSessionContent) {
    message.error(t('terminal.tabBar.cannotGetSession'))
    return
  }
  const content = props.getSessionContent(key)
  if (!content) {
    message.warning(t('terminal.tabBar.sessionEmpty'))
    return
  }
  // 默认文件名：tab 标题 + 时间戳。文件系统不安全字符替换为 _。
  const safeTitle = (title || 'session').replace(/[\\/:*?"<>|]/g, '_').slice(0, 80)
  const ts = new Date().toISOString().replace(/[-:T]/g, '').replace(/\..+$/, '')
  const defaultFilename = `${safeTitle}-${ts}.txt`
  try {
    const saved = await saveTextFile(defaultFilename, content)
    if (saved) {
      message.success(t('terminal.tabBar.savedTo', { path: saved }))
    }
    // saved === null 表示用户取消，不提示
  } catch (e) {
    message.error(t('terminal.tabBar.exportFailed', { error: String(e) }))
  }
}

function startRename(key: string, current: string) {
  renamingKey.value = key
  renameDraft.value = current
  void nextTick(() => {
    const el = document.querySelector<HTMLInputElement>(
      '.tab-item.is-renaming input',
    )
    el?.focus()
    el?.select()
  })
}

function commitRename() {
  const key = renamingKey.value
  if (!key) return
  const next = renameDraft.value.trim()
  if (next) {
    const tab = props.tabs.find((t) => t.key === key)
    if (tab && tab.title !== next) {
      emit('rename', key, next)
    }
  }
  renamingKey.value = null
}

function cancelRename() {
  renamingKey.value = null
}

function onRenameKeydown(e: KeyboardEvent) {
  if (e.key === 'Enter') {
    e.preventDefault()
    commitRename()
  } else if (e.key === 'Escape') {
    e.preventDefault()
    cancelRename()
  }
}

onBeforeUnmount(() => {
  window.removeEventListener('pointermove', onWindowPointerMove)
  window.removeEventListener('pointerup', onWindowPointerUp)
  window.removeEventListener('pointercancel', onWindowPointerUp)
  document.body.classList.remove('ashell-tab-dragging')
})
</script>

<template>
  <div
    class="tab-bar"
    data-tauri-drag-region="false"
    :style="{ '--hover-bg': vars?.hoverColor ?? 'var(--ashell-hover)' }"
  >
    <div ref="scrollEl" class="tab-strip" @wheel="onWheel">
      <template v-for="(tab, idx) in tabs" :key="tab.key">
        <div
          class="insert-marker"
          :class="{ visible: dragIndex !== null && insertIndex === idx }"
          aria-hidden="true"
        />
        <div
          class="tab-item"
          :class="{
            active: tab.key === activeKey,
            'is-dragging': dragIndex === idx,
            'is-renaming': renamingKey === tab.key,
            'bc-source':
              broadcastStore.enabled &&
              broadcastStore.targetKeys.size > 0 &&
              isBroadcastSource(tab.key),
            'bc-target':
              broadcastStore.enabled && isBroadcastTarget(tab.key),
          }"
          :style="
            tab.color
              ? ({
                  '--tab-color': tab.color,
                  '--tab-color-bg': `color-mix(in srgb, ${tab.color} 12%, transparent)`,
                } as Record<string, string>)
              : undefined
          "
          @pointerdown="onItemPointerDown($event, idx)"
          @click="onItemClick($event, tab.key)"
          @contextmenu="onItemContextMenu($event, tab.key)"
          @dblclick.stop="startRename(tab.key, tab.title)"
        >
          <div class="tab-icon-wrap">
            <img
              v-if="tab.icon && iconStore.urlOf(tab.icon)"
              :src="iconStore.urlOf(tab.icon) ?? ''"
              class="tab-icon"
              alt=""
            />
            <NIcon
              v-else
              :size="16"
              :color="tab.color ?? 'var(--ashell-primary, #6d5ae8)'"
              class="tab-icon-default"
            >
              <RiTerminalBoxLine />
            </NIcon>
            <span
              class="tab-status-dot"
              :class="`status-${tab.status ?? 'connected'}`"
              :title="statusText(tab.status)"
            />
          </div>
          <NInput
            v-if="renamingKey === tab.key"
            v-model:value="renameDraft"
            size="tiny"
            class="tab-rename-input"
            @pointerdown.stop
            @click.stop
            @blur="commitRename"
            @keydown="onRenameKeydown"
          />
          <span v-else class="tab-label">{{ tab.title }}</span>
          <NIcon
            v-if="
              broadcastStore.enabled &&
              broadcastStore.targetKeys.size > 0 &&
              (isBroadcastSource(tab.key) || isBroadcastTarget(tab.key))
            "
            :size="12"
            class="tab-broadcast-icon"
            :class="{ source: isBroadcastSource(tab.key) }"
          >
            <RiMegaphoneLine />
          </NIcon>
          <NButton
            text
            size="tiny"
            class="tab-close"
            :aria-label="t('terminal.tabBar.closeTab')"
            @pointerdown.stop
            @click.stop="confirmCloseSingle(tab.key)"
          >
            <template #icon>
              <NIcon :size="14"><RiCloseLine /></NIcon>
            </template>
          </NButton>
        </div>
      </template>
      <div
        class="insert-marker"
        :class="{
          visible: dragIndex !== null && insertIndex === tabs.length,
        }"
        aria-hidden="true"
      />
    </div>

    <NDropdown
      placement="bottom-end"
      trigger="click"
      :options="newTabOptions"
      @select="onNewSelect"
    >
      <NButton text size="small" class="add-tab-btn" :aria-label="t('terminal.tabBar.newTab')">
        <template #icon>
          <NIcon :size="16"><RiAddLine /></NIcon>
        </template>
      </NButton>
    </NDropdown>

    <NDropdown
      placement="bottom-start"
      trigger="manual"
      :x="ctxMenuX"
      :y="ctxMenuY"
      :options="ctxMenuOptions"
      :show="ctxMenuShow"
      @select="onCtxSelect"
      @clickoutside="ctxMenuShow = false"
    />

    <Teleport to="body">
      <div
        v-if="preview"
        class="drag-preview"
        :class="{ active: preview.active }"
        :style="{
          width: preview.width + 'px',
          height: preview.height + 'px',
          transform: `translate(${preview.x - preview.offsetX}px, ${preview.y - preview.offsetY}px)`,
          ...(preview.color
            ? {
                '--tab-color': preview.color,
                '--tab-color-bg': `color-mix(in srgb, ${preview.color} 12%, transparent)`,
              }
            : {}),
        }"
      >
        <span class="tab-label">{{ preview.title }}</span>
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
/* 标签条：无内边距、拉伸铺满头部内容区；+1px 让激活标签的连通面板
   盖过头部下边框，与终端区无缝衔接（滚动容器不裁这 1px） */
.tab-bar {
  display: flex;
  align-items: stretch;
  gap: 2px;
  width: 100%;
  min-width: 0;
}

.tab-strip {
  flex: 1;
  min-width: 0;
  height: calc(100% + 1px);
  display: flex;
  align-items: stretch;
  gap: 2px;
  overflow-x: auto;
  overflow-y: hidden;
  flex-wrap: nowrap;
  scrollbar-width: none;
}

.tab-strip::-webkit-scrollbar {
  display: none;
}

.tab-item {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 0 12px;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-weight: 500;
  color: var(--ashell-text-muted);
  cursor: pointer;
  user-select: none;
  transition: color 0.15s ease, opacity 0.15s ease, transform 0.15s ease;
  position: relative;
  z-index: 0;
  flex: 0 1 auto;
  max-width: 190px;
  min-width: 0;
  white-space: nowrap;
  touch-action: none;
  --tab-bg: transparent;
}

/* 两态形变的统一视觉层：悬停 = 胶囊浮起，激活 = 顶部圆角、上缘留隙的连通面板
   （中性微亮底，标签色只出现在底部彩条——低透明度的彩色大面积铺底会发闷；
   彩条贴底也避免最大化时贴屏幕顶边的突兀感，同 VSCode 的底部指示条）；
   ::before 是激活标签底部通宽彩条。::after 的 z-index: -1 依赖 .tab-item 的
   z-index: 0 建立层叠上下文，否则会沉到头部背景之后 */
.tab-item::after {
  content: '';
  position: absolute;
  inset: 6px 0;
  border-radius: 10px;
  background: transparent;
  z-index: -1;
  /* 两态间只有 bottom 变化（6px → 0，上缘同为 6px 不动），显式长手属性保证
     WKWebView 稳定过渡 */
  transition: top 0.16s ease, bottom 0.16s ease, border-radius 0.16s ease,
    background-color 0.16s ease;
}

.tab-item::before {
  content: '';
  position: absolute;
  bottom: 0;
  left: 0;
  right: 0;
  height: 2px;
  background: transparent;
  transition: background-color 0.16s ease;
}

.tab-item:hover {
  color: var(--ashell-text);
  --tab-bg: var(--hover-bg, var(--ashell-hover));
}

.tab-item:hover::after {
  background: var(--hover-bg, var(--ashell-hover));
}

.tab-item.active {
  color: var(--ashell-text-strong);
  /* 连通面板 = 标签色向白混成粉彩后，纵向渐变铺底（底部浓、向上渐隐）：
     与底部彩条同向渐强，消除彩条与面板之间的明度断层。悬停胶囊保持中性 */
  --panel-tint: color-mix(
    in srgb,
    color-mix(in srgb, var(--tab-color, var(--ashell-primary)) 55%, white) 26%,
    transparent
  );
  --panel-bg: linear-gradient(
    180deg,
    color-mix(in srgb, var(--panel-tint) 45%, transparent) 0%,
    var(--panel-tint) 100%
  );
  --tab-bg: var(--panel-tint);
}

.tab-item.active::after {
  inset: 6px 0 0;
  border-radius: 10px 10px 0 0;
  background: var(--panel-bg);
}

.tab-item.active::before {
  background: var(--tab-color, var(--ashell-primary));
}

.tab-item.is-dragging {
  opacity: 0.35;
  filter: grayscale(0.4);
  transform: scale(0.97);
}

.tab-item.is-dragging::after {
  background: var(--ashell-hover);
}

.tab-item.is-dragging .tab-close {
  opacity: 0;
}

/* 键盘/程序化切换激活标签时禁用形变（见 script 中 anim-off 的挂载逻辑） */
.tab-strip.anim-off .tab-item::after,
.tab-strip.anim-off .tab-item::before {
  transition: none;
}

@media (prefers-reduced-motion: reduce) {
  .tab-item::after,
  .tab-item::before {
    transition: none;
  }
}

/* 拖拽插入位指示条：平时不可见、宽度为 0 不占布局，
 * 仅在拖拽排序时出现在目标插入位（::after 悬浮绘制，不受宽度限制） */
.insert-marker {
  flex: 0 0 auto;
  width: 0;
  height: 26px;
  align-self: center;
  position: relative;
  pointer-events: none;
}

.insert-marker::after {
  content: '';
  position: absolute;
  left: 50%;
  top: 50%;
  transform: translate(-50%, -50%) scaleY(0.62);
  width: 3px;
  height: 26px;
  border-radius: 2px;
  background: var(--ashell-primary);
  box-shadow: 0 0 8px var(--ashell-primary);
  opacity: 0;
  transition: opacity 0.12s ease, transform 0.12s ease;
}

/* Active insertion bar during drag. */
.insert-marker.visible::after {
  opacity: 1;
  transform: translate(-50%, -50%) scaleY(1);
}

.tab-label {
  overflow: hidden;
  text-overflow: ellipsis;
  flex-shrink: 1;
  min-width: 0;
}

.tab-rename-input {
  flex: 1;
  min-width: 60px;
}

.tab-rename-input :deep(.n-input__input-el) {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  height: 22px;
}

/* ===== 图标容器 + 状态指示灯 badge ===== */
.tab-icon-wrap {
  position: relative;
  flex-shrink: 0;
  width: 16px;
  height: 16px;
  display: flex;
  align-items: center;
  justify-content: center;
}

.tab-icon,
.tab-icon-default {
  width: 16px;
  height: 16px;
  border-radius: 3px;
  object-fit: contain;
}

.tab-status-dot {
  position: absolute;
  bottom: -1px;
  right: -1px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  pointer-events: none;
  box-shadow: 0 0 0 1.5px var(--tab-bg, transparent);
  transition: background-color 0.2s ease, opacity 0.2s ease,
    box-shadow 0.2s ease;
}

/* 状态灯三色走语义色 token：亮色主题下自动切深档，不再套用暗色值 */
.tab-status-dot.status-connected {
  background: var(--ashell-success);
  opacity: 0.55;
}

.tab-status-dot.status-connecting {
  background: var(--ashell-warning);
  opacity: 1;
  animation: tab-status-pulse 1.4s ease-in-out infinite;
}

.tab-status-dot.status-error {
  background: var(--ashell-danger);
  opacity: 1;
  box-shadow: 0 0 0 1.5px var(--tab-bg, transparent),
    0 0 5px color-mix(in srgb, var(--ashell-danger) 45%, transparent);
}

.tab-status-dot.status-closed {
  background: var(--ashell-text-subtle, rgba(255, 255, 255, 0.3));
  opacity: 0.4;
}

@keyframes tab-status-pulse {
  0%, 100% {
    opacity: 0.4;
    transform: scale(0.85);
  }
  50% {
    opacity: 1;
    transform: scale(1.15);
  }
}

.tab-close {
  opacity: 0;
  transition: opacity 0.15s;
  flex-shrink: 0;
  color: var(--ashell-text-subtle);
}

.tab-item:hover .tab-close,
.tab-item.active .tab-close {
  opacity: 1;
}

.tab-close:hover {
  color: var(--ashell-text-strong) !important;
}

.add-tab-btn {
  color: var(--ashell-text-subtle);
  margin-left: 2px;
  flex-shrink: 0;
  align-self: center;
}

.add-tab-btn:hover {
  color: var(--ashell-text-strong);
}

/* ===== 广播状态指示 ===== */
.tab-item.bc-target {
  /* 目标 tab：橙色虚线轮廓提示"正在接收外部输入" */
  outline: 1px dashed var(--ashell-warning);
  outline-offset: -2px;
}
.tab-item.bc-source {
  /* 源 tab：橙色实线，更明显，提醒用户当前键盘输入会被复制出去 */
  outline: 1px solid var(--ashell-warning);
  outline-offset: -2px;
}
.tab-broadcast-icon {
  margin-left: 4px;
  color: var(--ashell-warning);
  flex-shrink: 0;
  opacity: 0.85;
}
.tab-broadcast-icon.source {
  /* 源用稍亮的描边色，并加微弱呼吸感 */
  opacity: 1;
  animation: tab-bc-pulse 1.6s ease-in-out infinite;
}
@keyframes tab-bc-pulse {
  0%, 100% { opacity: 0.6; }
  50% { opacity: 1; }
}
</style>

<style>
/* Global: floating drag preview lives on <body> via Teleport. */
.drag-preview {
  position: fixed;
  top: 0;
  left: 0;
  display: flex;
  align-items: center;
  padding: 0 12px;
  border-radius: 8px;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-weight: 500;
  font-family: 'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto,
    sans-serif;
  background: var(--tab-color-bg, var(--ashell-active, color-mix(in srgb, var(--ashell-primary) 18%, transparent)));
  color: var(--ashell-text-strong, #fff);
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.32),
    0 0 0 1px var(--tab-color, var(--ashell-primary, #6d5ae8));
  pointer-events: none;
  z-index: 9999;
  opacity: 0.95;
  transform-origin: top left;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  will-change: transform;
}

.drag-preview.active {
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.4),
    0 0 0 2px var(--tab-color, var(--ashell-primary, #6d5ae8));
}

.drag-preview .tab-label {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

body.ashell-tab-dragging,
body.ashell-tab-dragging * {
  cursor: grabbing !important;
}
</style>
