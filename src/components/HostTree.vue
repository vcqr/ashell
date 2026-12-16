<script setup lang="ts">
import {
  RiAddCircleLine,
  RiAddLine,
  RiArrowUpDownLine,
  RiCheckboxLine,
  RiCheckLine,
  RiCloseLine,
  RiCollapseDiagonalLine,
  RiDeleteBinLine,
  RiDownloadLine,
  RiEditLine,
  RiExpandDiagonalLine,
  RiFileCopyLine,
  RiFolderAddLine,
  RiFolderFill,
  RiFolderOpenFill,
  RiGridLine,
  RiLink,
  RiListUnordered,
  RiNodeTree,
  RiPushpinFill,
  RiPushpinLine,
  RiRefreshLine,
  RiSearchLine,
  RiServerLine,
  RiTerminalBoxLine,
} from "@remixicon/vue"
import { computed, h, inject, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue"
import {
  NTree,
  NIcon,
  NButton,
  NInput,
  NDropdown,
  NModal,
  NCard,
  NSpace,
  NEmpty,
  NTooltip,
  NTreeSelect,
  NForm,
  NFormItem,
  useMessage,
  useDialog,
  type TreeOption,
  type TreeSelectOption,
  type DropdownOption,
} from "naive-ui"



import { useI18n } from "vue-i18n"
import { useHostStore } from "@/stores/hosts"
import { useIconStore } from "@/stores/icons"
import { useHostsPin } from "@/composables/useHostsPin"
import { useHostDeleteUndo } from "@/composables/useHostDeleteUndo"
import { HOST_SESSION_STATUS_KEY, type HostSessionStatus } from "@/composables/useTabs"
import { copyText } from "@/utils/clipboard"
import { compareAddr } from "@/stores/hosts"
import { hostAddrTextOfNode, splitHighlightSegments } from "@/utils/hosts-view"
import HostCardGrid from "@/components/host/HostCardGrid.vue"
import SshConfigImportModal from "@/components/SshConfigImportModal.vue"
import type { HostNode, Host } from "@/types"

const emit = defineEmits<{
  close: []
  "open-host": [node: HostNode, forceNew?: boolean]
  "create-host": [parentGid: number]
  "edit-host": [host: Host]
}>()

const { t } = useI18n()
const store = useHostStore()
const iconStore = useIconStore()
const message = useMessage()
const dialog = useDialog()
// 删除撤销窗口：单删/批删后 6 秒内可一键恢复（软删，凭证保留）
const { notifyDeleted } = useHostDeleteUndo()

/** 主机会话状态(App 层 provide):树形图标与卡片状态点共用 */
const hostSessionStatus = inject(HOST_SESSION_STATUS_KEY, null)

/** 状态点 tooltip 文案(复用终端 tab 状态栏的 i18n 键) */
function sessionStatusTitle(s: HostSessionStatus): string {
  const keys = {
    connected: "terminal.tabBar.statusConnected",
    connecting: "terminal.tabBar.statusConnecting",
    error: "terminal.tabBar.statusError",
    closed: "terminal.tabBar.statusClosed",
  } as const
  return t(keys[s])
}

const filter = ref("")
const selectedKeys = ref<string[]>([])
const expandedKeys = ref<string[]>([])
const importModalShow = ref(false)
const hostsPinned = useHostsPin()
const searchInputRef = ref<InstanceType<typeof NInput> | null>(null)

onMounted(() => {
  void iconStore.ensureLoaded()
})

const treeData = computed<TreeOption[]>(
  () => store.tree as unknown as TreeOption[],
)

/* ---------- 视图模式：树形 / 平铺 / 卡片 ---------- */
const VIEW_MODE_KEY = "ashell:hosts-view-mode"
// 旧两态开关的兼容读取：升级后首选项落在扁平视图的老用户不丢视图
const LEGACY_FLAT_KEY = "ashell:hosts-flat"

type HostViewMode = "tree" | "flat" | "card"

function readViewMode(): HostViewMode {
  try {
    if (typeof localStorage !== "undefined") {
      const v = localStorage.getItem(VIEW_MODE_KEY)
      if (v === "tree" || v === "flat" || v === "card") return v
      if (localStorage.getItem(LEGACY_FLAT_KEY) === "true") return "flat"
    }
  } catch {
    // ignore
  }
  return "tree"
}

const viewMode = ref<HostViewMode>(readViewMode())

watch(viewMode, (v) => {
  try {
    localStorage.setItem(VIEW_MODE_KEY, v)
  } catch {
    // ignore
  }
})

/** 非树形视图（平铺/卡片）：忽略目录层级，共用禁拖拽、禁展开全部等语义 */
const flatMode = computed(() => viewMode.value !== "tree")

function collectHosts(list: HostNode[], out: HostNode[] = []): HostNode[] {
  for (const n of list) {
    if (n.type === "host") out.push(n)
    if (n.children) collectHosts(n.children, out)
  }
  return out
}

const flatTreeData = computed<TreeOption[]>(() => {
  const hosts = collectHosts(store.tree)
  // 平铺是单一列表：置顶主机全局置顶（树形视图则是组内置顶），其余按排序模式
  const pinned = hosts.filter((h) => store.isHostPinned(h.id))
  const rest = hosts.filter((h) => !store.isHostPinned(h.id))
  const cmp =
    store.hostSortMode === "addr"
      ? (a: HostNode, b: HostNode) => compareAddr(a.host ?? "", b.host ?? "")
      : (a: HostNode, b: HostNode) => a.label.localeCompare(b.label)
  return [...pinned.sort(cmp), ...rest.sort(cmp)] as unknown as TreeOption[]
})
const displayData = computed<TreeOption[]>(() =>
  flatMode.value ? flatTreeData.value : treeData.value,
)

/* ---------- 目录内主机总数（含子目录，tooltip 用） ---------- */
const hostCountInFolder = computed(() => {
  const map = new Map<string, number>()
  const walk = (list: HostNode[]): number => {
    let count = 0
    for (const n of list) {
      if (n.type === "host") count++
      else if (n.children) {
        const sub = walk(n.children)
        map.set(n.key, sub)
        count += sub
      }
    }
    return count
  }
  walk(store.tree)
  return map
})

/* ---------- 展开 / 收起所有目录 ---------- */
function collectFolderKeys(list: HostNode[], out: string[] = []): string[] {
  for (const n of list) {
    if (n.type === "folder") {
      out.push(n.key)
      if (n.children) collectFolderKeys(n.children, out)
    }
  }
  return out
}

const allExpanded = computed(() => {
  const folderKeys = collectFolderKeys(store.tree)
  if (folderKeys.length === 0) return false
  return folderKeys.every((k) => expandedKeys.value.includes(k))
})

// 搜索口径：名称 + 主机地址（大小写不敏感）
function nodeMatchesPattern(node: HostNode, q: string): boolean {
  if (!q) return true
  if (node.label.toLowerCase().includes(q)) return true
  return node.type === "host" && !!node.host && node.host.toLowerCase().includes(q)
}

/* ---------- 数据层过滤：先在数据里筛出命中项,再把新列表交给 NTree 渲染。
   不用 NTree 的 pattern/filter/show-irrelevant-nodes——避免其内部过滤
   与行组件更新在同一次 flush 里互相踩踏（2.45 崩溃根因） ---------- */
const isFiltering = computed(() => filter.value.trim().length > 0)

/** 剪枝：保留命中节点与其祖先路径；命中目录若无匹配子孙则保留为叶子。无命中返回 null */
function pruneToMatches(list: HostNode[], q: string): HostNode[] | null {
  const out: HostNode[] = []
  for (const n of list) {
    if (n.type === "folder" && n.children) {
      const kids = pruneToMatches(n.children, q)
      if (kids) {
        out.push({ ...n, children: kids })
        continue
      }
    }
    if (nodeMatchesPattern(n, q)) {
      out.push(n.type === "folder" ? { ...n, children: [] } : n)
    }
  }
  return out.length > 0 ? out : null
}

const filteredDisplayData = computed<TreeOption[]>(() => {
  const q = filter.value.trim().toLowerCase()
  if (!q) return displayData.value
  if (flatMode.value) {
    return (displayData.value as unknown as HostNode[]).filter((n) =>
      nodeMatchesPattern(n, q),
    ) as unknown as TreeOption[]
  }
  return (pruneToMatches(store.tree, q) ?? []) as unknown as TreeOption[]
})

// 过滤态下命中路径全部展开,展开键由过滤结果决定,不读写 expandedKeys
const visibleExpandedKeys = computed<string[]>(() => {
  if (!isFiltering.value) return expandedKeys.value
  const keys: string[] = []
  const walk = (list: HostNode[]) => {
    for (const n of list) {
      if (n.type !== "folder") continue
      keys.push(n.key)
      if (n.children) walk(n.children)
    }
  }
  walk(filteredDisplayData.value as unknown as HostNode[])
  return keys
})

function onUpdateExpandedKeys(keys: string[]) {
  if (isFiltering.value) return
  expandedKeys.value = keys
}

function toggleAllExpand() {
  expandedKeys.value = allExpanded.value ? [] : collectFolderKeys(store.tree)
}

/* ---------- 仅含目录（folder）的列表，供 NTreeSelect 选父级 ---------- */
function buildFolderOptions(list: HostNode[]): TreeSelectOption[] {
  const out: TreeSelectOption[] = []
  for (const n of list) {
    if (n.type !== "folder") continue
    const children = n.children ? buildFolderOptions(n.children) : []
    const opt: TreeSelectOption = { key: n.id, label: n.label }
    if (children.length > 0) opt.children = children
    out.push(opt)
  }
  return out
}

const folderSelectOptions = computed<TreeSelectOption[]>(() => [
  { key: 0, label: t("common.rootDir"), children: buildFolderOptions(store.tree) },
])

function renderPrefix({ option }: { option: TreeOption }) {
  const node = option as unknown as HostNode
  if (node.type === "folder") {
    // 过滤态下命中路径全展开,目录图标按展开绘制
    const expanded = isFiltering.value || expandedKeys.value.includes(node.key)
    return h(
      NIcon,
      { color: "#f1c27d", size: 16 },
      { default: () => h(expanded ? RiFolderOpenFill : RiFolderFill) },
    )
  }
  const iconUrl = node.icon ? iconStore.urlOf(node.icon) : null
  const color = node.color ?? "var(--ashell-primary, #6d5ae8)"
  const iconEl = iconUrl
    ? h("img", {
        src: iconUrl,
        width: 16,
        height: 16,
        style: {
          borderRadius: "3px",
          objectFit: "contain",
          verticalAlign: "middle",
        },
      })
    : h(NIcon, { color, size: 16 }, { default: () => h(RiTerminalBoxLine) })
  // 有会话的主机:图标右下角叠状态点(绿=活连接/琥珀=连接中/红=错误/灰=已断开)
  const status = hostSessionStatus?.value.get(node.id)
  if (!status) return iconEl
  return h("span", { class: "node-prefix-wrap" }, [
    iconEl,
    h("i", {
      class: ["node-status-dot", `status-${status}`],
      title: sessionStatusTitle(status),
    }),
  ])
}

/** 悬停节点行末右对齐的元信息：主机=地址（端口非 22 时附带），目录=主机数 */
function suffixTextOfNode(node: HostNode): string {
  if (node.type === "folder") {
    const count = hostCountInFolder.value.get(node.key) ?? 0
    return count > 0 ? t("hosts.tree.hostCountShort", { count }) : ""
  }
  return hostAddrTextOfNode(node)
}

function renderSuffix({ option }: { option: TreeOption }) {
  const node = option as unknown as HostNode
  const pinned = node.type === "host" && store.isHostPinned(node.id)
  const text = suffixTextOfNode(node)
  if (!pinned && !text) return null
  // 常驻渲染 + 0 宽度收起，悬停（CSS :hover）时宽度动画展开，名字被平滑推开；
  // 置顶图钉在折叠网格之外，不受 hover 门控
  return h("span", { class: "node-suffix-wrap" }, [
    pinned
      ? h(
          NIcon,
          { class: "node-pin", size: 12, color: "var(--ashell-primary, #6d5ae8)" },
          { default: () => h(RiPushpinFill) },
        )
      : null,
    text
      ? h("span", { class: "node-suffix" }, [
          h("span", { class: "node-suffix-text" }, text),
        ])
      : null,
  ])
}

function renderLabel({ option }: { option: TreeOption }) {
  const node = option as unknown as HostNode
  const label = String(node.label ?? "")
  const segments = splitHighlightSegments(label, filter.value)
  if (!segments.some((s) => s.hit)) return label
  return h(
    "span",
    { class: "node-label" },
    segments.map((s) => (s.hit ? h("span", { class: "node-label-hit" }, s.text) : s.text)),
  )
}

function findParentAndIndex(
  list: HostNode[],
  key: string,
  parent: HostNode | null = null,
): { parent: HostNode | null; list: HostNode[]; index: number } | null {
  for (let i = 0; i < list.length; i++) {
    const item = list[i]!
    if (item.key === key) return { parent, list, index: i }
    if (item.children) {
      const found = findParentAndIndex(item.children, key, item)
      if (found) return found
    }
  }
  return null
}

function findNode(key: string): HostNode | null {
  const found = findParentAndIndex(store.tree, key)
  return found ? found.list[found.index]! : null
}

function collectAncestorKeys(key: string): string[] {
  const keys: string[] = []
  function walk(list: HostNode[], trail: string[]): boolean {
    for (const item of list) {
      if (item.key === key) {
        keys.push(...trail)
        return true
      }
      if (item.children && walk(item.children, [...trail, item.key])) return true
    }
    return false
  }
  walk(store.tree, [])
  return keys
}

function resolveSelectedFolderGid(): number {
  const k = selectedKeys.value[0]
  if (!k) return 0
  const node = findNode(k)
  if (!node) return 0
  if (node.type === "folder") return node.id
  const found = findParentAndIndex(store.tree, k)
  if (found?.parent && found.parent.type === "folder") return found.parent.id
  return 0
}

const ctxMenuShow = ref(false)
const ctxMenuX = ref(0)
const ctxMenuY = ref(0)
const ctxMenuKey = ref<string | null>(null)

/** 在指定坐标弹出上下文菜单（key=null 表示空白处根级菜单） */
function showCtxMenu(key: string | null, x: number, y: number) {
  ctxMenuKey.value = key
  ctxMenuX.value = x
  ctxMenuY.value = y
  // 关-开一帧，让 NDropdown 在坐标变化时重新定位
  ctxMenuShow.value = false
  requestAnimationFrame(() => (ctxMenuShow.value = true))
}

/** 空白处右键：弹出根级操作菜单（新建连接 / 新建目录 / 导入 / 刷新） */
function onBlankContextMenu(e: MouseEvent) {
  e.preventDefault()
  e.stopPropagation()
  showCtxMenu(null, e.clientX, e.clientY)
}

/* ---------- 拖拽（pointer events，wry 稳定） ---------- */
const DRAG_THRESHOLD = 5

interface DragState {
  hostNode: HostNode
  startX: number
  startY: number
  active: boolean
}

let drag: DragState | null = null
const dragGhost = ref<{ x: number; y: number; label: string } | null>(null)
const dropTargetKey = ref<string | null>(null) // "folder-<id>" | "__root__" | null

const treeBodyEl = ref<HTMLElement | null>(null)

function beginHostDrag(e: PointerEvent, node: HostNode) {
  drag = {
    hostNode: node,
    startX: e.clientX,
    startY: e.clientY,
    active: false,
  }
  window.addEventListener("pointermove", onDragMove)
  window.addEventListener("pointerup", onDragEnd)
  window.addEventListener("pointercancel", onDragEnd)
}

function onDragMove(e: PointerEvent) {
  if (!drag) return
  if (!drag.active) {
    const dx = e.clientX - drag.startX
    const dy = e.clientY - drag.startY
    if (Math.hypot(dx, dy) < DRAG_THRESHOLD) return
    drag.active = true
    // 选中压制走 body class + 全局 !important 规则（见 main.css）：
    // user-select 不继承，直接设 body.style 会被面板的 text 声明屏蔽
    document.body.classList.add("ashell-dragging")
    document.body.style.cursor = "grabbing"
  }
  dragGhost.value = {
    x: e.clientX,
    y: e.clientY,
    label: drag.hostNode.label,
  }
  dropTargetKey.value = findFolderKeyAtPoint(e.clientX, e.clientY)
}

function onDragEnd(_e: PointerEvent) {
  if (!drag) return
  const wasActive = drag.active
  const node = drag.hostNode
  const target = dropTargetKey.value
  cleanupDrag()
  if (!wasActive) return
  if (!target) return

  const newGid =
    target === "__root__" ? 0 : Number(target.replace(/^folder-/, ""))
  if (!Number.isFinite(newGid)) return
  if (node.type !== "host") return

  const host = store.findHost(node.id)
  if (!host) return
  if (host.gid === newGid) return

  // 抑制 pointerup 后的 click（避免触发 NTree 的选中/展开）
  const suppress = (ev: MouseEvent) => {
    ev.preventDefault()
    ev.stopPropagation()
  }
  window.addEventListener("click", suppress, { capture: true, once: true })
  setTimeout(() => {
    window.removeEventListener("click", suppress, { capture: true } as never)
  }, 50)

  void moveHostToGid(host, newGid)
}

function cleanupDrag() {
  drag = null
  dragGhost.value = null
  dropTargetKey.value = null
  document.body.classList.remove("ashell-dragging")
  document.body.style.cursor = ""
  window.removeEventListener("pointermove", onDragMove)
  window.removeEventListener("pointerup", onDragEnd)
  window.removeEventListener("pointercancel", onDragEnd)
}

onBeforeUnmount(cleanupDrag)

/** 反查光标下的 folder 节点 key；命中 host 时落到其父；空白处落到根 */
function findFolderKeyAtPoint(x: number, y: number): string | null {
  const root = treeBodyEl.value
  if (!root) return null
  const rect = root.getBoundingClientRect()
  if (x < rect.left || x > rect.right || y < rect.top || y > rect.bottom) {
    return null
  }
  const els = document.elementsFromPoint(x, y)
  for (const el of els) {
    if (!(el instanceof HTMLElement)) continue
    if (!root.contains(el)) continue
    const carrier = el.closest<HTMLElement>("[data-node-key]")
    if (!carrier || !root.contains(carrier)) continue
    const key = carrier.dataset.nodeKey
    if (!key) continue
    const node = findNode(key)
    if (!node) continue
    if (node.type === "folder") return key
    const found = findParentAndIndex(store.tree, key)
    if (found?.parent && found.parent.type === "folder") return found.parent.key
    return "__root__"
  }
  return "__root__"
}

async function moveHostToGid(host: Host, newGid: number) {
  try {
    // update 对 icon/desc/私钥路径/keepalive 等可空字段是"直接覆盖"语义，
    // 只传 gid 会把它们清成 NULL——必须带全当前值（读改写）
    await store.editHost(host.id, {
      gid: newGid,
      icon: host.icon ?? null,
      color: host.color ?? null,
      desc: host.desc ?? null,
      private_key_path: host.private_key_path ?? null,
      protocol: host.protocol,
      baud_rate: host.baud_rate ?? null,
      data_bits: host.data_bits ?? null,
      stop_bits: host.stop_bits ?? null,
      parity: host.parity ?? null,
      flow_control: host.flow_control ?? null,
      keepalive_interval: host.keepalive_interval ?? null,
      inactivity_timeout: host.inactivity_timeout ?? null,
      idle_send_interval: host.idle_send_interval ?? null,
    })
    const folderName =
      newGid === 0 ? t("hosts.message.rootDir") : (store.findGroup(newGid)?.name ?? `#${newGid}`)
    message.success(t("hosts.message.moved", { name: host.name, target: folderName }))
    await nextTick()
    revealKey(`host-${host.id}`)
  } catch (e) {
    message.error(t("hosts.message.moveFailed", { error: String(e) }))
  }
}

function nodeProps({ option }: { option: TreeOption }) {
  const key = option.key as string
  const isDrop = dropTargetKey.value === key
  return {
    "data-node-key": key,
    "data-drop-active": isDrop ? "true" : "false",
    onContextmenu(e: MouseEvent) {
      e.preventDefault()
      e.stopPropagation()
      showCtxMenu(key, e.clientX, e.clientY)
    },
    onDblclick() {
      const node = findNode(key)
      if (!node) return
      // 双击 = 打开（已有会话则聚焦）；强制新会话降级为中键 / 右键"新建会话"
      if (node.type === "host") emit("open-host", node)
      // 目录不处理：expand-on-click 下双击的两次单击已自行抵消
    },
    onAuxclick(e: MouseEvent) {
      if (e.button !== 1) return
      const node = findNode(key)
      if (node?.type === "host") {
        e.preventDefault()
        emit("open-host", node, true)
      }
    },
    onMousedown(e: MouseEvent) {
      // 吞掉中键默认行为（自动滚动 / Linux 中键粘贴）
      if (e.button === 1) e.preventDefault()
    },
    onPointerdown(e: PointerEvent) {
      if (e.button !== 0) return
      // 批量管理模式下禁用拖拽（勾选语义优先，避免拖动与勾选互相干扰）
      if (batchMode.value) return
      // 平铺视图没有可见目录，落点语义不成立，禁用拖拽归组
      if (flatMode.value) return
      const node = findNode(key)
      if (!node || node.type !== "host") return
      beginHostDrag(e, node)
    },
  }
}

function toggleExpand(key: string) {
  const set = new Set(expandedKeys.value)
  if (set.has(key)) set.delete(key)
  else set.add(key)
  expandedKeys.value = Array.from(set)
}

/* ---------- 键盘操作 ---------- */
function focusSearch() {
  searchInputRef.value?.focus()
}

/** 面板内任意位置：Ctrl/Cmd+F 或 / 聚焦搜索 */
function onRootKeydown(e: KeyboardEvent) {
  if (e.isComposing) return
  if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "f") {
    e.preventDefault()
    focusSearch()
    return
  }
  if (e.key === "/" && !e.ctrlKey && !e.metaKey && !e.altKey) {
    const el = e.target as HTMLElement | null
    if (el?.tagName === "INPUT" || el?.tagName === "TEXTAREA" || el?.isContentEditable) return
    e.preventDefault()
    focusSearch()
  }
}

/** 搜索框内 Esc：先清空，已空则回落焦点到树 */
function onSearchEsc(e: KeyboardEvent) {
  if (e.isComposing) return
  if (filter.value) {
    filter.value = ""
    return
  }
  searchInputRef.value?.blur()
  treeBodyEl.value?.querySelector<HTMLElement>(".n-tree, .host-card-grid")?.focus()
}

/** 树上焦点：Enter 连接/展开，F2 重命名，Delete 删除，Menu 键弹菜单，Esc 清筛选 */
function onTreeKeydown(e: KeyboardEvent) {
  if (e.repeat || e.isComposing) return
  if (e.key === "Escape") {
    // Esc 级联：先关右键菜单 → 再清搜索词 → 最后取消选中
    if (ctxMenuShow.value) {
      ctxMenuShow.value = false
      return
    }
    if (filter.value) {
      e.preventDefault()
      filter.value = ""
      return
    }
    if (selectedKeys.value.length > 0) {
      e.preventDefault()
      selectedKeys.value = []
      // naive 的 pending 游标（行内淡色背景 + suffix 展开）没有公开 API，
      // 借它自己的 focusout 清理路径置空：派发 relatedTarget 为空的合成事件，
      // 不真实移焦，方向键导航不中断
      treeBodyEl.value
        ?.querySelector<HTMLElement>(".n-tree")
        ?.dispatchEvent(new FocusEvent("focusout", { relatedTarget: null }))
    }
    return
  }
  if (e.ctrlKey || e.metaKey || e.altKey) return
  if (e.key === "ContextMenu") {
    const k = selectedKeys.value[0]
    if (!k) return
    const el = treeBodyEl.value?.querySelector<HTMLElement>(
      `[data-node-key="${CSS.escape(k)}"]`,
    )
    if (!el) return
    const rect = el.getBoundingClientRect()
    showCtxMenu(k, rect.left + rect.width / 2, rect.bottom + 4)
    e.preventDefault()
    return
  }
  const k = selectedKeys.value[0]
  if (!k) return
  const node = findNode(k)
  if (!node) return
  if (e.key === "Enter") {
    e.preventDefault()
    if (node.type === "host") emit("open-host", node)
    else toggleExpand(node.key)
  } else if (e.key === "F2") {
    e.preventDefault()
    openRename(node)
  } else if (e.key === "Delete") {
    e.preventDefault()
    // 批量模式下 Delete 删勾选集（多选语义），单选语义让位
    if (batchMode.value && checkedCount.value > 0) {
      confirmBatchDelete()
      return
    }
    confirmDelete(node)
  }
}

function renderMenuIcon(comp: unknown) {
  return () => h(NIcon, null, { default: () => h(comp as never) })
}

/* ---------- 视图切换菜单（与排序子菜单同款式：当前项打勾） ---------- */
const viewModeMeta = {
  tree: { label: "hosts.tree.treeView", icon: RiNodeTree },
  flat: { label: "hosts.tree.flatView", icon: RiListUnordered },
  card: { label: "hosts.tree.cardView", icon: RiGridLine },
} as const

const viewModeOptions = computed<DropdownOption[]>(() =>
  (Object.keys(viewModeMeta) as Array<keyof typeof viewModeMeta>).map((m) => ({
    label: t(viewModeMeta[m].label),
    key: m,
    icon: renderMenuIcon(viewMode.value === m ? RiCheckLine : viewModeMeta[m].icon),
  })),
)

function onViewModeSelect(key: string | number) {
  if (key === "tree" || key === "flat" || key === "card") viewMode.value = key
}

/** 卡片视图数据源：与平铺共用"置顶在前 + 排序模式"的扁平列表，搜索过滤也已在其上完成 */
const cardHosts = computed<HostNode[]>(
  () => filteredDisplayData.value as unknown as HostNode[],
)

const ctxMenuOptions = computed<DropdownOption[]>(() => {
  const node = ctxMenuKey.value ? findNode(ctxMenuKey.value) : null
  const opts: DropdownOption[] = []
  if (!node) {
    // 空白处右键：根级操作
    opts.push(
      {
        label: t("hosts.ctxMenu.newHost"),
        key: "new-host",
        icon: renderMenuIcon(RiServerLine),
      },
      {
        label: t("hosts.tree.newFolder"),
        key: "new-folder",
        icon: renderMenuIcon(RiFolderAddLine),
      },
      { type: "divider", key: "d-blank-1" },
      {
        label: t("hosts.tree.importSshConfig"),
        key: "import-ssh",
        icon: renderMenuIcon(RiDownloadLine),
      },
      {
        label: t("hosts.tree.refresh"),
        key: "refresh",
        icon: renderMenuIcon(RiRefreshLine),
      },
      { type: "divider", key: "d-blank-2" },
      {
        label: t("hosts.tree.sort"),
        key: "sort",
        icon: renderMenuIcon(RiArrowUpDownLine),
        children: [
          {
            label: t("hosts.tree.sortByName"),
            key: "sort-name",
            icon:
              store.hostSortMode === "name"
                ? renderMenuIcon(RiCheckLine)
                : undefined,
          },
          {
            label: t("hosts.tree.sortByAddr"),
            key: "sort-addr",
            icon:
              store.hostSortMode === "addr"
                ? renderMenuIcon(RiCheckLine)
                : undefined,
          },
        ],
      },
      {
        label: t("hosts.tree.viewMode"),
        key: "view-mode",
        icon: renderMenuIcon(RiGridLine),
        children: (Object.keys(viewModeMeta) as Array<keyof typeof viewModeMeta>).map(
          (m) => ({
            label: t(viewModeMeta[m].label),
            key: `view-${m}`,
            icon:
              viewMode.value === m
                ? renderMenuIcon(RiCheckLine)
                : renderMenuIcon(viewModeMeta[m].icon),
          }),
        ),
      },
    )
    return opts
  }
  if (node.type === "folder") {
    opts.push(
      {
        label: t("hosts.ctxMenu.newSubFolder"),
        key: "new-folder",
        icon: renderMenuIcon(RiFolderAddLine),
      },
      {
        label: t("hosts.ctxMenu.newHost"),
        key: "new-host",
        icon: renderMenuIcon(RiServerLine),
      },
      { type: "divider", key: "d1" },
      {
        label: t("hosts.ctxMenu.rename"),
        key: "rename",
        icon: renderMenuIcon(RiEditLine),
      },
      {
        label: t("hosts.ctxMenu.delete"),
        key: "delete",
        icon: renderMenuIcon(RiDeleteBinLine),
      },
    )
  } else {
    opts.push(
      {
        label: t("hosts.ctxMenu.openTerminal"),
        key: "open",
        icon: renderMenuIcon(RiTerminalBoxLine),
      },
      {
        label: t("hosts.ctxMenu.newSession"),
        key: "open-new",
        icon: renderMenuIcon(RiAddLine),
      },
      { type: "divider", key: "d0" },
      { label: t("hosts.ctxMenu.edit"), key: "edit", icon: renderMenuIcon(RiEditLine) },
      {
        label: t("hosts.ctxMenu.copyConn"),
        key: "copy-conn",
        icon: renderMenuIcon(RiLink),
      },
      { label: t("hosts.ctxMenu.copy"), key: "copy", icon: renderMenuIcon(RiFileCopyLine) },
      {
        label: store.isHostPinned(node.id)
          ? t("hosts.ctxMenu.unpinTop")
          : t("hosts.ctxMenu.pinTop"),
        key: "pin-top",
        icon: renderMenuIcon(
          store.isHostPinned(node.id) ? RiPushpinFill : RiPushpinLine,
        ),
      },
      {
        label: t("hosts.ctxMenu.delete"),
        key: "delete",
        icon: renderMenuIcon(RiDeleteBinLine),
      },
    )
  }
  return opts
})

function onCtxSelect(key: string) {
  ctxMenuShow.value = false
  // 视图子菜单:键约定 view-tree / view-flat / view-card
  if (key.startsWith("view-")) {
    const m = key.slice(5) as HostViewMode
    if (m === "tree" || m === "flat" || m === "card") viewMode.value = m
    return
  }
  const targetKey = ctxMenuKey.value
  const node = targetKey ? findNode(targetKey) : null
  switch (key) {
    case "new-folder":
      openCreateFolder(node && node.type === "folder" ? node.id : 0)
      break
    case "new-host":
      emit("create-host", node && node.type === "folder" ? node.id : 0)
      break
    case "refresh":
      void onRefresh()
      break
    case "sort-name":
      store.setHostSortMode("name")
      // 树形视图排序只在目录内生效，明确告知避免"点了没反应"的误解
      message.success(
        t(flatMode.value ? "hosts.tree.sortedByName" : "hosts.tree.sortedByNameGrouped"),
      )
      break
    case "sort-addr":
      store.setHostSortMode("addr")
      message.success(
        t(flatMode.value ? "hosts.tree.sortedByAddr" : "hosts.tree.sortedByAddrGrouped"),
      )
      break
    case "import-ssh":
      importModalShow.value = true
      break
    case "open":
      if (node?.type === "host") emit("open-host", node)
      break
    case "open-new":
      if (node?.type === "host") emit("open-host", node, true)
      break
    case "edit":
      if (node?.type === "host") openEditHost(node)
      break
    case "copy":
      if (node?.type === "host") copyHost(node)
      break
    case "copy-conn":
      if (node?.type === "host") void copyConnStr(node)
      break
    case "pin-top":
      if (node?.type === "host") store.togglePinHost(node.id)
      break
    case "rename":
      if (node) openRename(node)
      break
    case "delete":
      if (node) confirmDelete(node)
      break
  }
}

const folderModalOpen = ref(false)
const folderName = ref("")
const folderParentGid = ref<number>(0)
const folderSubmitting = ref(false)

function openCreateFolder(parentGid: number) {
  folderParentGid.value = parentGid
  folderName.value = ""
  folderModalOpen.value = true
}

async function submitFolder() {
  const name = folderName.value.trim()
  if (!name) {
    message.warning(t("hosts.message.folderNameRequired"))
    return
  }
  folderSubmitting.value = true
  try {
    const g = await store.addGroup({
      parent_id: folderParentGid.value,
      name,
    })
    folderModalOpen.value = false
    message.success(t("hosts.message.folderCreated", { name }))
    await nextTick()
    revealKey(`folder-${g.id}`)
  } catch (e) {
    message.error(t("hosts.message.createFailed", { error: String(e) }))
  } finally {
    folderSubmitting.value = false
  }
}

const renameModalOpen = ref(false)
const renameValue = ref("")
const renameTarget = ref<HostNode | null>(null)
const renameSubmitting = ref(false)

function openRename(node: HostNode) {
  if (node.type === "host") {
    const host = store.findHost(node.id)
    if (host) emit("edit-host", host as Host)
    return
  }
  renameTarget.value = node
  renameValue.value = node.label
  renameModalOpen.value = true
}

async function submitRename() {
  const target = renameTarget.value
  if (!target) return
  const name = renameValue.value.trim()
  if (!name) {
    message.warning(t("hosts.message.nameRequired"))
    return
  }
  renameSubmitting.value = true
  try {
    await store.editGroup(target.id, { name })
    renameModalOpen.value = false
    message.success(t("hosts.message.renamed"))
  } catch (e) {
    message.error(t("hosts.message.renameFailed", { error: String(e) }))
  } finally {
    renameSubmitting.value = false
  }
}

function openEditHost(node: HostNode) {
  const host = store.findHost(node.id)
  if (!host) {
    message.error(t("hosts.message.hostNotFound"))
    return
  }
  emit("edit-host", host as Host)
}

async function copyHost(node: HostNode) {
  const host = store.findHost(node.id)
  if (!host) return
  try {
    await store.addHost({
      gid: host.gid,
      name: t("hosts.message.copiedName", { name: host.name }),
      addr: host.addr,
      port: host.port,
      username: host.username,
      icon: host.icon ?? null,
      color: host.color ?? null,
      desc: host.desc ?? null,
    })
    message.success(t("hosts.message.copied"))
  } catch (e) {
    message.error(t("hosts.message.copyFailed", { error: String(e) }))
  }
}

/** 复制连接串（user@addr:port），与"复制主机"（克隆记录）区分 */
async function copyConnStr(node: HostNode) {
  const host = store.findHost(node.id)
  if (!host) return
  const auth = host.username ? `${host.username}@` : ""
  const text = `${auth}${host.addr}:${host.port}`
  try {
    await copyText(text)
    message.success(t("hosts.message.connCopied", { text }))
  } catch (e) {
    message.error(t("hosts.message.copyFailed", { error: String(e) }))
  }
}

function confirmDelete(node: HostNode) {
  const tip =
    node.type === "folder"
      ? t("hosts.message.deleteFolderConfirm", { name: node.label })
      : t("hosts.message.deleteHostConfirm", { name: node.label })
  dialog.warning({
    title: t("hosts.message.deleteTitle"),
    content: tip,
    positiveText: t("common.delete"),
    negativeText: t("common.cancel"),
    onPositiveClick: async () => {
      try {
        if (node.type === "folder") {
          // 目录删除为级联软删且本期不可撤销（组恢复涉 path 冲突处理），维持轻提示
          await store.removeGroup(node.id)
          message.success(t("hosts.message.deleted"))
        } else {
          await store.removeHost(node.id)
          // 单删撤销窗口：替代原"已删除"轻提示
          notifyDeleted([node.id], node.label)
        }
      } catch (e) {
        message.error(t("hosts.message.deleteFailed", { error: String(e) }))
      }
    },
  })
}

function revealKey(key: string) {
  const ancestors = collectAncestorKeys(key)
  const set = new Set(expandedKeys.value)
  for (const a of ancestors) set.add(a)
  expandedKeys.value = Array.from(set)
  selectedKeys.value = [key]
}

/* ---------- 批量管理：勾选主机后批量连接 / 移动 / 删除 ---------- */

const batchMode = ref(false)
/** NTree checkable 的勾选键（cascade：勾目录=子孙全中，目录本身不算主机） */
const checkedKeys = ref<string[]>([])
const batchMoveOpen = ref(false)
const batchMoveTarget = ref<number>(0)
const batchSubmitting = ref(false)

watch(batchMode, (v) => {
  if (!v) checkedKeys.value = []
})

/** 勾选集中的主机 id（只取 host-* 键） */
const checkedHostIds = computed(() =>
  checkedKeys.value
    .filter((k) => k.startsWith("host-"))
    .map((k) => Number(k.slice(5)))
    .filter((n) => Number.isFinite(n)),
)
const checkedCount = computed(() => checkedHostIds.value.length)

function selectAllHosts() {
  checkedKeys.value = collectHosts(store.tree).map((h) => h.key)
}

function clearChecked() {
  checkedKeys.value = []
}

/** 卡片视图的勾选切换（NTree checkable 的卡片对应物，键约定一致） */
function toggleCardCheck(key: string) {
  const set = new Set(checkedKeys.value)
  if (set.has(key)) set.delete(key)
  else set.add(key)
  checkedKeys.value = Array.from(set)
}

/** 批量连接：全部以新会话打开（与右键"新建会话"同语义），逐台错峰触发。
 *  不能同帧连开：后开的 tab 处于未激活态（容器 display:none）无法 fit，
 *  会以 xterm 默认 80 列建连；用户切到该 tab 时列数变化触发远端 SIGWINCH，
 *  对慢启动 shell（macOS zsh）会把 cwd 注入行在 ZLE 里 pending 的窗口内
 *  反复重绘，击穿后端回显剥离预算后注入行回显可见（折行残影）。
 *  逐台等本 tab 完成 挂载→fit→建连 再开下一台，每台都以真实列数建连。 */
const batchConnecting = ref(false)

async function batchConnect() {
  if (checkedCount.value === 0 || batchConnecting.value) return
  batchConnecting.value = true
  try {
    const nodes = checkedHostIds.value
      .map((id) => findNode(`host-${id}`))
      .filter((n): n is HostNode => !!n && n.type === "host")
    let opened = 0
    for (const n of nodes) {
      emit("open-host", n, true)
      opened++
      if (opened < nodes.length) {
        await new Promise((r) => setTimeout(r, 250))
      }
    }
    message.success(t("hosts.message.batchConnectOpened", { count: opened }))
  } finally {
    batchConnecting.value = false
  }
}

function openBatchMove() {
  if (checkedCount.value === 0) return
  batchMoveTarget.value = 0
  batchMoveOpen.value = true
}

async function submitBatchMove() {
  const ids = checkedHostIds.value
  if (ids.length === 0) return
  batchSubmitting.value = true
  try {
    const moved = await store.moveHosts(ids, batchMoveTarget.value)
    batchMoveOpen.value = false
    const folderName =
      batchMoveTarget.value === 0
        ? t("hosts.message.rootDir")
        : (store.findGroup(batchMoveTarget.value)?.name ?? `#${batchMoveTarget.value}`)
    message.success(t("hosts.message.batchMoved", { count: moved, target: folderName }))
    clearChecked()
  } catch (e) {
    message.error(t("hosts.message.moveFailed", { error: String(e) }))
  } finally {
    batchSubmitting.value = false
  }
}

function confirmBatchDelete() {
  const ids = checkedHostIds.value
  if (ids.length === 0) return
  dialog.warning({
    title: t("hosts.message.deleteTitle"),
    content: t("hosts.message.batchDeleteConfirm", { count: ids.length }),
    positiveText: t("common.delete"),
    negativeText: t("common.cancel"),
    onPositiveClick: async () => {
      try {
        const r = await store.removeHosts(ids)
        // 被跳过的成员（跳板机引用冲突）未删除，不在撤销窗口内
        const skippedIds = new Set(r.skipped.map((s) => s.id))
        const deletedIds = ids.filter((id) => !skippedIds.has(id))
        if (r.skipped.length > 0) {
          const names = r.skipped.map((s) => `${s.name} ← ${s.referrer}`).join(", ")
          message.warning(
            t("hosts.message.batchDeletePartial", {
              deleted: r.deleted,
              skipped: names,
            }),
          )
        }
        const firstDeletedId = deletedIds[0]
        if (firstDeletedId !== undefined) {
          notifyDeleted(deletedIds, store.findHost(firstDeletedId)?.name ?? "")
        }
        clearChecked()
      } catch (e) {
        message.error(t("hosts.message.deleteFailed", { error: String(e) }))
      }
    },
  })
}

function newFolderAtSelection() {
  openCreateFolder(resolveSelectedFolderGid())
}

function newHostAtSelection() {
  emit("create-host", resolveSelectedFolderGid())
}

async function onRefresh() {
  try {
    await store.refresh()
    message.success(t("hosts.message.refreshed"))
  } catch (e) {
    message.error(t("hosts.message.refreshFailed", { error: String(e) }))
  }
}
</script>

<template>
  <div class="host-tree" @keydown="onRootKeydown">
    <div class="tree-header">
      <span class="tree-title">{{ t("hosts.tree.title") }}</span>
      <div class="header-actions">
        <NTooltip>
          <template #trigger>
            <NButton
              size="small"
              quaternary
              circle
              type="primary"
              :aria-label="t('hosts.ctxMenu.newHost')"
              @click="newHostAtSelection"
            >
              <template #icon>
                <NIcon :size="16"><RiAddCircleLine /></NIcon>
              </template>
            </NButton>
          </template>
          {{ t("hosts.ctxMenu.newHost") }}
        </NTooltip>
        <NTooltip>
          <template #trigger>
            <NButton
              size="small"
              quaternary
              circle
              :aria-label="t('hosts.tree.newFolder')"
              @click="newFolderAtSelection"
            >
              <template #icon>
                <NIcon :size="16"><RiFolderAddLine /></NIcon>
              </template>
            </NButton>
          </template>
          {{ t("hosts.tree.newFolder") }}
        </NTooltip>
        <NTooltip>
          <template #trigger>
            <NButton
              size="small"
              quaternary
              circle
              :type="batchMode ? 'primary' : 'default'"
              :aria-label="batchMode ? t('hosts.tree.batchExit') : t('hosts.tree.batchMode')"
              @click="batchMode = !batchMode"
            >
              <template #icon>
                <NIcon :size="16"><RiCheckboxLine /></NIcon>
              </template>
            </NButton>
          </template>
          {{ batchMode ? t("hosts.tree.batchExit") : t("hosts.tree.batchMode") }}
        </NTooltip>
        <NTooltip>
          <template #trigger>
            <NButton
              size="small"
              quaternary
              circle
              :type="hostsPinned ? 'primary' : 'default'"
              :aria-label="hostsPinned ? t('hosts.tree.unpin') : t('hosts.tree.pin')"
              @click="hostsPinned = !hostsPinned"
            >
              <template #icon>
                <NIcon :size="16">
                  <component :is="hostsPinned ? RiPushpinFill : RiPushpinLine" />
                </NIcon>
              </template>
            </NButton>
          </template>
          {{ hostsPinned ? t("hosts.tree.unpin") : t("hosts.tree.pin") }}
        </NTooltip>
        <NTooltip>
          <template #trigger>
            <NButton
              size="small"
              quaternary
              circle
              :aria-label="t('common.close')"
              @click="emit('close')"
            >
              <template #icon>
                <NIcon :size="16"><RiCloseLine /></NIcon>
              </template>
            </NButton>
          </template>
          {{ t("common.close") }}
        </NTooltip>
      </div>
    </div>

    <div class="tree-search">
      <NInput
        ref="searchInputRef"
        v-model:value="filter"
        size="small"
        :placeholder="t('hosts.tree.searchPlaceholder')"
        clearable
        @keydown.esc="onSearchEsc"
      >
        <template #prefix>
          <NIcon><RiSearchLine /></NIcon>
        </template>
        <template #suffix>
          <NDropdown trigger="click" :options="viewModeOptions" @select="onViewModeSelect">
            <NTooltip>
              <template #trigger>
                <NButton
                  size="tiny"
                  quaternary
                  circle
                  :type="viewMode === 'tree' ? 'default' : 'primary'"
                  :aria-label="t('hosts.tree.viewMode')"
                >
                  <template #icon>
                    <NIcon :size="16">
                      <component :is="viewModeMeta[viewMode].icon" />
                    </NIcon>
                  </template>
                </NButton>
              </template>
              {{ t("hosts.tree.viewMode") }}
            </NTooltip>
          </NDropdown>
          <NTooltip>
            <template #trigger>
              <NButton
                size="tiny"
                quaternary
                circle
                :disabled="flatMode"
                :aria-label="allExpanded ? t('hosts.tree.collapseAll') : t('hosts.tree.expandAll')"
                @click="toggleAllExpand"
              >
                <template #icon>
                  <NIcon :size="14">
                    <component :is="allExpanded ? RiCollapseDiagonalLine : RiExpandDiagonalLine" />
                  </NIcon>
                </template>
              </NButton>
            </template>
            {{ allExpanded ? t("hosts.tree.collapseAll") : t("hosts.tree.expandAll") }}
          </NTooltip>
        </template>
      </NInput>
    </div>

    <!-- 批量管理操作条 -->
    <div v-if="batchMode" class="batch-bar">
      <NButton size="tiny" quaternary @click="selectAllHosts">
        {{ t("hosts.tree.batchSelectAll") }}
      </NButton>
      <NButton size="tiny" quaternary :disabled="checkedCount === 0" @click="clearChecked">
        {{ t("hosts.tree.batchClear") }}
      </NButton>
      <span class="batch-count">
        {{ t("hosts.tree.batchCount", { count: checkedCount }) }}
      </span>
      <div class="batch-actions">
        <NButton
          size="tiny"
          type="primary"
          :disabled="checkedCount === 0"
          :loading="batchConnecting"
          @click="batchConnect"
        >
          {{ t("hosts.tree.batchConnect") }}
        </NButton>
        <NButton size="tiny" :disabled="checkedCount === 0" @click="openBatchMove">
          {{ t("hosts.tree.batchMove") }}
        </NButton>
        <NButton
          size="tiny"
          type="error"
          secondary
          :disabled="checkedCount === 0"
          @click="confirmBatchDelete"
        >
          {{ t("hosts.tree.batchDelete") }}
        </NButton>
        <NButton size="tiny" quaternary @click="batchMode = false">
          {{ t("hosts.tree.batchExit") }}
        </NButton>
      </div>
    </div>

    <div
      ref="treeBodyEl"
      class="tree-body"
      :class="{ 'drop-on-root': dropTargetKey === '__root__' }"
      :data-drop-key="dropTargetKey ?? ''"
      @contextmenu="onBlankContextMenu"
      @keydown="onTreeKeydown"
    >
      <div class="tree-spin">
        <NEmpty
          v-if="!store.loading && treeData.length === 0"
          :description="t('hosts.tree.empty')"
        >
          <div class="empty-actions">
            <NButton type="primary" size="small" @click="newHostAtSelection">
              <template #icon>
                <NIcon><RiServerLine /></NIcon>
              </template>
              {{ t("hosts.ctxMenu.newHost") }}
            </NButton>
            <NButton size="small" @click="importModalShow = true">
              <template #icon>
                <NIcon><RiDownloadLine /></NIcon>
              </template>
              {{ t("hosts.tree.importSshConfig") }}
            </NButton>
          </div>
        </NEmpty>
        <NEmpty
          v-else-if="!store.loading && isFiltering && filteredDisplayData.length === 0"
          :description="t('hosts.tree.noMatch')"
        >
          <NButton size="small" quaternary @click="filter = ''">
            {{ t("hosts.tree.clearFilter") }}
          </NButton>
        </NEmpty>
        <HostCardGrid
          v-else-if="viewMode === 'card'"
          :hosts="cardHosts"
          :selected-keys="selectedKeys"
          :checked-keys="checkedKeys"
          :batch-mode="batchMode"
          :filter="filter"
          :session-status="hostSessionStatus ?? undefined"
          @select="(k: string) => (selectedKeys = [k])"
          @open="(n: HostNode) => emit('open-host', n)"
          @open-new="(n: HostNode) => emit('open-host', n, true)"
          @menu="showCtxMenu"
          @toggle-check="toggleCardCheck"
        />
        <NTree
          v-else
          :data="filteredDisplayData"
          block-line
          show-line
          ellipsis
          expand-on-click
          :selected-keys="selectedKeys"
          :expanded-keys="visibleExpandedKeys"
          :render-label="renderLabel"
          :render-prefix="renderPrefix"
          :render-suffix="renderSuffix"
          :node-props="nodeProps"
          :selectable="true"
          :checkable="batchMode"
          :checked-keys="checkedKeys"
          key-field="key"
          label-field="label"
          children-field="children"
          style="height: 100%"
          @update:selected-keys="(k: string[]) => (selectedKeys = k)"
          @update:expanded-keys="onUpdateExpandedKeys"
          @update:checked-keys="(k: string[]) => (checkedKeys = k)"
        />
      </div>
    </div>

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

    <!-- 拖拽 ghost：跟随鼠标显示主机名 -->
    <Teleport to="body">
      <div
        v-if="dragGhost"
        class="drag-ghost"
        :style="{ left: dragGhost.x + 12 + 'px', top: dragGhost.y + 12 + 'px' }"
      >
        <NIcon :size="14" color="var(--ashell-primary, #6d5ae8)"><RiTerminalBoxLine /></NIcon>
        <span>{{ dragGhost.label }}</span>
      </div>
    </Teleport>

    <NModal v-model:show="folderModalOpen" :mask-closable="false">
      <NCard
        style="width: 420px"
        :title="t('hosts.tree.newFolderDialog')"
        size="small"
        :bordered="false"
        role="dialog"
        aria-modal="true"
      >
        <NForm
          label-placement="top"
          require-mark-placement="right-hanging"
          size="small"
        >
          <NFormItem :label="t('hosts.tree.parentDir')" :show-feedback="false">
            <NTreeSelect
              v-model:value="folderParentGid"
              :options="folderSelectOptions"
              key-field="key"
              label-field="label"
              children-field="children"
              default-expand-all
              :consistent-menu-width="false"
              :placeholder="t('hosts.tree.parentDirPlaceholder')"
            />
          </NFormItem>
          <div style="margin-top: 12px">
            <NFormItem :label="t('hosts.tree.name')" :show-feedback="false">
              <NInput
                v-model:value="folderName"
                :placeholder="t('hosts.tree.namePlaceholder')"
                autofocus
                @keydown.enter="submitFolder"
              />
            </NFormItem>
          </div>
        </NForm>
        <template #footer>
          <NSpace justify="end">
            <NButton :disabled="folderSubmitting" @click="folderModalOpen = false">
              {{ t("hosts.tree.cancel") }}
            </NButton>
            <NButton
              type="primary"
              :loading="folderSubmitting"
              @click="submitFolder"
            >
              {{ t("hosts.tree.create") }}
            </NButton>
          </NSpace>
        </template>
      </NCard>
    </NModal>

    <NModal v-model:show="renameModalOpen" :mask-closable="false">
      <NCard
        style="width: 380px"
        :title="t('hosts.tree.renameDialog')"
        size="small"
        :bordered="false"
      >
        <NInput
          v-model:value="renameValue"
          autofocus
          @keydown.enter="submitRename"
        />
        <template #footer>
          <NSpace justify="end">
            <NButton :disabled="renameSubmitting" @click="renameModalOpen = false">
              {{ t("hosts.tree.cancel") }}
            </NButton>
            <NButton
              type="primary"
              :loading="renameSubmitting"
              @click="submitRename"
            >
              {{ t("hosts.tree.save") }}
            </NButton>
          </NSpace>
        </template>
      </NCard>
    </NModal>

    <!-- 批量移动：选目标目录 -->
    <NModal v-model:show="batchMoveOpen" :mask-closable="false">
      <NCard
        style="width: 420px"
        :title="t('hosts.tree.batchMoveDialog', { count: checkedCount })"
        size="small"
        :bordered="false"
        role="dialog"
        aria-modal="true"
      >
        <NFormItem :label="t('hosts.tree.batchMoveTarget')" :show-feedback="false">
          <NTreeSelect
            v-model:value="batchMoveTarget"
            :options="folderSelectOptions"
            key-field="key"
            label-field="label"
            children-field="children"
            default-expand-all
            :consistent-menu-width="false"
            :placeholder="t('hosts.tree.parentDirPlaceholder')"
          />
        </NFormItem>
        <template #footer>
          <NSpace justify="end">
            <NButton :disabled="batchSubmitting" @click="batchMoveOpen = false">
              {{ t("hosts.tree.cancel") }}
            </NButton>
            <NButton
              type="primary"
              :loading="batchSubmitting"
              @click="submitBatchMove"
            >
              {{ t("hosts.tree.move") }}
            </NButton>
          </NSpace>
        </template>
      </NCard>
    </NModal>

    <SshConfigImportModal v-model:show="importModalShow" />
  </div>
</template>

<style scoped>
.host-tree {
  display: flex;
  flex-direction: column;
  height: 100%;
  padding: 12px;
  gap: 10px;
}

/* 批量管理操作条：勾选统计 + 批量动作 */
.batch-bar {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  padding: 6px 8px;
  border-radius: 8px;
  background: var(--ashell-hover);
}

.batch-count {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
  white-space: nowrap;
}

.batch-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  margin-left: auto;
}

.tree-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  min-width: 0;
}

.tree-title {
  flex: 1;
  min-width: 0;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-subtle);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.header-actions {
  display: flex;
  align-items: center;
  gap: 2px;
  flex-shrink: 0;
}

.tree-search {
  flex-shrink: 0;
}

/* 收进输入框的视图切换小按钮：贴紧排布 */
.tree-search :deep(.n-input__suffix) {
  gap: 2px;
}

.tree-body {
  flex: 1;
  overflow: auto;
  margin: 0 -8px;
  padding: 0 4px;
  border-radius: 6px;
  transition: background 0.12s ease, box-shadow 0.12s ease;
}

.tree-body.drop-on-root {
  background: color-mix(in srgb, var(--ashell-primary) 6%, transparent);
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ashell-primary) 45%, transparent);
}

.tree-spin {
  height: 100%;
}

/* 空态下的引导操作 */
.empty-actions {
  display: flex;
  justify-content: center;
  gap: 8px;
  margin-top: 8px;
}

:deep(.n-tree-node-content) {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  border-radius: 6px;
}

:deep(.n-tree-node--selected .n-tree-node-content) {
  background: color-mix(in srgb, var(--ashell-primary) 15%, transparent) !important;
}

/* 悬停节点行末元信息：grid 0fr→1fr 做宽度动画，悬停时名字被平滑推开而非跳变；
   不支持网格轨道动画的引擎（旧 WebKitGTK）退化为直接展开，功能不受影响 */
:deep(.n-tree-node-content__suffix) {
  flex-shrink: 0;
  min-width: 0;
  max-width: 60%;
}
:deep(.node-suffix) {
  display: grid;
  grid-template-columns: 0fr;
  margin-left: 0;
  opacity: 0;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  transition:
    grid-template-columns 0.18s ease,
    opacity 0.18s ease,
    margin-left 0.18s ease;
}
:deep(.n-tree-node-content:hover .node-suffix) {
  grid-template-columns: 1fr;
  margin-left: 8px;
  /* 元信息是可读文字，叠加后须过 AA（0.55 叠亮色正文仅 ~3.4:1） */
  opacity: 0.7;
}
/* 选中/键盘待选行常驻展开（悬停、选中、方向键待选任一命中即显示；方向键移动时
   naive 会把虚拟滚动滚到待选行，展开正好可见；焦点离开树时 pending 自动清空） */
:deep(.n-tree-node--selected .node-suffix) {
  grid-template-columns: 1fr;
  margin-left: 8px;
  opacity: 0.7;
}
:deep(.n-tree-node--pending .node-suffix) {
  grid-template-columns: 1fr;
  margin-left: 8px;
  opacity: 0.7;
}
:deep(.node-suffix-text) {
  grid-column: 1;
  min-width: 0;
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}

/* 置顶图钉：suffix 内、折叠网格外的常驻图标；行末元信息外层容器 inline-flex 收紧排布 */
:deep(.node-suffix-wrap) {
  display: inline-flex;
  align-items: center;
  min-width: 0;
}
:deep(.node-pin) {
  flex-shrink: 0;
  margin-right: 4px;
}

/* 拖拽中：drop 目标 folder 高亮（卡片视图的 .host-card 也带 data-node-key，
   必须排除，否则这里的 background/transition 会覆盖卡片自身的状态样式） */
.tree-body[data-drop-key] :deep([data-node-key]:not(.host-card)) {
  transition: background 0.12s ease, box-shadow 0.12s ease;
}
.tree-body[data-drop-key=""] :deep([data-node-key]:not(.host-card)) {
  background: transparent;
}
</style>

<style>
/* drop target 高亮（穿透 scoped，因为 data-node-key 是动态加在内部节点上） */
.host-tree .tree-body [data-node-key].drop-target,
.host-tree .tree-body [data-node-key][data-drop-active="true"] {
  outline: 2px solid color-mix(in srgb, var(--ashell-primary) 55%, transparent);
  outline-offset: -2px;
  border-radius: 6px;
}

.drag-ghost {
  position: fixed;
  z-index: 9999;
  pointer-events: none;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 10px;
  background: var(--ashell-panel-bg, #1f1f24);
  color: var(--ashell-text, #e5e5ea);
  border: 1px solid color-mix(in srgb, var(--ashell-primary) 50%, transparent);
  border-radius: 6px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  box-shadow: 0 6px 20px rgba(0, 0, 0, 0.35);
  user-select: none;
  white-space: nowrap;
}

/* 节点 tooltip（NTooltip 挂到 body，样式须全局） */
/* 搜索命中子串（renderLabel 动态创建、挂在 NTree 子树，scoped 属性够不到，样式须全局） */
.node-label-hit {
  color: var(--ashell-primary, #6d5ae8);
  font-weight: 600;
}

/* 主机会话状态点（renderPrefix 动态创建，样式须全局）。配色与 TabBar 状态点一致 */
.node-prefix-wrap {
  position: relative;
  display: inline-flex;
}

.node-status-dot {
  position: absolute;
  right: -3px;
  bottom: -3px;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  border: 1.5px solid var(--ashell-panel-bg);
  box-sizing: content-box;
}

.node-status-dot.status-connected {
  background: var(--ashell-success);
}

.node-status-dot.status-connecting {
  background: var(--ashell-warning);
  animation: node-status-pulse 1.4s ease-in-out infinite;
}

.node-status-dot.status-error {
  background: var(--ashell-danger);
}

.node-status-dot.status-closed {
  background: var(--ashell-text-subtle, rgba(255, 255, 255, 0.3));
  opacity: 0.5;
}

@keyframes node-status-pulse {
  0%,
  100% {
    opacity: 1;
    transform: scale(0.85);
  }
  50% {
    opacity: 0.5;
    transform: scale(1);
  }
}

/* 拖拽中抑制行内元信息展开（body class 由拖拽逻辑维护，scoped 够不到 body 级状态） */
body.ashell-dragging .host-tree .node-suffix {
  grid-template-columns: 0fr !important;
  margin-left: 0 !important;
  opacity: 0 !important;
}
</style>
