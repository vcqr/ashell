<script setup lang="ts">
import {
  RiArchiveLine,
  RiArrowDownSLine,
  RiArrowLeftSLine,
  RiArrowRightSLine,
  RiArrowUpLine,
  RiBarChartLine,
  RiBookmark2Line,
  RiCheckDoubleLine,
  RiCloseLine,
  RiDeleteBinLine,
  RiDownloadLine,
  RiEditLine,
  RiExternalLinkLine,
  RiEyeLine,
  RiEyeOffLine,
  RiFileAddLine,
  RiFileCopyLine,
  RiFileTextLine,
  RiFocus3Line,
  RiFolderAddLine,
  RiFolderOpenLine,
  RiLayoutBottomLine,
  RiLayoutLeftLine,
  RiLayoutRightLine,
  RiMacbookLine,
  RiRefreshLine,
  RiScissorsCutLine,
  RiSearchLine,
  RiSendPlaneLine,
  RiShieldCheckLine,
  RiSparklingLine,
  RiStarFill,
  RiStarLine,
  RiTerminalBoxLine,
  RiTimeLine,
  RiUploadCloudLine,
} from "@remixicon/vue"
import { isTauri } from "@/utils/platform"
import { DRAG_LEAVE_EVENT, DRAG_OVER_EVENT, dispatchPathDrop, publishCrossWindowPathDrop } from "@/composables/useFileDropBridge"
import { computed, defineAsyncComponent, h, onBeforeUnmount, onMounted, ref, watch } from "vue"
import {
  NBadge,
  NButton,
  NDataTable,
  NDropdown,
  NEmpty,
  NIcon,
  NInput,
  NModal,
  NPopover,
  NSpace,
  NSpin,
  NSplit,
  NTag,
  NTooltip,
  NUpload,
  useDialog,
  useMessage,
} from "naive-ui"
import type {
  DataTableColumns,
  DataTableSortState,
  InputInst,
  UploadCustomRequestOptions,
} from "naive-ui"

import {
  compressSftp as compressApi,
  downloadStream,
  duplicate as duplicateApi,
  duSize,
  elevateSftp,
  extractSftp as extractApi,
  isAbortError,
  listSftp,
  mkdir as mkdirApi,
  move as moveApi,
  removeDir,
  removeFile,
  rename as renameApi,
  touch as touchApi,
  uploadStream,
} from "@/api/sftp"
import { useI18n } from "vue-i18n"
import { useSftpStore } from "@/stores/sftp"
import { useStartupStore } from "@/stores/startup"
import type { OsDropEntry, OsDropFolder, SftpFile, TransferTask } from "@/types"
import { humanSize } from "@/utils/humanSize"
import { joinPath, normalizePath, parentPath } from "@/utils/pathJoin"
import { formatUnix } from "@/utils/time"
import MkdirDialog from "@/components/sftp/MkdirDialog.vue"
import RenameDialog from "@/components/sftp/RenameDialog.vue"
import PropsModal from "@/components/sftp/PropsModal.vue"
import SftpUploadList from "@/components/sftp/SftpUploadList.vue"
import SftpDownloadList from "@/components/sftp/SftpDownloadList.vue"
// FileEditor 连带 codemirror + 全部语言包体积可观，且只有打开编辑器才用到，
// 异步组件让这部分代码随首个 FileEditor 挂载才加载，不进主包
const FileEditor = defineAsyncComponent(() => import("@/components/sftp/FileEditor.vue"))
import FilePreview from "@/components/sftp/FilePreview.vue"
import LocalPane from "@/components/sftp/LocalPane.vue"
import { sftpFileIcon } from "@/utils/fileIcon"
import { isPreviewable } from "@/utils/fileType"
import {
  downloadToLocal,
  listLocalFs,
  transferProgress,
  uploadLocalToRemote,
} from "@/api/local"
import { openSftpInNewWindow } from "@/utils/newWindow"
import { getHost } from "@/api/hosts"
import { useFileDrag } from "@/composables/useFileDrag"
import { useDrawerWidth } from "@/composables/useDrawerWidth"
import { usePanelSwitchClosed } from "@/composables/usePanels"
import { useMultiSelect } from "@/composables/useMultiSelect"

interface Props {
  open: boolean
  sid: string | null
  hostName?: string
  hostAddr?: string
  /** 关联主机 id（提权时后端凭此取主机密码作为 sudo 密码回退） */
  hostId?: number | null
  /** 堡垒机（交互网关）模式：事前置灰提权/切换用户（exec 够不到目标机）。
   *  缺省时回退按 hostId 从主机 store 查（独立窗口 store 为空，由 URL 传入） */
  bastion?: boolean
  /** 绑定终端上报的工作目录（OSC 9;9 / OSC 7）：目录跟随开启时远程栏随之跳转 */
  cwd?: string
  /** 独立窗口模式：面板铺满窗口、无宽度拖拽，关闭按钮直接关窗口 */
  standalone?: boolean
}

const props = defineProps<Props>()
const emit = defineEmits<{
  "update:open": [value: boolean]
  "send-to-ai": [text: string]
  "open-terminal-here": [path: string]
}>()

const { t } = useI18n()
const message = useMessage()
const dialog = useDialog()
const store = useSftpStore()
const startupStore = useStartupStore()

const loading = ref(false)
const files = ref<SftpFile[]>([])
const currentPath = ref<string>("/")

/** 隐藏文件（dotfile）显示开关：默认隐藏，与 Finder/资源管理器一致 */
const showHidden = ref(false)
/** 当前目录名称过滤（前端即时过滤，只影响显示与选择范围） */
const filterText = ref("")
/** 表格实际渲染的列表（隐藏文件关闭时过滤 dotfile；多选基于该列表） */
const displayFiles = computed(() => {
  const base = showHidden.value
    ? files.value
    : files.value.filter((f) => !f.file_name.startsWith("."))
  const q = filterText.value.trim().toLowerCase()
  if (!q) return base
  return base.filter((f) => f.file_name.toLowerCase().includes(q))
})

/* ---------- 远程栏多选（与本地栏共用 useMultiSelect 语义） ---------- */

const {
  selectedFiles: remoteSelectedFiles,
  isSelected: isRemoteSelected,
  selectExclusive: selectRemoteExclusive,
  onRowClick: onRemoteRowClick,
  collectForTransfer: collectRemoteForTransfer,
  clearSelection: clearRemoteSelection,
  selectAll: selectRemoteAll,
} = useMultiSelect(displayFiles)

/** 远程栏剪贴板（内部复制/剪切 -> 粘贴；cut 粘贴 = 跨目录 move） */
const remoteClipboard = ref<{ op: "copy" | "cut"; files: SftpFile[] } | null>(null)

/** 双栏下最近交互的面板：Ctrl+A 全选的目标 */
const activePane = ref<"remote" | "local">("remote")

/* ---------- 导航历史（前进/后退）与访问记录 ---------- */

const backStack = ref<string[]>([])
const forwardStack = ref<string[]>([])
/** 会话内访问过的目录（新 -> 旧，去重，供书签浮层"最近访问"展示） */
const recentPaths = ref<string[]>([])

const canBack = computed(() => backStack.value.length > 0)
const canForward = computed(() => forwardStack.value.length > 0)

function pushRecent(path: string) {
  recentPaths.value = [path, ...recentPaths.value.filter((x) => x !== path)].slice(0, 30)
}

function goBack() {
  const prev = backStack.value.pop()
  if (prev) void load(prev, "back")
}

function goForward() {
  const next = forwardStack.value.pop()
  if (next) void load(next, "forward")
}

/** 面包屑分段：根目录固定为首段（显示 "/"），后续逐级拼接 */
const crumbs = computed<Array<{ name: string; full: string }>>(() => {
  const p = currentPath.value || "/"
  const parts = p.split("/").filter(Boolean)
  const out: Array<{ name: string; full: string }> = [{ name: "/", full: "/" }]
  let acc = ""
  for (const part of parts) {
    acc += `/${part}`
    out.push({ name: part, full: acc })
  }
  return out
})

/* ---------- 书签（localStorage 持久化，全局共用） ---------- */

const BOOKMARKS_KEY = "ashell:sftp-bookmarks"
interface Bookmark {
  path: string
}

function loadBookmarks(): Bookmark[] {
  try {
    const raw = localStorage.getItem(BOOKMARKS_KEY)
    const arr = raw ? JSON.parse(raw) : []
    return Array.isArray(arr)
      ? arr.filter((b): b is Bookmark => b && typeof b.path === "string")
      : []
  } catch {
    return []
  }
}

const bookmarks = ref<Bookmark[]>(loadBookmarks())

function persistBookmarks() {
  try {
    localStorage.setItem(BOOKMARKS_KEY, JSON.stringify(bookmarks.value))
  } catch {
    // ignore
  }
}

const isBookmarked = computed(() =>
  bookmarks.value.some((b) => b.path === currentPath.value),
)

function toggleBookmark() {
  const p = currentPath.value
  if (isBookmarked.value) {
    bookmarks.value = bookmarks.value.filter((b) => b.path !== p)
  } else {
    bookmarks.value = [...bookmarks.value, { path: p }]
  }
  persistBookmarks()
}

function removeBookmark(path: string) {
  bookmarks.value = bookmarks.value.filter((b) => b.path !== path)
  persistBookmarks()
}

/* ---------- 键盘导航光标（↑↓ 移动、Enter/F2/Delete 等作用于光标行） ---------- */

const cursorKey = ref<string | null>(null)

const mkdirOpen = ref(false)
const mkdirMode = ref<"mkdir" | "touch">("mkdir")
const renameOpen = ref(false)
const renameTarget = ref<SftpFile | null>(null)

const pathEditing = ref(false)
const pathDraft = ref("")
const pathInputRef = ref<InputInst | null>(null)

const uploadModalOpen = ref(false)
const downloadModalOpen = ref(false)

const editorOpen = ref(false)
const editorFile = ref<SftpFile | null>(null)

const previewOpen = ref(false)
const previewFile = ref<SftpFile | null>(null)

/** 属性弹窗（可编辑权限/属主） */
const propsOpen = ref(false)
const propsTarget = ref<SftpFile | null>(null)

const ctxMenuVisible = ref(false)
const ctxMenuX = ref(0)
const ctxMenuY = ref(0)
const ctxMenuTarget = ref<SftpFile | null>(null)

const panelRef = ref<HTMLElement | null>(null)

// ===== 发送给 AI 提示词浮层 =====
const aiPromptVisible = ref(false)
const aiPromptText = ref("")
const aiPromptX = ref(0)
const aiPromptY = ref(0)
const aiSelectionText = ref("")

const uploads = computed<TransferTask[]>(() =>
  props.sid ? store.listUploads(props.sid) : [],
)
const downloads = computed<TransferTask[]>(() =>
  props.sid ? store.listDownloads(props.sid) : [],
)

const activeUploadCount = computed(
  () =>
    uploads.value.filter((t) => t.status === "running" || t.status === "pending")
      .length,
)
const activeDownloadCount = computed(
  () =>
    downloads.value.filter(
      (t) => t.status === "running" || t.status === "pending",
    ).length,
)

const finishedUploadCount = computed(
  () =>
    uploads.value.filter(
      (t) => t.status === "done" || t.status === "error" || t.status === "cancelled",
    ).length,
)
const finishedDownloadCount = computed(
  () =>
    downloads.value.filter(
      (t) => t.status === "done" || t.status === "error" || t.status === "cancelled",
    ).length,
)

/* ---------- 结果 toast 聚合（批量传输防刷屏） ----------
 * 串行批量传输时若每个文件完成都弹 toast 会刷屏：同类结果在 400ms
 * 窗口内合并为一条计数提示；单文件仍显示原始文案。 */
const toastTimers = new Map<string, number>()
const toastCounts = new Map<string, number>()

function coalescedToast(key: string, single: () => void, multi: (n: number) => void) {
  toastCounts.set(key, (toastCounts.get(key) ?? 0) + 1)
  const prev = toastTimers.get(key)
  if (prev !== undefined) window.clearTimeout(prev)
  toastTimers.set(
    key,
    window.setTimeout(() => {
      toastTimers.delete(key)
      const n = toastCounts.get(key) ?? 0
      toastCounts.delete(key)
      if (n === 1) single()
      else if (n > 1) multi(n)
    }, 400),
  )
}

function clearFinishedUploads() {
  if (!props.sid) return
  store.clearFinishedUploads(props.sid)
}

function clearFinishedDownloads() {
  if (!props.sid) return
  store.clearFinishedDownloads(props.sid)
}

function startPathEdit() {
  if (!props.sid) return
  pathDraft.value = currentPath.value
  pathEditing.value = true
  void Promise.resolve().then(() => {
    pathInputRef.value?.focus()
    pathInputRef.value?.select()
  })
}

function cancelPathEdit() {
  pathEditing.value = false
  pathDraft.value = ""
}

function submitPathEdit() {
  if (!pathEditing.value) return
  const next = normalizePath(pathDraft.value || "/")
  pathEditing.value = false
  pathDraft.value = ""
  if (next === currentPath.value) return
  void load(next)
}

function onPathKeydown(e: KeyboardEvent) {
  if (e.key === "Enter") {
    e.preventDefault()
    submitPathEdit()
  } else if (e.key === "Escape") {
    e.preventDefault()
    cancelPathEdit()
  }
}

async function copyCurrentPath() {
  try {
    await navigator.clipboard.writeText(currentPath.value)
    message.success(t("sftp.message.copied"))
  } catch {
    message.error(t("sftp.message.copyFailed"))
  }
}

const drawerTitle = computed(() => {
  const host = props.hostName ?? "SFTP"
  const addr = props.hostAddr?.trim()
  return addr ? `${host} (${addr})` : host
})

/* ---------- 提权（root）/ 用户切换（sudo [-u 用户] 重建会话） ---------- */

/** 当前 SFTP 会话是否为提权会话；切换主机 tab 时随 sid 重置 */
const elevated = ref(false)
/** 会话当前身份（"root"=提权；其他=切换到的用户；null=登录用户） */
const elevatedUser = ref<string | null>(null)
const elevating = ref(false)
const sudoPasswordInput = ref("")
/** 切换用户弹窗的输入 */
const elevateUserInput = ref("")
const elevateUserPwdInput = ref("")
/** 手动指定 sftp-server 路径弹窗的输入 */
const sftpPathInput = ref("")

watch(
  () => props.sid,
  () => {
    elevated.value = false
    elevatedUser.value = null
  },
)

/** 堡垒机会话：提权/切换用户在服务端必被拒绝（sudo 够不到目标机），
 *  这里事前置灰按钮。标志由 load() 按 hostId 实时拉取主机记录——
 *  注意 bastion 是 Boolean 型 prop，父组件未传时 Vue 会转成 false 而非
 *  undefined，因此只认显式 true（独立窗口 URL 传入），其余一律拉取。 */
const bastionMode = ref(false)
const bastionCheckedFor = ref<number | null>(null)
async function ensureBastionFlag() {
  if (props.bastion === true) {
    bastionMode.value = true
    return
  }
  const id = props.hostId
  if (id == null) {
    bastionMode.value = false
    return
  }
  if (bastionCheckedFor.value === id) return
  bastionCheckedFor.value = id
  try {
    bastionMode.value = (await getHost(id)).bastion === true
  } catch {
    // 拉取失败不阻塞：交由服务端拦截兜底
  }
}

/** 会话当前身份名（用于徽标/提示文案） */
const elevatedUserName = computed(() => elevatedUser.value || "root")

/** 提权按钮 Tooltip：未提权说明用途，提权/切换后说明当前身份与还原入口 */
const elevatedTitle = computed(() =>
  elevated.value
    ? t("sftp.elevate.restoreTip", { user: elevatedUserName.value })
    : t("sftp.elevate.title"),
)

/** 徽标文案：提权显示 "sudo root"，切换用户显示 "用户 xxx" */
const elevatedBadgeLabel = computed(() =>
  elevated.value && elevatedUser.value !== "root"
    ? t("sftp.elevate.badgeUser", { user: elevatedUserName.value })
    : t("sftp.elevate.badge"),
)

const elevatedBadgeTip = computed(() =>
  elevated.value && elevatedUser.value !== "root"
    ? t("sftp.elevate.badgeTipUser", { user: elevatedUserName.value })
    : t("sftp.elevate.badgeTip"),
)

/** 提权（root）/ 切换用户（sudo -u）都是重建会话：成功后刷新列表。
 *  password 为 sudo 密码；sftpPath 手动指定远端 sftp-server 路径（跳过探测）。 */
async function setElevated(
  next: boolean,
  password?: string,
  user?: string,
  sftpPath?: string,
) {
  if (!props.sid || elevating.value) return
  if (props.hostId == null) {
    message.error(t("sftp.elevate.noHost"))
    return
  }
  elevating.value = true
  try {
    await elevateSftp({
      sid: props.sid,
      hostId: props.hostId,
      elevated: next,
      password,
      user,
      sftpServerPath: sftpPath,
    })
    elevated.value = next
    elevatedUser.value = next ? (user?.trim() || "root") : null
    if (next && elevatedUser.value !== "root") {
      message.success(t("sftp.elevate.onAsUser", { user: elevatedUser.value }))
    } else {
      message.success(next ? t("sftp.elevate.on") : t("sftp.elevate.off"))
    }
    await load()
  } catch (e) {
    const msg = (e as Error)?.message ?? String(e)
    if (/binary not found/i.test(msg)) {
      // 自动探测失败：非标准安装位置可手动填写路径重试
      void promptSftpServerPath(msg, { next, password, user })
    } else if (/ELEVATE_PASSWORD_REQUIRED|incorrect password|password is required/i.test(msg)) {
      askSudoPassword(next, msg, user)
    } else {
      message.error(t("sftp.elevate.failed", { error: msg }))
    }
  } finally {
    elevating.value = false
  }
}

function toggleElevate() {
  void setElevated(!elevated.value)
}

/** 提权（root）与切换用户为两个并列操作；提权态下也可直接切换到其他用户 */
const elevateMenuOptions = computed(() => [
  { key: "root", label: t("sftp.elevate.asRoot") },
  { key: "user", label: t("sftp.elevate.asUser") },
])

function onElevateMenuSelect(key: string | number) {
  if (key === "user") void promptElevateUser()
  else void setElevated(true)
}

/** 弹窗收集目标用户 + sudo 密码（密码可空，空则尝试 NOPASSWD） */
function promptElevateUser(): Promise<void> {
  elevateUserInput.value = ""
  elevateUserPwdInput.value = ""
  return new Promise((resolve) => {
    let settled = false
    const done = () => {
      if (settled) return
      settled = true
      resolve()
    }
    dialog.warning({
      title: t("sftp.elevate.userTitle"),
      content: () =>
        h("div", { class: "sudo-pwd-dialog" }, [
          h(NInput, {
            value: elevateUserInput.value,
            "onUpdate:value": (v: string) => (elevateUserInput.value = v),
            placeholder: t("sftp.elevate.userPlaceholder"),
            autofocus: true,
          }),
          h(NInput, {
            value: elevateUserPwdInput.value,
            "onUpdate:value": (v: string) => (elevateUserPwdInput.value = v),
            type: "password",
            showPasswordOn: "click",
            placeholder: t("sftp.elevate.userPasswordPlaceholder"),
            style: { marginTop: "8px" },
          }),
        ]),
      positiveText: t("common.confirm"),
      negativeText: t("common.cancel"),
      onPositiveClick: () => {
        const u = elevateUserInput.value.trim()
        if (!u) return false
        void setElevated(true, elevateUserPwdInput.value || undefined, u)
        done()
      },
      onNegativeClick: () => done(),
      onClose: () => done(),
    })
  })
}

/** 探测不到 sftp-server 时弹窗手动填写路径（非标准安装位置），确认后带路径重试 */
function promptSftpServerPath(
  errMsg: string,
  ctx: { next: boolean; password?: string; user?: string },
): Promise<void> {
  sftpPathInput.value = ""
  return new Promise((resolve) => {
    let settled = false
    const done = () => {
      if (settled) return
      settled = true
      resolve()
    }
    dialog.warning({
      title: t("sftp.elevate.pathTitle"),
      content: () =>
        h("div", { class: "sudo-pwd-dialog" }, [
          h(
            "p",
            {
              class: "sudo-pwd-err",
              style: {
                margin: "0 0 8px",
                fontSize: "calc(12px * var(--ashell-ui-font-scale, 1))",
                color: "var(--ashell-text-3, #999)",
                wordBreak: "break-all",
              },
            },
            errMsg,
          ),
          h(NInput, {
            value: sftpPathInput.value,
            "onUpdate:value": (v: string) => (sftpPathInput.value = v),
            placeholder: t("sftp.elevate.pathPlaceholder"),
            autofocus: true,
          }),
        ]),
      positiveText: t("common.confirm"),
      negativeText: t("common.cancel"),
      onPositiveClick: () => {
        const p = sftpPathInput.value.trim()
        if (!p) return false
        void setElevated(ctx.next, ctx.password, ctx.user, p)
        done()
      },
      onNegativeClick: () => done(),
      onClose: () => done(),
    })
  })
}

/** 弹窗收集 sudo 密码：确认 resolve 密码，取消/关闭 resolve null */
function promptSudoPassword(errMsg: string): Promise<string | null> {
  sudoPasswordInput.value = ""
  return new Promise((resolve) => {
    let settled = false
    const done = (v: string | null) => {
      if (settled) return
      settled = true
      resolve(v)
    }
    dialog.warning({
      title: t("sftp.elevate.passwordTitle"),
      content: () =>
        h("div", { class: "sudo-pwd-dialog" }, [
          h(
            "p",
            {
              class: "sudo-pwd-err",
              style: {
                margin: "0 0 8px",
                fontSize: "calc(12px * var(--ashell-ui-font-scale, 1))",
                color: "var(--ashell-text-3, #999)",
                wordBreak: "break-all",
              },
            },
            errMsg,
          ),
          h(NInput, {
            value: sudoPasswordInput.value,
            "onUpdate:value": (v: string) => (sudoPasswordInput.value = v),
            type: "password",
            showPasswordOn: "click",
            placeholder: t("sftp.elevate.passwordPlaceholder"),
            autofocus: true,
          }),
        ]),
      positiveText: t("common.confirm"),
      negativeText: t("common.cancel"),
      onPositiveClick: () => {
        if (!sudoPasswordInput.value) return false
        done(sudoPasswordInput.value)
      },
      onNegativeClick: () => done(null),
      onClose: () => done(null),
    })
  })
}

/** 提权 / 还原流程弹窗：收集 sudo 密码后带密码重试（保持原目标用户） */
async function askSudoPassword(next: boolean, errMsg: string, user?: string) {
  const pwd = await promptSudoPassword(errMsg)
  if (pwd) void setElevated(next, pwd, user)
}

/* ---------- data loading ---------- */

/** 目录加载失败的持久错误态：横幅 + 重试入口，错误不随 toast 消失 */
const loadError = ref<string | null>(null)

/** 拉取目录。history: push=常规导航（压后退栈、清前进栈）；
 *  back/forward=历史导航（对向栈承接当前位置）。 */
async function load(path?: string, history: "push" | "back" | "forward" = "push") {
  if (!props.sid) return
  void ensureBastionFlag()
  const sid = props.sid
  loading.value = true
  try {
    const target = path !== undefined ? normalizePath(path) : currentPath.value
    const resp = await listSftp(sid, target)
    // 排序状态跨目录保留（与受控前 NDataTable 内部排序行为一致）
    files.value = applySort(resp.files)
    const prev = currentPath.value
    currentPath.value = resp.path || target
    if (prev && prev !== currentPath.value) {
      if (history === "back") forwardStack.value.push(prev)
      else backStack.value.push(prev)
      if (history === "push") forwardStack.value = []
    }
    pushRecent(currentPath.value)
    clearRemoteSelection()
    cursorKey.value = null
    store.setPath(sid, currentPath.value)
    loadError.value = null
  } catch (e) {
    message.error(t("sftp.message.loadFailed", { error: (e as Error).message }))
    // 保留上次成功列表供继续查看，同时以横幅暴露错误（而非只弹一次 toast）
    loadError.value = (e as Error).message
  } finally {
    loading.value = false
  }
}

function refresh() {
  void load()
}

function goUp() {
  void load(parentPath(currentPath.value))
}

function enterDir(file: SftpFile) {
  if (file.file_type === "dir" || file.file_type === "symlink") {
    void load(file.full_path)
  }
}

/* ---------- 创建 / 重命名 / 删除 ---------- */

function openMkdir() {
  mkdirMode.value = "mkdir"
  mkdirOpen.value = true
}

function openTouch() {
  mkdirMode.value = "touch"
  mkdirOpen.value = true
}

async function onMkdirSubmit(name: string) {
  if (!props.sid) return
  const target = joinPath(currentPath.value, name)
  try {
    if (mkdirMode.value === "mkdir") {
      await mkdirApi(props.sid, target)
      message.success(t("sftp.message.folderCreated"))
    } else {
      await touchApi(props.sid, target)
      message.success(t("sftp.message.fileCreated"))
    }
    mkdirOpen.value = false
    await load()
  } catch (e) {
    message.error(t("sftp.message.createFailed", { error: (e as Error).message }))
  }
}

function openRename(file: SftpFile) {
  renameTarget.value = file
  renameOpen.value = true
}

async function onRenameSubmit(newName: string) {
  if (!props.sid || !renameTarget.value) return
  const oldPath = renameTarget.value.full_path
  const newPath = joinPath(parentPath(oldPath), newName)
  try {
    await renameApi(props.sid, oldPath, newPath)
    message.success(t("sftp.message.renameSuccess"))
    renameOpen.value = false
    renameTarget.value = null
    await load()
  } catch (e) {
    message.error(t("sftp.message.renameFailed", { error: (e as Error).message }))
  }
}

/** 逐条删除（目录 removeDir / 文件 removeFile），汇总成功/失败后刷新。
 *  单条失败沿用具体错误文案；多条时部分成功给 warning 汇总。 */
async function removeEntries(targets: SftpFile[]) {
  if (!props.sid || targets.length === 0) return
  const sid = props.sid
  let ok = 0
  let fail = 0
  let firstError = ""
  for (const f of targets) {
    try {
      if (f.file_type === "dir") {
        await removeDir(sid, f.full_path)
      } else {
        await removeFile(sid, f.full_path)
      }
      ok++
    } catch (e) {
      fail++
      if (!firstError) firstError = (e as Error).message
    }
  }
  if (fail === 0) {
    message.success(t("sftp.message.deleted"))
  } else if (targets.length === 1) {
    message.error(t("sftp.message.deleteFailed", { error: firstError }))
  } else {
    message.warning(t("sftp.message.deletePartial", { ok, fail }))
  }
  await load()
}

function confirmRemove(file: SftpFile) {
  // 右键行在选择集内：作用于整个选择集（批量）；否则删除右键的单个条目
  const targets = isRemoteSelected(file) ? remoteSelectedFiles.value : [file]
  const content =
    targets.length > 1
      ? t("sftp.dialog.deleteConfirmMulti", { count: targets.length })
      : t("sftp.dialog.deleteConfirm", {
          type:
            file.file_type === "dir"
              ? t("sftp.dialog.typeFolder")
              : t("sftp.dialog.typeFile"),
          name: file.file_name,
        })
  dialog.warning({
    title: t("sftp.dialog.deleteTitle"),
    content,
    positiveText: t("common.delete"),
    negativeText: t("common.cancel"),
    onPositiveClick: () => {
      void removeEntries(targets)
    },
  })
}

/* ---------- 远程内部复制 / 剪切（移动）/ 粘贴 ---------- */

/** 写入内部剪贴板并提示（右键菜单与 Ctrl+C/X 共用） */
function clipboardCopyOf(op: "copy" | "cut", items: SftpFile[]) {
  if (items.length === 0) return
  remoteClipboard.value = { op, files: [...items] }
  message.info(
    op === "copy"
      ? t("sftp.message.copiedToClipboard", { count: items.length })
      : t("sftp.message.cutToClipboard", { count: items.length }),
  )
}

/** 复制/剪切到内部剪贴板：作用于右键行所在的选择集（批量） */
function setRemoteClipboard(op: "copy" | "cut") {
  const target = ctxMenuTarget.value
  if (!target) return
  clipboardCopyOf(op, isRemoteSelected(target) ? remoteSelectedFiles.value : [target])
}

function isCutRow(row: SftpFile): boolean {
  const clip = remoteClipboard.value
  return (
    clip?.op === "cut" && clip.files.some((f) => f.full_path === row.full_path)
  )
}

/** 粘贴到当前目录：copy = 递归复制；cut = 跨目录 move（同文件系统瞬时）。
 *  目标存在同名时弹一次覆盖确认；逐条执行、部分失败给汇总。 */
async function pasteRemote() {
  const clip = remoteClipboard.value
  const sid = props.sid
  if (!clip || !sid || clip.files.length === 0) return
  const dstDir = currentPath.value

  const run = async () => {
    let ok = 0
    let fail = 0
    let firstError = ""
    for (const f of clip.files) {
      try {
        if (clip.op === "copy") {
          await duplicateApi(sid, f.full_path, dstDir)
        } else {
          await moveApi(sid, f.full_path, joinPath(dstDir, f.file_name))
        }
        ok++
      } catch (e) {
        fail++
        if (!firstError) firstError = (e as Error).message
      }
    }
    if (fail === 0) {
      message.success(t("sftp.message.pasted"))
    } else if (clip.files.length === 1) {
      message.error(t("sftp.message.pasteFailed", { error: firstError }))
    } else {
      message.warning(t("sftp.message.pastePartial", { ok, fail }))
    }
    if (clip.op === "cut") remoteClipboard.value = null
    clearRemoteSelection()
    await load()
  }

  // 同名冲突：一次确认（cut 覆盖文件 OK；目标为非空目录会由服务器报错并入汇总）
  const names = new Set(clip.files.map((f) => f.file_name))
  const conflicts = displayFiles.value.filter((f) => names.has(f.file_name))
  if (conflicts.length > 0) {
    dialog.warning({
      title: t("sftp.dialog.pasteOverwriteTitle"),
      content:
        conflicts.length === 1
          ? t("sftp.dialog.pasteOverwrite", { name: conflicts[0]!.file_name })
          : t("sftp.dialog.pasteOverwriteMulti", { count: conflicts.length }),
      positiveText: t("common.confirm"),
      negativeText: t("common.cancel"),
      onPositiveClick: () => {
        void run()
      },
    })
  } else {
    void run()
  }
}

/* ---------- Ctrl/Cmd + A 全选 / Esc 清空选择（最近交互面板） ---------- */

/** 有弹窗 / 菜单 / 路径编辑等浮层打开：Esc 留给它们原生处理（关闭） */
function overlayOpen(): boolean {
  return (
    ctxMenuVisible.value ||
    mkdirOpen.value ||
    renameOpen.value ||
    editorOpen.value ||
    previewOpen.value ||
    uploadModalOpen.value ||
    downloadModalOpen.value ||
    aiPromptVisible.value ||
    pathEditing.value ||
    propsOpen.value ||
    (localPaneRef.value?.hasOverlay?.() ?? false)
  )
}

/** 光标行在 displayFiles 中的下标；-1 表示无光标 */
function remoteCursorIndex(): number {
  if (!cursorKey.value) return -1
  return displayFiles.value.findIndex((f) => f.full_path === cursorKey.value)
}

function scrollRowIntoView(path: string) {
  const el = panelRef.value?.querySelector(`[data-path="${CSS.escape(path)}"]`)
  el?.scrollIntoView({ block: "nearest" })
}

/** ↑/↓ 移动光标并独占选中该行 */
function moveCursor(delta: number) {
  const list = displayFiles.value
  if (list.length === 0) {
    cursorKey.value = null
    return
  }
  let i = remoteCursorIndex()
  if (i < 0) i = delta > 0 ? -1 : list.length
  i = Math.min(list.length - 1, Math.max(0, i + delta))
  const row = list[i]
  if (!row) return
  cursorKey.value = row.full_path
  selectRemoteExclusive(row)
  scrollRowIntoView(row.full_path)
}

/** 键盘操作的目标行：光标行优先，退化为唯一选中行 */
function cursorRow(): SftpFile | null {
  const i = remoteCursorIndex()
  if (i >= 0) return displayFiles.value[i] ?? null
  const sel = remoteSelectedFiles.value
  return sel.length === 1 ? (sel[0] ?? null) : null
}

/** Enter 激活行：目录/链接进入，文件按可预览性分流（与双击语义一致） */
function activateRow(file: SftpFile) {
  if (file.file_type === "dir" || file.file_type === "symlink") {
    enterDir(file)
  } else if (file.file_type === "file") {
    if (isPreviewable(file.file_name)) {
      openPreview(file)
    } else {
      void onDownload(file)
    }
  }
}

function onGlobalKeydown(e: KeyboardEvent) {
  if (!props.open || !props.sid) return
  const el = e.target as HTMLElement | null
  // 输入框 / 终端（xterm 焦点是 textarea）/ CodeMirror 保留原生行为
  const inEditable = !!(
    el &&
    (el.tagName === "INPUT" ||
      el.tagName === "TEXTAREA" ||
      el.isContentEditable)
  )

  if (e.key === "Escape") {
    if (overlayOpen()) return
    // 分层清除：先清目录过滤，再清选择集
    if (filterText.value) {
      filterText.value = ""
      e.preventDefault()
      return
    }
    if (activePane.value === "remote") {
      clearRemoteSelection()
      cursorKey.value = null
    } else {
      localPaneRef.value?.clearSelection()
    }
    return
  }

  if (inEditable) return

  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "a" && !e.shiftKey) {
    e.preventDefault()
    if (activePane.value === "remote") selectRemoteAll()
    else localPaneRef.value?.selectAll()
    return
  }

  // Ctrl/Cmd + C/X/V 接入远程内部剪贴板（仅远程面板）
  if (
    (e.metaKey || e.ctrlKey) &&
    !e.shiftKey &&
    activePane.value === "remote"
  ) {
    const k = e.key.toLowerCase()
    if (k === "c" || k === "x" || k === "v") {
      e.preventDefault()
      if (k === "v") void pasteRemote()
      else clipboardCopyOf(k === "c" ? "copy" : "cut", remoteSelectedFiles.value)
      return
    }
  }

  // 单键导航/操作仅在远程面板且无浮层时接管
  if (activePane.value !== "remote" || overlayOpen()) return

  switch (e.key) {
    case "ArrowDown":
    case "ArrowUp":
      e.preventDefault()
      moveCursor(e.key === "ArrowDown" ? 1 : -1)
      return
    case "Enter": {
      const row = cursorRow()
      if (row) {
        e.preventDefault()
        activateRow(row)
      }
      return
    }
    case "Backspace":
      e.preventDefault()
      goUp()
      return
    case "Delete": {
      const row = cursorRow()
      if (row) {
        e.preventDefault()
        confirmRemove(row)
      }
      return
    }
    case "F2": {
      const row = cursorRow()
      if (row) {
        e.preventDefault()
        openRename(row)
      }
      return
    }
    case " ": {
      const row = cursorRow()
      if (row && row.file_type === "file" && isPreviewable(row.file_name)) {
        e.preventDefault()
        openPreview(row)
      }
      return
    }
  }
}

onMounted(() => {
  window.addEventListener("keydown", onGlobalKeydown)
})
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onGlobalKeydown)
})

/* ---------- 在线编辑 ---------- */

function openEditor(file: SftpFile) {
  editorFile.value = file
  editorOpen.value = true
}

function openPreview(file: SftpFile) {
  previewFile.value = file
  previewOpen.value = true
}

function onEditorSaved() {
  void load()
}

/* ---------- 下载 ---------- */

function genId(): string {
  return `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`
}

/** 传输任务统一规格 */
interface TransferTaskSpec {
  kind: "upload" | "download"
  sid: string
  /** 任务列表展示名（下载=远端来源路径，上传=远端目标路径） */
  filename: string
  /** 列表展示用远端目录（原逻辑各通道各自指定） */
  remoteDir?: string
  total: number
  /** Rust 进程内直传：无浏览器字节流，进度按 taskId 轮询后端计数器 */
  poll?: boolean
  /** 传输体。signal 用于取消；onProgress 接浏览器流式进度；返回实际字节数（可选） */
  transfer: (ctx: {
    taskId: string
    signal: AbortSignal
    onProgress: (loaded: number, total: number) => void
  }) => Promise<number | void>
  /** 成功聚合 toast（单文件通道；目录树批量通道不弹逐文件 toast） */
  okToast?: {
    group: string
    text: () => string
    textMulti: (n: number) => string
  }
  /** 失败聚合 toast（单文件通道；文案按 kind 取统一 i18n 键） */
  failToast?: boolean
  /** 成功后附加动作（刷新列表等；在状态置 done 后执行） */
  onDone?: () => void | Promise<void>
  /** 单次尝试结束（批量通道借此维护 ok/fail 计数；error 与 cancelled 都计入失败） */
  onSettled?: (status: "done" | "error" | "cancelled") => void
  /** 重试前回调（批量通道冲回失败计数） */
  onRetry?: () => void
}

/** 传输任务统一工厂：任务登记 + 进度态 + 取消/失败重试接线。
 *  六条传输通道（浏览器下载 / 双栏直落本地 / 目录树下载 / 单文件上传 /
 *  本地直传 / 目录树上传）此前各自复制一份
 *  「genId + AbortController + run/retry 闭包 + 状态冲回」样板，收敛于此：
 *  重试复用同一任务对象并换新 controller，传输体只描述"怎么传"。 */
function runTransferTask(spec: TransferTaskSpec): Promise<void> {
  const sid = spec.sid
  const taskId = genId()
  let ctrl = new AbortController()
  const update = spec.kind === "upload" ? store.updateUpload : store.updateDownload
  const add = spec.kind === "upload" ? store.addUpload : store.addDownload
  const failGroup = spec.kind === "download" ? "download-err" : "upload-err"
  const failText = (error: string) =>
    spec.kind === "download"
      ? t("sftp.message.downloadFailed", { error })
      : t("sftp.message.uploadFailed", { error })
  const failTextMulti = (n: number) =>
    spec.kind === "download"
      ? t("sftp.message.downloadFailedMulti", { count: n })
      : t("sftp.message.uploadFailedMulti", { count: n })

  const run = async (): Promise<void> => {
    update(sid, taskId, {
      loaded: 0,
      total: spec.total,
      status: "running",
      error: undefined,
      controller: ctrl,
    })
    const stopPolling = spec.poll
      ? pollDirectTransferProgress(spec.kind, sid, taskId, spec.total)
      : () => {}
    let status: "done" | "error" | "cancelled" = "done"
    try {
      const bytes = await spec.transfer({
        taskId,
        signal: ctrl.signal,
        onProgress: (loaded, total) => {
          update(sid, taskId, { loaded, total: total > 0 ? total : loaded })
        },
      })
      const doneBytes = typeof bytes === "number" ? bytes : spec.total
      const finalTotal = doneBytes > 0 ? doneBytes : spec.total
      update(sid, taskId, { loaded: finalTotal, total: finalTotal, status: "done" })
      if (spec.okToast) {
        const ok = spec.okToast
        coalescedToast(
          ok.group,
          () => message.success(ok.text()),
          (n) => message.success(ok.textMulti(n)),
        )
      }
      await spec.onDone?.()
    } catch (e) {
      if (isAbortError(e)) {
        status = "cancelled"
        update(sid, taskId, { status: "cancelled" })
      } else {
        status = "error"
        const err = e as Error
        update(sid, taskId, { status: "error", error: err.message })
        if (spec.failToast) {
          coalescedToast(
            failGroup,
            () => message.error(failText(err.message)),
            (n) => message.warning(failTextMulti(n)),
          )
        }
      }
    } finally {
      stopPolling()
      spec.onSettled?.(status)
    }
  }
  add(sid, {
    id: taskId,
    sid,
    filename: spec.filename,
    remoteDir: spec.remoteDir,
    total: spec.total,
    loaded: 0,
    status: "running",
    controller: ctrl,
    startedAt: Date.now(),
    retry: () => {
      ctrl = new AbortController()
      spec.onRetry?.()
      void run()
    },
  })
  return run()
}

/** 经 webview 下载单个文件到本机（下载任务 + 进度 + 取消 + 失败重试）。
 *  任务登记/重试接线由 runTransferTask 统一处理。 */
async function downloadViaBrowser(file: SftpFile) {
  if (!props.sid) return
  const sid = props.sid
  // 保存对话框建议名在传输完成后才确定；toast 文案在 onProgress 之后触发，回读即可
  let savedName = file.file_name
  await runTransferTask({
    kind: "download",
    sid,
    filename: file.full_path,
    total: file.size_bytes ?? 0,
    transfer: async ({ signal, onProgress }) => {
      const { blob, suggestedFilename } = await downloadStream(sid, file.full_path, {
        signal,
        onProgress,
      })
      savedName = suggestedFilename || file.file_name
      const url = URL.createObjectURL(blob)
      const a = document.createElement("a")
      a.href = url
      a.download = savedName
      document.body.appendChild(a)
      a.click()
      document.body.removeChild(a)
      URL.revokeObjectURL(url)
      return blob.size
    },
    okToast: {
      group: "download-ok",
      text: () => t("sftp.message.downloaded", { name: savedName }),
      textMulti: (n) => t("sftp.message.downloadedMulti", { count: n }),
    },
    failToast: true,
  })
}

function confirmDownload(content: string): Promise<boolean> {
  return new Promise<boolean>((resolve) => {
    dialog.info({
      title: t("sftp.dialog.downloadTitle"),
      content,
      positiveText: t("common.download"),
      negativeText: t("common.cancel"),
      onPositiveClick: () => resolve(true),
      onNegativeClick: () => resolve(false),
      onClose: () => resolve(false),
      onMaskClick: () => resolve(false),
    })
  })
}

/** 双栏直落本地目录前检查同名：基于本地栏已加载列表（与上传侧同一模式），
 *  有冲突弹一次覆盖确认（批量只问一次，列出冲突名） */
async function confirmDownloadOverwrite(items: SftpFile[]): Promise<boolean> {
  if (items.length === 0) return true
  const localFiles = localPaneRef.value?.getLocalFiles() ?? []
  const names = new Set(items.map((f) => f.file_name.toLowerCase()))
  const conflicts = localFiles
    .filter((f) => names.has(f.file_name.toLowerCase()))
    .map((f) => f.file_name)
  if (conflicts.length === 0) return true
  const content =
    conflicts.length === 1 && items.length === 1
      ? t("sftp.dialog.overwriteConfirm", { name: conflicts[0]! })
      : `${conflicts.slice(0, 5).join(", ")}${
          conflicts.length > 5 ? ` …(+${conflicts.length - 5})` : ""
        }`
  return await new Promise<boolean>((resolve) => {
    dialog.warning({
      title: t("sftp.dialog.overwriteTitle"),
      content,
      positiveText: t("common.overwrite"),
      negativeText: t("common.cancel"),
      onPositiveClick: () => resolve(true),
      onNegativeClick: () => resolve(false),
      onClose: () => resolve(false),
      onMaskClick: () => resolve(false),
    })
  })
}

/* ---------- 上传同名覆盖确认（三条上传通道共用） ---------- */

/** 基于远程当前目录列表找同名冲突，返回冲突名 */
function findUploadConflicts(names: string[]): string[] {
  if (names.length === 0) return []
  const set = new Set(names.map((n) => n.toLowerCase()))
  return files.value
    .filter((f) => set.has(f.file_name.toLowerCase()))
    .map((f) => f.file_name)
}

/** 批量预检：一次列出全部同名冲突，整批覆盖或取消（传输开始前问完，
 *  不在传输中途逐个弹窗打断） */
function confirmUploadOverwriteBatch(conflicts: string[]): Promise<boolean> {
  if (conflicts.length === 0) return Promise.resolve(true)
  const content = `${conflicts.slice(0, 5).join(", ")}${
    conflicts.length > 5 ? ` …(+${conflicts.length - 5})` : ""
  }`
  return new Promise<boolean>((resolve) => {
    dialog.warning({
      title:
        conflicts.length > 1
          ? t("sftp.dialog.overwriteBatchTitle", { count: conflicts.length })
          : t("sftp.dialog.overwriteTitle"),
      content,
      positiveText: t("common.overwrite"),
      negativeText: t("common.cancel"),
      onPositiveClick: () => resolve(true),
      onNegativeClick: () => resolve(false),
      onClose: () => resolve(false),
      onMaskClick: () => resolve(false),
    })
  })
}

type OverwriteDecision = "overwrite" | "cancel"

/** 队列式确认：NUpload 对多选文件逐个触发 customRequest，无法整批预检；
 *  把同一批到达的冲突收敛成一次弹窗，选择应用到全部排队项。 */
let overwriteAskQueue: Array<{
  name: string
  resolve: (d: OverwriteDecision) => void
}> = []
let overwriteAskTimer: number | null = null

function askOverwriteQueued(name: string): Promise<OverwriteDecision> {
  return new Promise((resolve) => {
    overwriteAskQueue.push({ name, resolve })
    if (overwriteAskTimer !== null) return
    // 延迟到同一 tick 的整批入队后再一次问完（NUpload 逐文件触发 customRequest，
    // 多个同名冲突只弹一次窗）
    overwriteAskTimer = window.setTimeout(flushOverwriteAsk, 0)
  })
}

function flushOverwriteAsk() {
  overwriteAskTimer = null
  if (overwriteAskQueue.length === 0) return
  const batch = overwriteAskQueue
  overwriteAskQueue = []
  const names = batch.map((b) => b.name)
  const content =
    names.length === 1
      ? t("sftp.dialog.overwriteConfirm", { name: names[0]! })
      : `${names.slice(0, 5).join(", ")}${
          names.length > 5 ? ` …(+${names.length - 5})` : ""
        }`
  const finish = (d: OverwriteDecision) => {
    for (const b of batch) b.resolve(d)
    // 弹窗期间可能又有新冲突入队，继续处理
    if (overwriteAskQueue.length > 0) {
      overwriteAskTimer = window.setTimeout(flushOverwriteAsk, 0)
    }
  }
  dialog.warning({
    title:
      names.length > 1
        ? t("sftp.dialog.overwriteBatchTitle", { count: names.length })
        : t("sftp.dialog.overwriteTitle"),
    content,
    positiveText: t("common.overwrite"),
    negativeText: t("common.cancel"),
    onPositiveClick: () => finish("overwrite"),
    onNegativeClick: () => finish("cancel"),
    onClose: () => finish("cancel"),
    onMaskClick: () => finish("cancel"),
  })
}

async function onDownload(file: SftpFile) {
  if (!props.sid) return
  if (file.file_type !== "file") {
    message.warning(t("sftp.message.downloadOnlyFile"))
    return
  }
  // 双栏模式：直接落盘到本地栏当前目录，不弹另存为对话框（同名先确认）
  if (dualPane.value && localDir.value) {
    if (await confirmDownloadOverwrite([file])) {
      await downloadToLocalDir(file)
    }
    return
  }
  const confirmed = await confirmDownload(
    t("sftp.dialog.downloadConfirm", { name: file.file_name }),
  )
  if (!confirmed) return
  await downloadViaBrowser(file)
}

/** 批量下载（单栏：一次确认后逐个经浏览器下载）。
 *  双栏批量（含目录）走 downloadEntries。 */
async function onDownloadMulti(files: SftpFile[]) {
  if (!props.sid || files.length === 0) return
  const confirmed = await confirmDownload(
    t("sftp.dialog.downloadConfirmMulti", { count: files.length }),
  )
  if (!confirmed) return
  for (const f of files) {
    await downloadViaBrowser(f)
  }
}

/** 双栏模式：远端文件直落本地栏当前目录（Rust 进程内流式写盘，含失败重试） */
async function downloadToLocalDir(file: SftpFile) {
  if (!props.sid) return
  const targetDir = localDir.value
  if (!targetDir) return
  const sid = props.sid
  await runTransferTask({
    kind: "download",
    sid,
    filename: file.full_path,
    remoteDir: currentPath.value,
    total: file.size_bytes ?? 0,
    poll: true,
    transfer: async ({ signal, taskId }) => {
      const { bytes } = await downloadToLocal(sid, file.full_path, targetDir, {
        signal,
        taskId,
      })
      return bytes
    },
    okToast: {
      group: "downloadto-ok",
      text: () => t("sftp.message.downloadedTo", { dir: targetDir }),
      textMulti: (n) => t("sftp.message.downloadedToMulti", { count: n }),
    },
    failToast: true,
    onDone: () => localPaneRef.value?.refresh(),
  })
}

/** 递归收集远程目录树为文件清单（rel 相对顶层目录）。
 *  不跟随符号链接，深度上限防御异常深/自引用结构。 */
async function walkRemoteDir(
  remoteDir: string,
  prefix: string,
  list: Array<{ rel: string; file: SftpFile }>,
  depth = 0,
): Promise<void> {
  if (!props.sid) return
  if (depth > 32) return
  const resp = await listSftp(props.sid, remoteDir)
  for (const f of resp.files) {
    if (f.file_type === "symlink") continue
    const rel = prefix ? `${prefix}/${f.file_name}` : f.file_name
    if (f.file_type === "dir") {
      await walkRemoteDir(f.full_path, rel, list, depth + 1)
    } else {
      list.push({ rel, file: f })
    }
  }
}

/** 远程目录整树下载到本地栏当前目录（Rust 直传，逐文件落
 *  <本地当前目录>/<顶层目录名>/<相对路径>；目标子目录链由后端
 *  download_to_local 的 create_dir_all 自动创建，空目录不会被创建）。
 *  每个文件独立任务（含失败重试闭包），顶层同名确认由调用方处理。 */
async function downloadRemoteDirTree(dirRow: SftpFile) {
  if (!props.sid || dirRow.file_type !== "dir" || !localDir.value) return
  const sid = props.sid
  const topName = dirRow.file_name
  const dirBase = localDir.value
  const list: Array<{ rel: string; file: SftpFile }> = []
  try {
    await walkRemoteDir(dirRow.full_path, "", list)
  } catch (e) {
    message.error(t("sftp.message.loadFailed", { error: (e as Error).message }))
    return
  }
  let okCount = 0
  let failCount = 0

  /** 单个文件的下载任务（retry 复用同一任务对象，冲回失败计数） */
  function runEntry(ent: { rel: string; file: SftpFile }): Promise<void> {
    const relDir = ent.rel.includes("/")
      ? ent.rel.slice(0, ent.rel.lastIndexOf("/"))
      : ""
    const targetDir = `${dirBase}/${topName}${relDir ? `/${relDir}` : ""}`
    return runTransferTask({
      kind: "download",
      sid,
      filename: ent.file.full_path,
      remoteDir: dirRow.full_path,
      total: ent.file.size_bytes ?? 0,
      poll: true,
      transfer: async ({ signal, taskId }) =>
        (
          await downloadToLocal(sid, ent.file.full_path, targetDir, {
            signal,
            taskId,
          })
        ).bytes,
      onSettled: (status) => {
        if (status === "done") okCount++
        else failCount++
      },
      onRetry: () => {
        failCount--
      },
    })
  }

  for (const ent of list) {
    await runEntry(ent)
  }
  if (failCount === 0) {
    message.success(t("sftp.message.dirDownloadDone", { count: okCount }))
  } else {
    message.warning(t("sftp.message.dirDownloadPartial", { ok: okCount, fail: failCount }))
  }
  localPaneRef.value?.refresh()
}

/** 双栏下载分流：文件直落本地栏目录 + 目录整树递归（同名一次确认，
 *  文件名与目录顶层名一起列出） */
async function downloadEntries(items: SftpFile[]) {
  if (!props.sid || items.length === 0 || !localDir.value) return
  if (!(await confirmDownloadOverwrite(items))) return
  const files = items.filter((f) => f.file_type === "file")
  const dirs = items.filter((f) => f.file_type === "dir")
  for (const f of files) {
    await downloadToLocalDir(f)
  }
  for (const d of dirs) {
    await downloadRemoteDirTree(d)
  }
}

/** 双栏模式：本地栏条目上传远程当前目录--文件批量直传（Rust 进程内
 *  流式中转），目录递归上传（onLocalDirUpload，顶层同名确认各自弹窗） */
async function onLocalUpload(sel: SftpFile[]) {
  if (!props.sid || sel.length === 0) return
  const sid = props.sid
  const upFiles = sel.filter((f) => f.file_type === "file")
  const upDirs = sel.filter((f) => f.file_type === "dir")

  // 文件同名覆盖确认：只问一次，列出冲突名
  if (upFiles.length > 0) {
    const conflicts = findUploadConflicts(upFiles.map((f) => f.file_name))
    if (!(await confirmUploadOverwriteBatch(conflicts))) return
  }

  // 单个本地文件的直传任务（retry 复用同一任务对象）
  function runFileUpload(f: SftpFile): Promise<void> {
    const remotePath = joinPath(currentPath.value, f.file_name)
    return runTransferTask({
      kind: "upload",
      sid,
      filename: remotePath,
      remoteDir: currentPath.value,
      total: f.size_bytes ?? 0,
      poll: true,
      transfer: async ({ signal, taskId }) => {
        await uploadLocalToRemote(sid, f.full_path, remotePath, {
          signal,
          taskId,
        })
      },
      failToast: true,
    })
  }

  for (const f of upFiles) {
    await runFileUpload(f)
  }
  for (const d of upDirs) {
    await onLocalDirUpload(d)
  }
  await load()
}

/** 递归收集本地目录树：dirs 为相对路径目录集，list 为文件清单
 *  （rel 相对顶层目录）。不跟随符号链接，深度上限防御自引用环。 */
async function walkLocalDir(
  localDir: string,
  prefix: string,
  dirs: Set<string>,
  list: Array<{ rel: string; path: string; size: number }>,
  depth = 0,
): Promise<void> {
  if (depth > 32) return
  const resp = await listLocalFs(localDir)
  for (const f of resp.files) {
    if (f.file_type === "symlink") continue
    const rel = prefix ? `${prefix}/${f.file_name}` : f.file_name
    if (f.file_type === "dir") {
      dirs.add(rel)
      await walkLocalDir(f.full_path, rel, dirs, list, depth + 1)
    } else {
      list.push({ rel, path: f.full_path, size: f.size_bytes ?? 0 })
    }
  }
}

/** 本地栏右键"上传此目录"：把本地目录树整体上传到远程当前目录
 *  （复用 Rust 进程内直传、上传任务列表与进度轮询） */
async function onLocalDirUpload(dirRow: SftpFile) {
  if (!props.sid || dirRow.file_type !== "dir") return
  const topName = dirRow.file_name

  // 顶层同名确认（与"上传文件夹"按钮一致）
  const exists = files.value.some(
    (f) => f.file_name.toLowerCase() === topName.toLowerCase(),
  )
  if (exists) {
    const ok = await new Promise<boolean>((resolve) => {
      dialog.warning({
        title: t("sftp.dialog.uploadOverwriteTitle"),
        content: t("sftp.dialog.uploadOverwriteConfirm", { name: topName }),
        positiveText: t("common.overwrite"),
        negativeText: t("common.cancel"),
        onPositiveClick: () => resolve(true),
        onNegativeClick: () => resolve(false),
        onClose: () => resolve(false),
        onMaskClick: () => resolve(false),
      })
    })
    if (!ok) return
  }

  await uploadLocalDirTree(dirRow.full_path, topName)
}

/** 目录树上传核心（顶层同名确认由调用方完成）：收集目录树 → 预建目录 →
 *  逐文件 Rust 进程内直传（任务 + 轮询进度）。OS 拖入目录与本地栏右键
 *  "上传此目录"共用。 */
async function uploadLocalDirTree(dirPath: string, topName: string) {
  if (!props.sid) return
  const sid = props.sid
  const baseDir = currentPath.value

  // 收集目录树（loopback 本地盘遍历）
  const dirs = new Set<string>()
  const list: Array<{ rel: string; path: string; size: number }> = []
  try {
    await walkLocalDir(dirPath, "", dirs, list)
  } catch (e) {
    message.error(t("sftp.localPane.loadFailed", { error: (e as Error).message }))
    return
  }

  // 预建目录：顶层 + 子目录按层级排序；已存在导致的失败忽略（覆盖场景下属预期）
  const allDirs = [topName, ...dirs].sort((a, b) => {
    const da = a.split("/").length
    const db = b.split("/").length
    if (da !== db) return da - db
    return a.localeCompare(b)
  })
  for (const rel of allDirs) {
    try {
      await mkdirApi(sid, joinPath(baseDir, rel))
    } catch {
      // ignore：目录已存在等，继续传文件
    }
  }

  // 串行直传 + 任务/进度（每个文件独立任务，含失败重试闭包）
  let okCount = 0
  let failCount = 0

  function runDirEntry(ent: { rel: string; path: string; size: number }): Promise<void> {
    const remotePath = joinPath(baseDir, `${topName}/${ent.rel}`)
    return runTransferTask({
      kind: "upload",
      sid,
      filename: remotePath,
      remoteDir: parentPath(remotePath),
      total: ent.size,
      poll: true,
      transfer: async ({ signal, taskId }) => {
        await uploadLocalToRemote(sid, ent.path, remotePath, {
          signal,
          taskId,
        })
      },
      onSettled: (status) => {
        if (status === "done") okCount++
        else failCount++
      },
      onRetry: () => {
        failCount--
      },
    })
  }

  for (const ent of list) {
    await runDirEntry(ent)
  }
  if (failCount === 0) {
    message.success(t("sftp.message.dirUploadDone", { count: okCount }))
  } else {
    message.warning(t("sftp.message.dirUploadPartial", { ok: okCount, fail: failCount }))
  }
  await load()
}

/** Rust 进程内直传（本地<->远端）没有浏览器字节流，进度靠轮询后端
 *  计数器（按 task_id 记账）。返回停止函数，在传输的 finally 里调用。 */
function pollDirectTransferProgress(
  kind: "upload" | "download",
  sid: string,
  taskId: string,
  total: number,
): () => void {
  const timer = window.setInterval(() => {
    void transferProgress([taskId])
      .then((map) => {
        const bytes = map[taskId]
        if (typeof bytes !== "number") return
        const patch = { loaded: bytes, total: total > 0 ? total : bytes }
        if (kind === "upload") store.updateUpload(sid, taskId, patch)
        else store.updateDownload(sid, taskId, patch)
      })
      .catch(() => {
        // 轮询失败不影响传输本身
      })
  }, 300)
  return () => window.clearInterval(timer)
}

function cancelDownload(id: string) {
  if (!props.sid) return
  const t = store.listDownloads(props.sid).find((x) => x.id === id)
  if (!t) return
  t.controller?.abort()
  store.updateDownload(props.sid, id, { status: "cancelled" })
}

/** 任务列表"重试"：执行创建任务时注入的闭包（复用同一任务对象重跑） */
function retryDownload(id: string) {
  if (!props.sid) return
  store
    .listDownloads(props.sid)
    .find((x) => x.id === id)
    ?.retry?.()
}

/* ---------- 上传 ---------- */

/** 上传单个文件到当前目录（含同名覆盖确认、任务进度条、取消、失败重试）。
 *  按钮上传与 OS 拖放共用此通道。返回是否实际完成上传。 */
/** 单文件上传。overwritePrecheckDone=true 表示调用方已做过整批同名确认
 *  （OS 拖放路径），跳过逐文件询问；按钮上传走 askOverwriteQueued 批量收敛。 */
async function uploadOneFile(file: File, overwritePrecheckDone = false): Promise<boolean> {
  if (!props.sid) return false
  const sid = props.sid
  // 同名覆盖确认（与 demo 保持一致：基于当前目录已加载的文件列表判定）
  const exists = files.value.some(
    (f) => f.file_name.toLowerCase() === file.name.toLowerCase(),
  )
  if (exists && !overwritePrecheckDone) {
    const d = await askOverwriteQueued(file.name)
    if (d === "cancel") return false
  }
  const remotePath = joinPath(currentPath.value, file.name)
  let okFlag = false
  await runTransferTask({
    kind: "upload",
    sid,
    filename: remotePath,
    remoteDir: currentPath.value,
    total: file.size,
    transfer: ({ signal, onProgress }) =>
      uploadStream({
        sid,
        filename: remotePath,
        file,
        signal,
        onProgress,
      }),
    okToast: {
      group: "upload-ok",
      text: () => t("sftp.message.uploaded", { name: file.name }),
      textMulti: (n) => t("sftp.message.uploadedMulti", { count: n }),
    },
    failToast: true,
    onDone: async () => {
      await load()
      okFlag = true
    },
  })
  return okFlag
}

async function customUpload(opts: UploadCustomRequestOptions) {
  const file = opts.file.file
  if (!file) {
    opts.onError()
    return
  }
  const done = await uploadOneFile(file)
  if (done) {
    opts.onFinish()
  } else {
    opts.onError()
  }
}

function cancelUpload(id: string) {
  if (!props.sid) return
  const t = store.listUploads(props.sid).find((x) => x.id === id)
  if (!t) return
  t.controller?.abort()
  store.updateUpload(props.sid, id, { status: "cancelled" })
}

function retryUpload(id: string) {
  if (!props.sid) return
  store
    .listUploads(props.sid)
    .find((x) => x.id === id)
    ?.retry?.()
}

/* ---------- 上传目录（webkitdirectory） ---------- */

const folderInputRef = ref<HTMLInputElement | null>(null)

function triggerUploadFolder() {
  if (!props.sid) return
  const el = folderInputRef.value
  if (!el) return
  el.value = ""
  el.click()
}

/** webkitRelativePath 形如 "myfolder/sub/a.txt"（共享类型 OsDropEntry） */
type FolderEntry = OsDropEntry

function collectFolderEntries(fl: FileList): FolderEntry[] {
  const out: FolderEntry[] = []
  for (let i = 0; i < fl.length; i++) {
    const f = fl.item(i)
    if (!f) continue
    const raw = (f as File & { webkitRelativePath?: string }).webkitRelativePath ?? ""
    const rel = raw.replace(/\\/g, "/")
    if (!rel) continue
    out.push({ file: f, relPath: rel })
  }
  return out
}

async function onFolderInputChange(e: Event) {
  const input = e.target as HTMLInputElement
  const fl = input.files
  if (!fl || fl.length === 0 || !props.sid) {
    input.value = ""
    return
  }
  const entries = collectFolderEntries(fl)
  input.value = ""
  if (entries.length === 0) {
    message.warning(t("sftp.message.noFileSelected"))
    return
  }

  // 顶层目录名（取第一个文件 webkitRelativePath 的第一段）
  const first = entries[0]
  if (!first) return
  const topName = first.relPath.split("/")[0] ?? ""
  if (!topName) {
    message.error(t("sftp.message.cannotParseUploadDir"))
    return
  }

  // 顶层同名检查：只问一次
  const exists = files.value.some(
    (f) => f.file_name.toLowerCase() === topName.toLowerCase(),
  )
  if (exists) {
    const ok = await new Promise<boolean>((resolve) => {
      dialog.warning({
        title: t("sftp.dialog.uploadOverwriteTitle"),
        content: t("sftp.dialog.uploadOverwriteConfirm", { name: topName }),
        positiveText: t("common.overwrite"),
        negativeText: t("common.cancel"),
        onPositiveClick: () => resolve(true),
        onNegativeClick: () => resolve(false),
        onClose: () => resolve(false),
        onMaskClick: () => resolve(false),
      })
    })
    if (!ok) return
  }

  await uploadFolderEntries(entries)
  await load()
}

async function uploadFolderEntries(entries: FolderEntry[]) {
  if (!props.sid) return
  const sid = props.sid
  const baseDir = currentPath.value

  // 先把所有需要的子目录预先创建一遍（去重 + 按层级排序），减少首次写文件的等待
  const dirSet = new Set<string>()
  for (const ent of entries) {
    const segs = ent.relPath.split("/")
    if (segs.length <= 1) continue
    let acc = ""
    for (let i = 0; i < segs.length - 1; i++) {
      acc = acc ? `${acc}/${segs[i]}` : (segs[i] ?? "")
      if (acc) dirSet.add(acc)
    }
  }
  const dirs = [...dirSet].sort((a, b) => {
    const da = a.split("/").length
    const db = b.split("/").length
    if (da !== db) return da - db
    return a.localeCompare(b)
  })
  for (const rel of dirs) {
    try {
      await mkdirApi(sid, joinPath(baseDir, rel))
    } catch {
      // 目录已存在等：忽略并继续写文件（顶层同名已做过覆盖确认）
    }
  }

  // 串行上传文件（每个文件独立任务，含失败重试闭包）
  let okCount = 0
  let failCount = 0

  function runFolderEntry(ent: FolderEntry): Promise<void> {
    const remotePath = joinPath(baseDir, ent.relPath)
    return runTransferTask({
      kind: "upload",
      sid,
      filename: remotePath,
      remoteDir: parentPath(remotePath),
      total: ent.file.size,
      transfer: ({ signal, onProgress }) =>
        uploadStream({
          sid,
          filename: remotePath,
          file: ent.file,
          signal,
          onProgress,
        }),
      onSettled: (status) => {
        if (status === "done") okCount++
        else failCount++
      },
      onRetry: () => {
        failCount--
      },
    })
  }

  for (const ent of entries) {
    await runFolderEntry(ent)
  }
  if (failCount === 0) {
    message.success(t("sftp.message.dirUploadDone", { count: okCount }))
  } else {
    message.warning(t("sftp.message.dirUploadPartial", { ok: okCount, fail: failCount }))
  }
}

/* ---------- OS 级拖放上传（从资源管理器 / Finder 拖入面板） ----------
 * 窗口已关闭 dragDropEnabled（tauri.conf.json），HTML5 dnd 事件可用，
 * drop 直接拿到 File 对象，复用与按钮上传完全相同的上传通道
 * （uploadStream 的 XHR 进度 / 取消；文件夹复用 uploadFolderEntries）。
 * 双栏下按落区路由：拖到本地栏 = 复制到本地目录（LocalPane.importOsFiles），
 * 拖到其余区域 = 上传远程当前目录。 */

const dropHover = ref(false)
/** 拖拽悬停的落区：决定遮罩文案与 drop 行为 */
const dropHoverZone = ref<"" | "local" | "remote">("")

function dropZoneOf(e: DragEvent): string | undefined {
  const el = (e.target as HTMLElement | null)?.closest?.(
    "[data-drop-zone]",
  ) as HTMLElement | null
  return el?.dataset.dropZone
}

function onPanelDragOver(e: DragEvent) {
  if (!props.open || !props.sid) return
  e.preventDefault()
  if (e.dataTransfer) e.dataTransfer.dropEffect = "copy"
  dropHover.value = true
  dropHoverZone.value =
    dualPane.value && dropZoneOf(e) === "local" ? "local" : "remote"
}

function onPanelDragLeave() {
  dropHover.value = false
  dropHoverZone.value = ""
}

async function onPanelDrop(e: DragEvent) {
  e.preventDefault()
  dropHover.value = false
  dropHoverZone.value = ""
  if (!props.open || !props.sid) return
  const dt = e.dataTransfer
  if (!dt || dt.items.length === 0) return

  // 双栏下拖进本地栏：复制到本地目录，而不是上传远程
  const dropToLocal = dualPane.value && dropZoneOf(e) === "local"

  const topFiles: File[] = []
  const folders: OsDropFolder[] = []

  // 关键：DataTransfer 的拖拽数据存储在 drop 事件任务结束后即失效，
  // 不能"取一个 entry → await 读文件 → 再取下一个"（第二轮时 items 已清空，
  // 永远只会拿到第一个文件）。必须在事件同步阶段把所有 entry 一次性取出，
  // 之后再异步读取文件内容/目录树。
  const dropEntries: FileSystemEntry[] = []
  for (let i = 0; i < dt.items.length; i++) {
    const entry = dt.items[i]?.webkitGetAsEntry?.()
    if (entry) dropEntries.push(entry)
  }

  for (const entry of dropEntries) {
    if (entry.isFile) {
      const file = await new Promise<File | null>((resolve) =>
        (entry as FileSystemFileEntry).file(resolve, () => resolve(null)),
      )
      if (file) topFiles.push(file)
    } else if (entry.isDirectory) {
      const out: FolderEntry[] = []
      await walkDropDirectory(entry as FileSystemDirectoryEntry, entry.name, out)
      if (out.length > 0) folders.push({ name: entry.name, entries: out })
    }
  }

  if (dropToLocal) {
    await localPaneRef.value?.importOsFiles(topFiles, folders)
    return
  }

  // 顶层文件与文件夹统一批量预检：一次确认覆盖全部同名冲突，
  // 不再传输中途逐文件/逐文件夹弹窗打断（与 onLocalUpload 同一语义）
  const conflicts = findUploadConflicts([
    ...topFiles.map((f) => f.name),
    ...folders.map((fo) => fo.name),
  ])
  if (conflicts.length > 0 && !(await confirmUploadOverwriteBatch(conflicts))) {
    return
  }

  // 顶层文件：与按钮上传完全同一条通道（进度、取消）；覆盖已在上方整批确认
  for (const f of topFiles) {
    await uploadOneFile(f, true)
  }
  for (const folder of folders) {
    await uploadFolderEntries(folder.entries)
  }
  await load()
}

/** 遍历拖入的目录为 FolderEntry 列表（relPath 与 webkitdirectory 的 webkitRelativePath 同形） */
async function walkDropDirectory(
  dir: FileSystemDirectoryEntry,
  prefix: string,
  out: FolderEntry[],
): Promise<void> {
  const entries = await readAllDirectoryEntries(dir.createReader())
  for (const ent of entries) {
    const rel = `${prefix}/${ent.name}`
    if (ent.isFile) {
      const file = await new Promise<File | null>((resolve) =>
        (ent as FileSystemFileEntry).file(resolve, () => resolve(null)),
      )
      if (file) out.push({ file, relPath: rel })
    } else if (ent.isDirectory) {
      await walkDropDirectory(ent as FileSystemDirectoryEntry, rel, out)
    }
  }
}

/** readEntries 单次最多返回 100 条，需循环读取直到返回空 */
function readAllDirectoryEntries(reader: FileSystemDirectoryReader): Promise<FileSystemEntry[]> {
  return new Promise((resolve, reject) => {
    const all: FileSystemEntry[] = []
    const readBatch = () => {
      reader.readEntries(
        (batch) => {
          if (batch.length === 0) {
            resolve(all)
            return
          }
          all.push(...batch)
          readBatch()
        },
        (err) => reject(err),
      )
    }
    readBatch()
  })
}

/* ---------- 桌面端原生拖放（tauri://drag-drop 转发的 ashell 事件） ----------
 * 原生 drag-drop handler 开启后桌面端 HTML5 dnd 不再触发，上面那组
 * dragover/drop 处理器只在浏览器访问的 Web 形态生效；桌面端由
 * useFileDropBridge 把 tauri://drag-drop 转成：
 * - ashell-drag-over / ashell-drag-leave（window 级，detail 为 CSS 像素坐标）
 * - ashell-drop（落点元素冒泡，detail.paths 为真实磁盘路径）
 * 路径由 Rust 原生层读出，上传/复制全部走进程内通道，不经 webview 传字节。 */

function onNativeDragOver(e: Event) {
  if (!props.open || !props.sid) return
  const { x, y } = (e as CustomEvent<{ x: number; y: number }>).detail
  const el = document.elementFromPoint(x, y)
  if (!el || !panelRef.value?.contains(el)) {
    // 拖拽在面板外（如终端区）：清掉悬停态
    onNativeDragLeave()
    return
  }
  dropHover.value = true
  dropHoverZone.value =
    dualPane.value && zoneFromPoint(x, y) === "local" ? "local" : "remote"
}

function onNativeDragLeave() {
  dropHover.value = false
  dropHoverZone.value = ""
}

async function onNativeDrop(e: Event) {
  onNativeDragLeave()
  if (!props.open || !props.sid) return
  const paths = (e as CustomEvent<{ paths: string[] }>).detail?.paths
  if (!paths || paths.length === 0) return

  // 双栏下拖进本地栏：复制到本地目录，而不是上传远程
  const target = e.target as HTMLElement | null
  const zoneEl = target?.closest?.("[data-drop-zone]") as HTMLElement | null
  const dropToLocal = dualPane.value && zoneEl?.dataset.dropZone === "local"
  if (dropToLocal) {
    await localPaneRef.value?.importPaths(paths)
    return
  }
  await uploadPathsFromOs(paths)
}

/** 按坐标取拖放落区（与 dropZoneOf 同语义，供悬停态用） */
function zoneFromPoint(x: number, y: number): string | undefined {
  const el = document.elementFromPoint(x, y)
  const zoneEl = el?.closest?.("[data-drop-zone]") as HTMLElement | null
  return zoneEl?.dataset.dropZone
}

/** 桌面端 OS 拖放路径上传到远程当前目录（与 Web 形态的 onPanelDrop 对应）：
 *  文件走 uploadLocalToRemote 直传，目录走 uploadLocalDirTree；覆盖整批确认。 */
async function uploadPathsFromOs(paths: string[]) {
  if (!props.sid) return
  const sid = props.sid

  // 顶层条目类型判定：按父目录各查一次列表（混合拖放通常来自同一目录）
  const topFiles: Array<{ name: string; path: string; size: number }> = []
  const topDirs: Array<{ name: string; path: string }> = []
  const byParent = new Map<string, SftpFile[]>()
  for (const p of paths) {
    const idx = Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\"))
    const name = idx >= 0 ? p.slice(idx + 1) : p
    const parent = idx > 0 ? p.slice(0, idx) : p
    try {
      let list = byParent.get(parent)
      if (!list) {
        list = (await listLocalFs(parent)).files
        byParent.set(parent, list)
      }
      const entry = list.find((f) => f.file_name === name)
      if (entry?.file_type === "dir") {
        topDirs.push({ name, path: p })
        continue
      }
      topFiles.push({ name, path: p, size: entry?.size_bytes ?? 0 })
    } catch {
      // 父目录不可列（权限等）：按未知大小文件处理，进度交由轮询显示
      topFiles.push({ name, path: p, size: 0 })
    }
  }
  if (topFiles.length === 0 && topDirs.length === 0) return

  // 顶层文件与目录统一批量预检：一次确认覆盖全部同名冲突（与 Web 拖放同语义）
  const conflicts = findUploadConflicts([
    ...topFiles.map((f) => f.name),
    ...topDirs.map((d) => d.name),
  ])
  if (conflicts.length > 0 && !(await confirmUploadOverwriteBatch(conflicts))) {
    return
  }

  // 顶层文件：Rust 进程内直传（任务 + 轮询进度），不经 webview 传字节
  for (const f of topFiles) {
    const remotePath = joinPath(currentPath.value, f.name)
    await runTransferTask({
      kind: "upload",
      sid,
      filename: remotePath,
      remoteDir: currentPath.value,
      total: f.size,
      poll: true,
      transfer: async ({ signal, taskId }) => {
        await uploadLocalToRemote(sid, f.path, remotePath, { signal, taskId })
      },
      okToast: {
        group: "upload-ok",
        text: () => t("sftp.message.uploaded", { name: f.name }),
        textMulti: (n) => t("sftp.message.uploadedMulti", { count: n }),
      },
      failToast: true,
      onDone: async () => {
        await load()
      },
    })
  }
  for (const d of topDirs) {
    await uploadLocalDirTree(d.path, d.name)
  }
}

onMounted(() => {
  window.addEventListener(DRAG_OVER_EVENT, onNativeDragOver)
  window.addEventListener(DRAG_LEAVE_EVENT, onNativeDragLeave)
})
onBeforeUnmount(() => {
  window.removeEventListener(DRAG_OVER_EVENT, onNativeDragOver)
  window.removeEventListener(DRAG_LEAVE_EVENT, onNativeDragLeave)
})

/* ---------- 表格列 ---------- */

function dirFirst(a: SftpFile, b: SftpFile): number {
  const da = a.file_type === "dir" ? 0 : 1
  const db = b.file_type === "dir" ? 0 : 1
  return da - db
}

/* 列排序受控：显示顺序必须与 files.value 一致——Shift 区间选择按
   files.value 索引取区间，错位就跳选。表格必须设 remote：naive-ui
   在受控 sortOrder 下仍会内部再排一次（比较结果乘升/降序 flag），
   不加 remote 会双重排序，目录优先被反转、键值双重反转 */
function cmpDefault(a: SftpFile, b: SftpFile): number {
  const d = dirFirst(a, b)
  if (d !== 0) return d
  const r = a.file_name.toLowerCase().localeCompare(b.file_name.toLowerCase())
  return sortState.value.order === "descend" ? -r : r
}

function cmpSize(a: SftpFile, b: SftpFile): number {
  const d = dirFirst(a, b)
  if (d !== 0) return d
  const sa = typeof a.size_bytes === "number" ? a.size_bytes : -1
  const sb = typeof b.size_bytes === "number" ? b.size_bytes : -1
  const r = sa - sb
  return sortState.value.order === "descend" ? -r : r
}

function cmpMtime(a: SftpFile, b: SftpFile): number {
  const d = dirFirst(a, b)
  if (d !== 0) return d
  const ma = typeof a.mtime === "number" ? a.mtime : null
  const mb = typeof b.mtime === "number" ? b.mtime : null
  if (ma === null && mb === null) return 0
  if (ma === null) return 1
  if (mb === null) return -1
  const r = ma - mb
  return sortState.value.order === "descend" ? -r : r
}

const sortState = ref<{
  columnKey: string | null
  order: false | "ascend" | "descend"
}>({ columnKey: null, order: false })

/* ---------- 列宽持久化（拖拽表头后记忆，跨会话恢复） ---------- */

const COL_WIDTHS_KEY = "ashell:sftp-col-widths"

function loadColWidths(): Record<string, number> {
  try {
    const v = JSON.parse(localStorage.getItem(COL_WIDTHS_KEY) || "{}")
    return v && typeof v === "object" ? v : {}
  } catch {
    return {}
  }
}

const colWidths = ref<Record<string, number>>(loadColWidths())

function persistColWidths() {
  try {
    localStorage.setItem(COL_WIDTHS_KEY, JSON.stringify(colWidths.value))
  } catch {
    // ignore
  }
}

function onColumnResize(
  _resizedWidth: number,
  limitedWidth: number,
  column: { key: string | number },
) {
  colWidths.value = { ...colWidths.value, [String(column.key)]: limitedWidth }
  persistColWidths()
}

/** 按当前排序状态重排列表（descend 只反转键值比较，目录始终排在前面；
 *  整体 reverse 会把目录一并沉底，不可用）。无排序（还原）必须回默认
 *  目录优先+名称升序：若沿用 columnKey 的比较器，还原与该列升序相同，
 *  第三击看起来毫无变化 */
function applySort(list: SftpFile[]): SftpFile[] {
  if (sortState.value.order === false) return [...list].sort(cmpDefault)
  const cmp =
    sortState.value.columnKey === "size"
      ? cmpSize
      : sortState.value.columnKey === "mtime"
        ? cmpMtime
        : cmpDefault
  return [...list].sort(cmp)
}

function onRemoteSort(s: DataTableSortState | DataTableSortState[]) {
  const st = Array.isArray(s) ? s[s.length - 1] : s
  if (!st) return
  sortState.value = {
    columnKey: st.columnKey != null ? String(st.columnKey) : null,
    order: st.order,
  }
  files.value = applySort(files.value)
}

/** 点击表格空白区清空选择集；点表头（排序/调列宽）不清空，避免丢选择 */
function onRemoteTableClick(e: MouseEvent) {
  const target = e.target as HTMLElement | null
  if (target?.closest(".n-data-table-th, .n-data-table-tr")) return
  clearRemoteSelection()
}

/** 权限单段着色（perm 为 9 位符号串，start 为段起始下标 0/3/6）：
 *  rwx 绿、rw- 蓝、其余默认。 */
function triadColor(perm: string, start: number): string | null {
  const r = perm.charAt(start) === "r"
  const w = perm.charAt(start + 1) === "w"
  const x = perm.charAt(start + 2) === "x"
  if (r && w && x) return "#7ed491"
  if (r && w) return "#5e9bff"
  return null
}

const columns = computed<DataTableColumns<SftpFile>>(() => [
  {
    title: t("sftp.columns.name"),
    key: "file_name",
    minWidth: 220,
    sorter: cmpDefault,
    sortOrder: sortState.value.columnKey === "file_name" ? sortState.value.order : false,
    render(row) {
      return h("div", { class: "name-cell" }, [
        sftpFileIcon(row),
        h("span", { class: "name-text", title: row.full_path }, [
          row.file_name,
          row.file_type === "symlink" && row.link_path
            ? ` -> ${row.link_path}`
            : "",
        ]),
      ])
    },
  },
  {
    title: t("sftp.columns.size"),
    key: "size",
    width: colWidths.value["size"] ?? 96,
    resizable: true,
    sorter: cmpSize,
    sortOrder: sortState.value.columnKey === "size" ? sortState.value.order : false,
    render(row) {
      if (row.file_type === "dir") return "-"
      if (typeof row.size_bytes === "number") return humanSize(row.size_bytes)
      return row.size || "-"
    },
  },
  {
    title: t("sftp.columns.permission"),
    key: "permissions",
    width: colWidths.value["permissions"] ?? 110,
    resizable: true,
    render(row) {
      const perm = row.permissions || "-"
      if (perm.length < 9) return perm
      return h("span", {}, [
        h("span", { style: { color: triadColor(perm, 0) ?? undefined } }, perm.slice(0, 3)),
        h("span", { style: { color: triadColor(perm, 3) ?? undefined } }, perm.slice(3, 6)),
        h("span", { style: { color: triadColor(perm, 6) ?? undefined } }, perm.slice(6, 9)),
      ])
    },
  },
  {
    title: t("sftp.columns.userGroup"),
    key: "user",
    width: colWidths.value["user"] ?? 140,
    resizable: true,
    render(row) {
      return `${row.user || "-"} / ${row.group || "-"}`
    },
  },
  {
    title: t("sftp.columns.modifyTime"),
    key: "mtime",
    width: colWidths.value["mtime"] ?? 170,
    resizable: true,
    sorter: cmpMtime,
    sortOrder: sortState.value.columnKey === "mtime" ? sortState.value.order : false,
    render(row) {
      return formatUnix(row.mtime ?? null)
    },
  },
])

const rowKey = (row: SftpFile) => row.full_path

function rowProps(row: SftpFile) {
  return {
    class: [
      isRemoteSelected(row) ? "row-selected" : "",
      isCutRow(row) ? "row-cut" : "",
    ]
      .filter(Boolean)
      .join(" "),
    style: {
      // 文件/目录行都可拖（双栏拖到本地栏下载；单栏/双栏均可拖到终端填路径），
      // 提示 grab
      cursor:
        row.file_type === "file" || row.file_type === "dir"
          ? "grab"
          : "default",
    },
    // 键盘导航滚动定位用（scrollRowIntoView 按 data-path 查行）
    "data-path": row.full_path,
    onPointerdown: (e: PointerEvent) => {
      // Shift+单击的默认行为是扩展文本选择，须在 pointerdown 阶段拦掉
      // （click 阶段已经选完了）
      if (e.shiftKey) e.preventDefault()
      remoteDrag.onRowPointerdown(row, e)
      cursorKey.value = row.full_path
    },
    onClick: (e: MouseEvent) => {
      e.stopPropagation()
      onRemoteRowClick(row, e)
      ctxMenuVisible.value = false
    },
    onDblclick: (e: MouseEvent) => {
      e.stopPropagation()
      activateRow(row)
    },
    onContextmenu: (e: MouseEvent) => {
      e.preventDefault()
      e.stopPropagation()
      // 资源管理器语义：右键未选中的行时独占选中，已选中则保持集合
      if (!isRemoteSelected(row)) selectRemoteExclusive(row)
      openCtxMenu(e, row)
    },
  }
}

/* ---------- 右键菜单 ---------- */

function openCtxMenu(e: MouseEvent, row: SftpFile | null) {
  ctxMenuTarget.value = row
  ctxMenuVisible.value = false
  ctxMenuX.value = e.clientX
  ctxMenuY.value = e.clientY
  // 重新打开（参考 NDropdown 上下文菜单写法）
  void Promise.resolve().then(() => {
    ctxMenuVisible.value = true
  })
}

function onBlankContextMenu(e: MouseEvent) {
  e.preventDefault()
  openCtxMenu(e, null)
}

/* ---------- 压缩 / 解压 ---------- */

/** 后端支持的压缩包后缀（与 service::sftp::detect_archive 保持一致） */
const ARCHIVE_RE = /\.(?:tar\.gz|tgz|tar\.bz2|tbz2|tbz|tar\.xz|txz|tar|zip)$/i

function isArchiveName(name: string): boolean {
  return ARCHIVE_RE.test(name)
}

/** 生成不重名的压缩包名：单条目取其名（压缩包再去一层后缀），多条目取
 *  当前目录名；重名时追加 -2、-3…（与后端解压目录去重风格一致） */
function uniqueArchiveName(items: SftpFile[]): string {
  let base: string
  if (items.length === 1) {
    base = items[0]!.file_name.replace(ARCHIVE_RE, "")
  } else {
    base = currentPath.value.split("/").filter(Boolean).pop() || "archive"
  }
  const names = new Set(files.value.map((f) => f.file_name.toLowerCase()))
  let name = `${base}.tar.gz`
  for (let n = 2; names.has(name.toLowerCase()); n++) {
    name = `${base}-${n}.tar.gz`
  }
  return name
}

/** 提权会话下的 shell 类操作（压缩/解压/du）统一重试入口：后端要求
 *  sudo 密码（ELEVATE_PASSWORD_REQUIRED）时弹窗收集后带密码重试一次；
 *  其余错误直接报 toast。成功返回结果，失败/取消返回 null。 */
async function runShellOp<T>(
  op: (password?: string) => Promise<T>,
  failKey: string,
): Promise<T | null> {
  try {
    return await op()
  } catch (e) {
    const msg = (e as Error)?.message ?? String(e)
    if (!/ELEVATE_PASSWORD_REQUIRED/.test(msg)) {
      message.error(t(failKey, { error: msg }))
      return null
    }
    const pwd = await promptSudoPassword(t("sftp.elevate.sudoPrompt"))
    if (!pwd) return null
    try {
      return await op(pwd)
    } catch (e2) {
      const msg2 = (e2 as Error)?.message ?? String(e2)
      message.error(t(failKey, { error: msg2 }))
      return null
    }
  }
}

/** 压缩选中项（多选时作用于整个选择集）为 .tar.gz */
async function compressSelection(target: SftpFile) {
  if (!props.sid) return
  const items =
    remoteSelectedFiles.value.length > 1 ? remoteSelectedFiles.value : [target]
  const archiveName = uniqueArchiveName(items)
  const names = items.map((f) => f.file_name)
  const ok = await runShellOp(
    (password) =>
      compressApi(props.sid!, currentPath.value, names, archiveName, password),
    "sftp.message.archiveFailed",
  )
  if (!ok) return
  message.success(t("sftp.message.archived", { name: archiveName }))
  refresh()
}

/** 解压压缩包到同目录子目录（后端自动去重命名） */
async function extractArchive(file: SftpFile) {
  if (!props.sid) return
  const ok = await runShellOp(
    (password) => extractApi(props.sid!, file.full_path, password),
    "sftp.message.extractFailed",
  )
  if (!ok) return
  message.success(t("sftp.message.extracted", { dest: ok.dest }))
  refresh()
}

const ctxMenuOptions = computed(() => {
  const target = ctxMenuTarget.value
  if (!target) {
    const opts: Array<Record<string, unknown>> = [
      {
        label: t("sftp.ctxMenu.newFolder"),
        key: "new-mkdir",
        icon: () => h(NIcon, null, { default: () => h(RiFolderAddLine) }),
      },
      {
        label: t("sftp.ctxMenu.newFile"),
        key: "new-touch",
        icon: () => h(NIcon, null, { default: () => h(RiFileAddLine) }),
      },
    ]
    if (remoteClipboard.value) {
      const clip = remoteClipboard.value
      opts.push({
        label:
          clip.files.length > 1
            ? t("sftp.ctxMenu.pasteMulti", { count: clip.files.length })
            : t("sftp.ctxMenu.paste"),
        key: "paste",
        icon: () => h(NIcon, null, { default: () => h(RiFileCopyLine) }),
      })
    }
    opts.push(
      { type: "divider", key: "d0" },
      {
        label: t("sftp.ctxMenu.selectAll"),
        key: "select-all",
        icon: () => h(NIcon, null, { default: () => h(RiCheckDoubleLine) }),
      },
      { type: "divider", key: "d1" },
      {
        label: t("sftp.ctxMenu.refresh"),
        key: "refresh",
        icon: () => h(NIcon, null, { default: () => h(RiRefreshLine) }),
      },
    )
    return opts
  }
  const opts: Array<Record<string, unknown>> = []
  // 多选集 >1 时下载项升级为批量（右键行必然在选择集内）
  const selCount = remoteSelectedFiles.value.length
  // 下载项：文件行恒有；目录行仅双栏有（单栏无本地目标目录）
  if (target.file_type === "file" || (target.file_type === "dir" && dualPane.value)) {
    if (target.file_type === "file") {
      if (isPreviewable(target.file_name)) {
        opts.push({
          label: t("sftp.ctxMenu.preview"),
          key: "preview",
          icon: () => h(NIcon, null, { default: () => h(RiEyeLine) }),
        })
      }
      opts.push({
        label: t("sftp.ctxMenu.edit"),
        key: "edit",
        icon: () => h(NIcon, null, { default: () => h(RiEditLine) }),
      })
    }
    opts.push({
      label:
        selCount > 1
          ? t("sftp.ctxMenu.downloadMulti", { count: selCount })
          : target.file_type === "dir"
            ? t("sftp.ctxMenu.downloadDir")
            : t("sftp.ctxMenu.download"),
      key: "download",
      icon: () => h(NIcon, null, { default: () => h(RiDownloadLine) }),
    })
  }
  // 目录行附加操作：cd 终端（独立窗口无主终端，隐藏）与 du 大小统计
  if (target.file_type === "dir") {
    if (!props.standalone) {
      opts.push({
        label: t("sftp.ctxMenu.openTerminalHere"),
        key: "terminal-here",
        icon: () => h(NIcon, null, { default: () => h(RiTerminalBoxLine) }),
      })
    }
    opts.push({
      label: t("sftp.ctxMenu.calcSize"),
      key: "calc-size",
      icon: () => h(NIcon, null, { default: () => h(RiBarChartLine) }),
    })
  }
  // 压缩（任意文件/目录行）；解压（压缩包文件行）
  opts.push({
    label:
      selCount > 1
        ? t("sftp.ctxMenu.compressMulti", { count: selCount })
        : t("sftp.ctxMenu.compress"),
    key: "compress",
    icon: () => h(NIcon, null, { default: () => h(RiArchiveLine) }),
  })
  if (target.file_type === "file" && isArchiveName(target.file_name)) {
    opts.push({
      label: t("sftp.ctxMenu.extract"),
      key: "extract",
      icon: () => h(NIcon, null, { default: () => h(RiArchiveLine) }),
    })
  }
  opts.push({
    label:
      selCount > 1
        ? t("sftp.ctxMenu.copyMulti", { count: selCount })
        : t("sftp.ctxMenu.copy"),
    key: "clipboard-copy",
    icon: () => h(NIcon, null, { default: () => h(RiFileCopyLine) }),
  })
  opts.push({
    label:
      selCount > 1
        ? t("sftp.ctxMenu.cutMulti", { count: selCount })
        : t("sftp.ctxMenu.cut"),
    key: "clipboard-cut",
    icon: () => h(NIcon, null, { default: () => h(RiScissorsCutLine) }),
  })
  opts.push({
    label: t("sftp.ctxMenu.rename"),
    key: "rename",
    icon: () => h(NIcon, null, { default: () => h(RiEditLine) }),
  })
  opts.push({
    label: t("sftp.ctxMenu.delete"),
    key: "remove",
    icon: () => h(NIcon, null, { default: () => h(RiDeleteBinLine) }),
  })
  opts.push({ type: "divider", key: "d1" })
  opts.push({
    label: t("sftp.ctxMenu.copyPath"),
    key: "copy-path",
    icon: () => h(NIcon, null, { default: () => h(RiFileCopyLine) }),
  })
  if (startupStore.aiAssistantEnabled && !props.standalone) {
    opts.push({
      label: t("sftp.ctxMenu.sendToAi"),
      key: "send-to-ai",
      icon: () => h(NIcon, null, { default: () => h(RiSparklingLine) }),
    })
  }
  opts.push({
    label: t("sftp.ctxMenu.properties"),
    key: "props",
    icon: () => h(NIcon, null, { default: () => h(RiFileTextLine) }),
  })
  return opts
})

function showProps(file: SftpFile) {
  propsTarget.value = file
  propsOpen.value = true
}

/** 目录大小：du 统计后回填该行 size 列并提示（提权会话下以 root 执行） */
async function calcDirSize(file: SftpFile) {
  if (!props.sid) return
  const ok = await runShellOp(
    (password) => duSize(props.sid!, file.full_path, password),
    "sftp.message.dirSizeFailed",
  )
  if (!ok) return
  const { bytes } = ok
  const i = files.value.findIndex((f) => f.full_path === file.full_path)
  if (i >= 0 && files.value[i]) {
    files.value[i] = {
      ...files.value[i]!,
      size: humanSize(bytes),
      size_bytes: bytes,
    }
  }
  message.success(
    t("sftp.message.dirSize", { name: file.file_name, size: humanSize(bytes) }),
  )
}

async function copyPath(file: SftpFile) {
  try {
    await navigator.clipboard.writeText(file.full_path)
    message.success(t("sftp.message.copied"))
  } catch {
    message.error(t("sftp.message.copyFailed"))
  }
}

function onCtxMenuSelect(key: string | number) {
  ctxMenuVisible.value = false
  const target = ctxMenuTarget.value
  if (!target) {
    if (key === "new-mkdir") openMkdir()
    else if (key === "new-touch") openTouch()
    else if (key === "paste") void pasteRemote()
    else if (key === "select-all") selectRemoteAll()
    else if (key === "refresh") refresh()
    return
  }
  if (key === "preview") openPreview(target)
  else if (key === "download") {
    if (dualPane.value && localDir.value) {
      // 双栏：作用于整个选择集（文件直落 + 目录整树，downloadEntries 分流）
      const items =
        remoteSelectedFiles.value.length > 1 ? remoteSelectedFiles.value : [target]
      void downloadEntries(items)
    } else {
      // 单栏：浏览器逐个下载（目录行在单栏不显示下载项）
      const multi = remoteSelectedFiles.value.filter((f) => f.file_type === "file")
      if (multi.length > 1) void onDownloadMulti(multi)
      else void onDownload(target)
    }
  } else if (key === "edit") openEditor(target)
  else if (key === "clipboard-copy") setRemoteClipboard("copy")
  else if (key === "clipboard-cut") setRemoteClipboard("cut")
  else if (key === "terminal-here") emit("open-terminal-here", target.full_path)
  else if (key === "calc-size") void calcDirSize(target)
  else if (key === "compress") void compressSelection(target)
  else if (key === "extract") void extractArchive(target)
  else if (key === "rename") openRename(target)
  else if (key === "remove") confirmRemove(target)
  else if (key === "copy-path") void copyPath(target)
  else if (key === "send-to-ai") openAiPrompt(target)
  else if (key === "props") showProps(target)
}

/* ---------- 发送给 AI 提示词浮层 ---------- */

function openAiPrompt(file: SftpFile) {
  aiSelectionText.value = file.full_path
  // aside 有 transform，position:fixed 会以 aside 为参照；
  // 改用 absolute 定位，坐标转为面板内相对值
  const rect = panelRef.value?.getBoundingClientRect()
  if (rect) {
    aiPromptX.value = 16
    // 弹窗约 40px 高，靠近底部时往上偏移，避免溢出面板
    const POPOVER_HEIGHT = 40
    const maxY = rect.height - POPOVER_HEIGHT - 8
    aiPromptY.value = Math.max(8, Math.min(ctxMenuY.value - rect.top, maxY))
  } else {
    aiPromptX.value = ctxMenuX.value
    aiPromptY.value = ctxMenuY.value
  }
  aiPromptText.value = ""
  aiPromptVisible.value = true
}

function submitAiPrompt() {
  const sel = aiSelectionText.value
  if (!sel.trim()) {
    cancelAiPrompt()
    return
  }
  const prompt = aiPromptText.value.trim()
  const combined = prompt ? `${prompt}\n\n${sel}` : sel
  aiPromptVisible.value = false
  aiPromptText.value = ""
  aiSelectionText.value = ""
  emit("send-to-ai", combined)
}

function cancelAiPrompt() {
  aiPromptVisible.value = false
  aiPromptText.value = ""
  aiSelectionText.value = ""
}

function onAiPromptKeydown(e: KeyboardEvent) {
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault()
    submitAiPrompt()
  } else if (e.key === "Escape") {
    e.preventDefault()
    cancelAiPrompt()
  }
}

/* ---------- 新建下拉 ---------- */

const newMenuOptions = computed(() => [
  {
    label: t("sftp.newMenu.newFolder"),
    key: "mkdir",
    icon: () => h(NIcon, null, { default: () => h(RiFolderOpenLine) }),
  },
  {
    label: t("sftp.newMenu.newFile"),
    key: "touch",
    icon: () => h(NIcon, null, { default: () => h(RiFileAddLine) }),
  },
])

function onNewSelect(key: string | number) {
  if (key === "mkdir") openMkdir()
  else if (key === "touch") openTouch()
}

/* ---------- 远程栏目录跟随（随绑定终端上报的 cwd 跳转） ----------
 * 与本地文件抽屉同策略：仅抽屉打开时生效，关闭期间 cwd 变化不产生请求。
 * 全局开关在「设置→启动→SFTP 远程栏目录跟随」；会话是否上报 cwd 由建连时
 * 的 cwd_report 决定（跟随开关当时开启才注入），会话中途开启跟随需重连终端。 */

function toggleCwdFollow() {
  const turningOn = !startupStore.sftpCwdFollowEnabled
  startupStore.setSftpCwdFollowEnabled(turningOn)
  // 开启瞬间立即向当前 cwd 同步一次，不用等下一次 cd（与抽屉开启开关同语义）
  const cwd = props.cwd
  if (
    turningOn &&
    props.open &&
    props.sid &&
    cwd &&
    !pathEditing.value &&
    normalizePath(cwd) !== normalizePath(currentPath.value)
  ) {
    void load(cwd)
  } else if (turningOn && props.open && props.sid && !cwd) {
    // 会话建连时未声明上报（当时跟随开关是关的）：提示重连后生效
    message.info(t("sftp.followNeedReconnect"))
  }
}

// cwd 变化跟随：开关、抽屉打开、有绑定会话三重门控；路径归一化后相同不重复
// 加载（shell 每次出提示符都重报同一 cwd）；路径编辑中不抢地址栏
watch(
  () => props.cwd,
  (next) => {
    if (!startupStore.sftpCwdFollowEnabled || !props.open || !props.sid) return
    if (!next || pathEditing.value) return
    if (normalizePath(next) !== normalizePath(currentPath.value)) void load(next)
  },
)

/* ---------- 监听打开 ---------- */

watch(
  () => [props.open, props.sid] as const,
  ([open, sid]) => {
    if (open && sid) {
      const stored = store.getPath(sid)
      // 跟随开启且有上报 cwd 时优先跳终端当前目录，否则回退上次记忆路径
      const cwd = startupStore.sftpCwdFollowEnabled ? props.cwd : ""
      const target = cwd || stored
      currentPath.value = target
      void load(target)
    }
  },
  { immediate: true },
)

/* ---------- 拖拽改变面板宽度 ---------- */
// 双栏（本地 + 远程）模式下的宽度约束与记忆 key 独立于单栏，
// 切换模式时互不污染各自记忆的宽度
const DUAL_PANE_KEY = "ashell:sftp-dualpane"
const LOCAL_DIR_KEY = "ashell:sftp-local-dir"

/** 双栏开关（默认单栏）。持久化，下次打开 drawer 恢复 */
const dualPane = ref(
  typeof localStorage !== "undefined" && localStorage.getItem(DUAL_PANE_KEY) === "1",
)

/* ---------- 停靠位置（右 / 左 / 底部，持久化） ----------
 * 右/左停靠共用同一组宽度记忆键（都是"侧栏列宽"偏好），底部停靠是高度，
 * 单独一组记忆键；单栏/双栏各自独立，与既有宽度键约定一致 */
const SFTP_DOCK_KEY = "ashell:sftp-dock"
type SftpDock = "left" | "right" | "bottom"
const SFTP_DOCKS: readonly SftpDock[] = ["left", "right", "bottom"]

function loadDock(): SftpDock {
  try {
    const raw = localStorage.getItem(SFTP_DOCK_KEY)
    return SFTP_DOCKS.includes(raw as SftpDock) ? (raw as SftpDock) : "right"
  } catch {
    return "right"
  }
}

// 独立窗口里面板永远铺满窗口，停靠方位无意义：固定 right。
// 若沿用主窗口的 bottom 记忆，.dock-bottom 会把 top 置 auto 锚定窗口底部，
// 而 standalone 的 panelStyle 不提供高度，面板塌缩沉底且无按钮可切回
const dock = ref<SftpDock>(props.standalone ? "right" : loadDock())

function persistDock() {
  try {
    localStorage.setItem(SFTP_DOCK_KEY, dock.value)
  } catch {
    // ignore
  }
}

/** 切换停靠位置：先把当前尺寸存回旧 dock 的记忆键，再换 dock 并加载新键
 *  （bottom 的记忆值是高度，与左右宽度互不污染） */
function setDock(next: SftpDock) {
  if (dock.value === next) return
  saveWidth(width.value)
  dock.value = next
  persistDock()
  width.value = loadWidth()
}

// 宽度/高度记忆、拖动与上限接线统一在 useDrawerWidth；
// 单栏/双栏/停靠方位各自的 storageKey/min/default/anchor 由 resolve 按当前状态返回
const { width, resizing, loadWidth, saveWidth, onResizeStart } = useDrawerWidth({
  resolve: () => {
    if (dock.value === "bottom") {
      return dualPane.value
        ? {
            storageKey: "ashell:sftp-dual-height",
            minWidth: 300,
            defaultWidth: 480,
            anchor: "bottom",
          }
        : {
            storageKey: "ashell:sftp-height",
            minWidth: 260,
            defaultWidth: 440,
            anchor: "bottom",
          }
    }
    // 左右停靠共用侧栏列宽键；anchor 必须跟随停靠方位——拖拽数学依赖锚定边
    // （右缘=视口宽-光标X、左缘=光标X），漏传左停靠会沿用右缘公式导致方向反向
    return dualPane.value
      ? {
          storageKey: "ashell:sftp-dual-width",
          minWidth: 760,
          defaultWidth: 1040,
          anchor: dock.value,
        }
      : {
          storageKey: "ashell:sftp-width",
          minWidth: 480,
          defaultWidth: 800,
          anchor: dock.value,
        }
  },
})

/** 本地栏当前目录，持久化 */
const localDir = ref(
  typeof localStorage !== "undefined" ? localStorage.getItem(LOCAL_DIR_KEY) || "" : "",
)

function persistLocalDir(v: string) {
  localDir.value = v
  try {
    localStorage.setItem(LOCAL_DIR_KEY, v)
  } catch {
    // ignore
  }
}

const localPaneRef = ref<InstanceType<typeof LocalPane> | null>(null)

/** 本地栏选中集（LocalPane select 上报，支持多选；中间条按钮据此启停） */
const localSelectedFiles = ref<SftpFile[]>([])

/* ---------- 远程侧拖拽：远程行 -> 本地栏（下载） ---------- */

const remoteDrag = useFileDrag({
  collectFiles(row) {
    // 行在选择集内则拖整个选择集（含目录行），否则拖当前行；
    // 文件/目录分流由 downloadEntries 处理（WinSCP 语义）
    return collectRemoteForTransfer(row)
  },
  onDrop(files, zone, zoneEl) {
    if (zone === "local" && localDir.value) {
      void downloadEntries(files)
    } else if (zone === "terminal") {
      // 远程绝对路径回程派发，冒泡到终端 .terminal-host 复用路径填充链路
      dispatchPathDrop(zoneEl, files.map((f) => f.full_path))
    }
  },
  onDropOutside(files, point) {
    // 独立窗口：拖出了 OS 窗口（多半是拖向主窗口终端），广播给各窗口按落点路由
    if (props.standalone) {
      void publishCrossWindowPathDrop(files.map((f) => f.full_path), point)
    }
  },
})

/** 双栏本地行拖出 OS 窗口：与远程行同路，独立窗口时广播（WinSCP 语义同拖出） */
function onLocalDropOutside(files: SftpFile[], point: { x: number; y: number }) {
  if (props.standalone) {
    void publishCrossWindowPathDrop(files.map((f) => f.full_path), point)
  }
}

/** 本地栏右键「上传选中项」：上传本地栏选中条目（文件直传/目录递归由 onLocalUpload 分流） */
function transferUp() {
  if (localSelectedFiles.value.length === 0) return
  void onLocalUpload(localSelectedFiles.value)
}

function toggleDualPane() {
  // 先把当前宽度保存到旧模式的 key，再切换并加载新模式宽度
  saveWidth(width.value)
  dualPane.value = !dualPane.value
  try {
    localStorage.setItem(DUAL_PANE_KEY, dualPane.value ? "1" : "0")
  } catch {
    // ignore
  }
  width.value = loadWidth()
}

/* ---------- 双栏左右宽度拖拽（NSplit） ---------- */
const SPLIT_SIZE_KEY = "ashell:sftp-dual-split"
/** 本地栏宽度占比上下限（NSplit number 语义 = 可用宽度的比例） */
const SPLIT_MIN = 0.2
const SPLIT_MAX = 0.75
const SPLIT_DEFAULT = 0.42

function loadSplitSize(): number {
  if (typeof localStorage === "undefined") return SPLIT_DEFAULT
  const n = Number(localStorage.getItem(SPLIT_SIZE_KEY))
  if (!Number.isFinite(n) || n <= 0) return SPLIT_DEFAULT
  return Math.min(SPLIT_MAX, Math.max(SPLIT_MIN, n))
}

/** 双栏本地栏宽度占比（受控 NSplit；拖动实时更新，拖完持久化） */
const splitSize = ref<number>(loadSplitSize())

function onSplitSizeUpdate(v: string | number) {
  // size 始终以 number 传入，string 分支仅为类型完备
  if (typeof v === "number") splitSize.value = v
}

function persistSplitSize() {
  try {
    localStorage.setItem(SPLIT_SIZE_KEY, String(splitSize.value))
  } catch {
    // ignore
  }
}

/* ---------- 分隔条 ref 自愈兜底 ----------
 * naive-ui 2.45 Split 的内部 resizeTriggerElRef 在长时间运行的 dev 会话中
 * 偶发被写成非 DOM 值：点下分隔条即抛
 * "resizeTriggerEl.getBoundingClientRect is not a function"，拖动从此失效。
 * 在捕获阶段（先于 Split 自身的 onMousedown 执行）检查该 ref，发现异常则
 * 修复为真实分隔条元素，库内逻辑随即拿到合法元素继续工作；ref 正常时零副作用。
 * __vueParentComponent 仅 dev / 带 devtools 的构建存在，缺失时本函数自动空转。 */
function onSplitMouseDownCapture(e: MouseEvent) {
  const target = e.target
  if (!(target instanceof HTMLElement)) return
  const wrapper = target.closest(".n-split__resize-trigger-wrapper")
  if (!(wrapper instanceof HTMLElement)) return
  type SplitInternal = {
    setupState?: Record<string, unknown>
    refs?: Record<string, unknown>
  }
  const inst = (wrapper as HTMLElement & { __vueParentComponent?: SplitInternal })
    .__vueParentComponent
  if (!inst) return
  const { setupState, refs } = inst
  if (!setupState || !("resizeTriggerElRef" in setupState)) return
  const cur = setupState.resizeTriggerElRef as HTMLElement | null | undefined
  if (cur && typeof cur.getBoundingClientRect === "function") return
  // setupState 经 proxyRefs 代理，赋值直接写入 setup 内部 ref 的 .value
  setupState.resizeTriggerElRef = wrapper
  if (refs) refs.resizeTriggerElRef = wrapper
}

// 被互斥切换关闭：跳过离场滑动动画，避免旧面板滑出与新面板滑入交叠出重影
const switchClosed = usePanelSwitchClosed("sftp");

const panelStyle = computed(() => {
  // 独立窗口模式：铺满窗口，由 .standalone 类接管布局
  if (props.standalone) return {}
  const transition =
    resizing.value || switchClosed.value
      ? "none"
      : "transform 0.25s ease, box-shadow 0.15s ease"
  // 底部停靠：width 实为高度记忆值，收起时向下平移出视口（锚定 bottom）
  if (dock.value === "bottom") {
    return {
      height: `${width.value}px`,
      transition,
      transform: props.open ? "translateY(0)" : "translateY(100%)",
    }
  }
  // 左停靠：活动栏在右缘，直接向左平移即可完全离屏
  if (dock.value === "left") {
    return {
      width: `${width.value}px`,
      transition,
      transform: props.open ? "translateX(0)" : "translateX(-100%)",
    }
  }
  return {
    width: `${width.value}px`,
    transition,
    // 关闭态平移叠加活动栏宽度，理由同 AiAssistant（锚定 right: 活动栏宽）
    transform: props.open
      ? "translateX(0)"
      : "translateX(calc(100% + var(--ashell-activity-w, 0px)))",
  }
})

function onClose() {
  // 独立窗口模式下"关闭"语义是关掉整个窗口
  if (props.standalone) {
    if (isTauri) {
      void import("@tauri-apps/api/window").then(({ getCurrentWindow }) =>
        getCurrentWindow().close(),
      )
    } else {
      window.close()
    }
    return
  }
  emit("update:open", false)
}

/** 弹出到独立窗口（复用当前 SSH 会话）。
 *  "移动"语义：同一会话同一视图，弹出后收起本抽屉，避免挡住终端 */
function openInStandaloneWindow() {
  if (!props.sid) return
  void openSftpInNewWindow({
    sid: props.sid,
    title: props.hostName ?? "SFTP",
    addr: props.hostAddr,
    hostId: props.hostId,
    bastion: bastionMode.value || undefined,
  })
  emit("update:open", false)
}
</script>

<template>
  <Teleport to="body">
    <aside
      ref="panelRef"
      class="sftp-panel"
      :class="{
        open: props.open,
        resizing: resizing,
        standalone: props.standalone,
        'dock-left': dock === 'left',
        'dock-bottom': dock === 'bottom',
      }"
      :style="panelStyle"
      :aria-hidden="!props.open"
      @dragover="onPanelDragOver"
      @dragleave="onPanelDragLeave"
      @drop="onPanelDrop"
      @ashell-drop="onNativeDrop"
    >
      <div
        v-if="!props.standalone"
        class="resize-handle"
        :title="dock === 'bottom' ? t('sftp.dragToResizeHeight') : t('common.dragToResize')"
        @pointerdown="onResizeStart"
      />

      <!-- OS 拖放文件进入面板时的提示遮罩（按落区区分：本地栏复制 / 远程上传） -->
      <div v-if="dropHover && props.sid" class="drop-overlay">
        <div class="drop-overlay-inner">
          <NIcon :size="28">
            <RiDownloadLine v-if="dropHoverZone === 'local'" />
            <RiUploadCloudLine v-else />
          </NIcon>
          <span>
            {{
              dropHoverZone === "local"
                ? t("sftp.localPane.dropHint", { dir: localDir })
                : t("sftp.dropHint", { path: currentPath })
            }}
          </span>
        </div>
      </div>

      <!-- 独立窗口模式下不渲染面板头：标题由 SftpWindow 标题栏承担，避免双标题 -->
      <header v-if="!props.standalone" class="panel-header">
        <div class="drawer-title-wrap">
          <span class="drawer-title">{{ drawerTitle }}</span>
          <!-- v-if 必须放在 NTooltip 上：naive/vueuc 会把 trigger 槽里的注释 vnode
               flatten 掉，v-if=false 时槽变空数组，报 slot should have exactly one child -->
          <NTooltip v-if="elevated" placement="top">
            <template #trigger>
              <NTag type="warning" size="small" round :bordered="false">
                <template #icon>
                  <NIcon :size="12"><RiShieldCheckLine /></NIcon>
                </template>
                {{ elevatedBadgeLabel }}
              </NTag>
            </template>
            {{ elevatedBadgeTip }}
          </NTooltip>
        </div>
        <NSpace :size="6" align="center" :wrap="false">
          <!-- 停靠位置三连按钮：右/左/底部，当前停靠项高亮（primary） -->
          <NButton
            size="small"
            quaternary
            circle
            :type="dock === 'right' ? 'primary' : 'default'"
            :title="t('sftp.dock.right')"
            @click="setDock('right')"
          >
            <template #icon>
              <NIcon><RiLayoutRightLine /></NIcon>
            </template>
          </NButton>
          <NButton
            size="small"
            quaternary
            circle
            :type="dock === 'left' ? 'primary' : 'default'"
            :title="t('sftp.dock.left')"
            @click="setDock('left')"
          >
            <template #icon>
              <NIcon><RiLayoutLeftLine /></NIcon>
            </template>
          </NButton>
          <NButton
            size="small"
            quaternary
            circle
            :type="dock === 'bottom' ? 'primary' : 'default'"
            :title="t('sftp.dock.bottom')"
            @click="setDock('bottom')"
          >
            <template #icon>
              <NIcon><RiLayoutBottomLine /></NIcon>
            </template>
          </NButton>
          <NButton
            v-if="!props.standalone"
            size="small"
            quaternary
            circle
            :disabled="!props.sid"
            :title="t('sftp.openInNewWindow')"
            @click="openInStandaloneWindow"
          >
            <template #icon>
              <NIcon><RiExternalLinkLine /></NIcon>
            </template>
          </NButton>
          <NButton size="small" quaternary circle :title="t('sftp.close')" @click="onClose">
            <template #icon>
              <NIcon><RiCloseLine /></NIcon>
            </template>
          </NButton>
        </NSpace>
      </header>

      <div class="panel-body">
        <div v-if="!props.sid" class="empty-wrap">
          <NEmpty :description="t('sftp.needSession')" />
        </div>

        <div
          v-else
          class="sftp-body"
          @contextmenu="onBlankContextMenu"
          @mousedown.capture="activePane = 'remote'"
        >
          <!-- 双栏左右分栏：NSplit 分隔条可拖拽调宽（本地占比持久化）；
               单栏时禁用拖拽、左栏宽度归零，结构保持一致避免双份远程模板 -->
          <NSplit
            direction="horizontal"
            class="dual-split"
            :disabled="!dualPane"
            :size="dualPane ? splitSize : 0"
            :min="SPLIT_MIN"
            :max="SPLIT_MAX"
            :resize-trigger-size="dualPane ? 21 : 5"
            @mousedown.capture="onSplitMouseDownCapture"
            @update:size="onSplitSizeUpdate"
            @drag-end="persistSplitSize"
          >
            <template #1>
              <LocalPane
                v-if="dualPane"
                ref="localPaneRef"
                class="local-pane-slot"
                :dir="localDir"
                :sid="props.sid ?? ''"
                @mousedown="activePane = 'local'"
                @update:dir="persistLocalDir"
                @select="localSelectedFiles = $event"
                @transfer-up="onLocalUpload"
                @transfer-dir-up="onLocalDirUpload"
                @upload-selection="transferUp"
                @copy-started="downloadModalOpen = true"
                @close="toggleDualPane"
                @path-drop-outside="onLocalDropOutside"
              />
            </template>
            <template #2>
              <div class="remote-side">
          <div class="remote-pane" data-drop-zone="remote">
          <div class="path-bar">
            <span v-if="dualPane" class="pane-label">{{ t("sftp.remotePaneTitle") }}</span>
            <NButton
              size="small"
              quaternary
              circle
              :title="t('sftp.nav.back')"
              :disabled="!canBack || pathEditing"
              @click="goBack"
            >
              <template #icon>
                <NIcon><RiArrowLeftSLine /></NIcon>
              </template>
            </NButton>
            <NButton
              size="small"
              quaternary
              circle
              :title="t('sftp.nav.forward')"
              :disabled="!canForward || pathEditing"
              @click="goForward"
            >
              <template #icon>
                <NIcon><RiArrowRightSLine /></NIcon>
              </template>
            </NButton>
            <NButton
              size="small"
              quaternary
              circle
              :title="t('sftp.goUp')"
              :disabled="currentPath === '/'"
              @click="goUp"
            >
              <template #icon>
                <NIcon><RiArrowUpLine /></NIcon>
              </template>
            </NButton>
            <div class="address-bar">
              <NInput
                v-if="pathEditing"
                ref="pathInputRef"
                v-model:value="pathDraft"
                size="small"
                placeholder="/path/to/dir"
                class="address-input"
                @keydown="onPathKeydown"
                @blur="submitPathEdit"
              />
              <!-- 面包屑模式：每段可点击直达；点空白处切换为输入框 -->
              <div
                v-else
                class="address-display address-crumbs"
                tabindex="0"
                role="textbox"
                :title="t('sftp.clickToEditPath')"
                @click.self="startPathEdit"
                @keydown.enter.prevent="startPathEdit"
                @keydown.space.prevent="startPathEdit"
              >
                <span
                  v-for="(seg, i) in crumbs"
                  :key="seg.full"
                  class="crumb"
                  :class="{ active: i === crumbs.length - 1 }"
                  :title="seg.full"
                  @click.stop="void load(seg.full)"
                >{{ seg.name }}</span>
              </div>
            </div>
            <!-- 目录跟随开关：管地址栏行为（随绑定终端 cwd 跳动），紧邻地址栏；
                 全局开关在「设置→启动」，独立窗口无绑定终端（无 cwd 来源），不显示 -->
            <NButton
              v-if="!standalone"
              size="small"
              quaternary
              circle
              :type="startupStore.sftpCwdFollowEnabled ? 'primary' : 'default'"
              :title="startupStore.sftpCwdFollowEnabled ? t('sftp.followOn') : t('sftp.followOff')"
              :disabled="pathEditing"
              @click="toggleCwdFollow"
            >
              <template #icon>
                <NIcon><RiFocus3Line /></NIcon>
              </template>
            </NButton>
            <NPopover trigger="click" placement="bottom-end" :show-arrow="false">
              <template #trigger>
                <NButton
                  size="small"
                  quaternary
                  circle
                  :title="t('sftp.bookmarks.title')"
                  :disabled="pathEditing"
                >
                  <template #icon>
                    <NIcon><RiBookmark2Line /></NIcon>
                  </template>
                </NButton>
              </template>
              <div class="bm-pop">
                <!-- 收藏/取消收藏当前目录：星标从路径栏收进浮层，路径栏少一个图标 -->
                <button type="button" class="bm-add" @click="toggleBookmark">
                  <NIcon :size="14" :color="isBookmarked ? '#f1c27d' : undefined">
                    <RiStarFill v-if="isBookmarked" />
                    <RiStarLine v-else />
                  </NIcon>
                  <span>{{
                    isBookmarked ? t("sftp.bookmarks.remove") : t("sftp.bookmarks.add")
                  }}</span>
                </button>
                <div class="bm-section">{{ t("sftp.bookmarks.title") }}</div>
                <template v-if="bookmarks.length > 0">
                  <div v-for="b in bookmarks" :key="b.path" class="bm-item">
                    <span
                      class="bm-path"
                      role="button"
                      tabindex="0"
                      :title="b.path"
                      @click="void load(b.path)"
                      @keydown.enter.prevent="void load(b.path)"
                    >{{
                      b.path
                    }}</span>
                    <NButton
                      size="tiny"
                      quaternary
                      :title="t('common.delete')"
                      @click.stop="removeBookmark(b.path)"
                    >
                      <template #icon>
                        <NIcon :size="13"><RiDeleteBinLine /></NIcon>
                      </template>
                    </NButton>
                  </div>
                </template>
                <div v-else class="bm-empty">{{ t("sftp.bookmarks.empty") }}</div>
                <div class="bm-section">
                  <span class="bm-section-icon"><RiTimeLine /></span>
                  {{ t("sftp.bookmarks.recent") }}
                </div>
                <template v-if="recentPaths.length > 0">
                  <div
                    v-for="p in recentPaths.slice(0, 12)"
                    :key="p"
                    class="bm-item"
                  >
                    <span
                      class="bm-path"
                      role="button"
                      tabindex="0"
                      :title="p"
                      @click="void load(p)"
                      @keydown.enter.prevent="void load(p)"
                    >{{ p }}</span>
                  </div>
                </template>
                <div v-else class="bm-empty">{{ t("sftp.bookmarks.noRecent") }}</div>
              </div>
            </NPopover>
            <NButton
              size="small"
              quaternary
              circle
              :title="t('sftp.copyPath')"
              :disabled="pathEditing"
              @click="copyCurrentPath"
            >
              <template #icon>
                <NIcon><RiFileCopyLine /></NIcon>
              </template>
            </NButton>
            <NButton
              size="small"
              quaternary
              circle
              :title="showHidden ? t('sftp.hideHidden') : t('sftp.showHidden')"
              :disabled="pathEditing"
              @click="showHidden = !showHidden"
            >
              <template #icon>
                <NIcon>
                  <RiEyeOffLine v-if="showHidden" />
                  <RiEyeLine v-else />
                </NIcon>
              </template>
            </NButton>
            <NButton
              size="small"
              quaternary
              circle
              :title="t('sftp.refresh')"
              @click="refresh"
            >
              <template #icon>
                <NIcon><RiRefreshLine /></NIcon>
              </template>
            </NButton>
          </div>

          <div class="toolbar">
            <div class="toolbar-left">
              <NDropdown
                trigger="click"
                :options="newMenuOptions"
                @select="onNewSelect"
              >
                <NButton size="small" secondary>
                  <template #icon>
                    <NIcon><RiEditLine /></NIcon>
                  </template>
                  {{ t("sftp.newButton") }}
                </NButton>
              </NDropdown>
              <NUpload
                class="upload-trigger"
                multiple
                :show-file-list="false"
                :custom-request="customUpload"
                :disabled="!props.sid"
              >
                <NButton size="small" secondary>
                  <template #icon>
                    <NIcon><RiUploadCloudLine /></NIcon>
                  </template>
                  {{ t("sftp.uploadButton") }}
                </NButton>
              </NUpload>
              <NButton
                size="small"
                secondary
                :disabled="!props.sid"
                :title="t('sftp.uploadFolderTitle')"
                @click="triggerUploadFolder"
              >
                <template #icon>
                  <NIcon><RiFolderOpenLine /></NIcon>
                </template>
                {{ t("sftp.uploadFolderButton") }}
              </NButton>
              <NButton
                size="small"
                secondary
                :type="elevated ? 'warning' : 'default'"
                :loading="elevating"
                :disabled="!props.sid || bastionMode"
                :title="bastionMode ? t('sftp.elevate.bastionDisabled') : elevatedTitle"
                @click="toggleElevate"
              >
                <template #icon>
                  <NIcon><RiShieldCheckLine /></NIcon>
                </template>
                {{ elevated ? t("sftp.elevate.restore") : t("sftp.elevate.button") }}
              </NButton>
              <NDropdown
                trigger="click"
                :options="elevateMenuOptions"
                @select="onElevateMenuSelect"
              >
                <NButton
                  size="small"
                  secondary
                  :disabled="!props.sid || elevating || bastionMode"
                  :title="
                    bastionMode
                      ? t('sftp.elevate.bastionDisabled')
                      : t('sftp.elevate.asUserTitle')
                  "
                >
                  <template #icon>
                    <NIcon><RiArrowDownSLine /></NIcon>
                  </template>
                </NButton>
              </NDropdown>
              <input
                ref="folderInputRef"
                type="file"
                webkitdirectory
                directory
                multiple
                style="display: none"
                @change="onFolderInputChange"
              />
              <NButton
                size="small"
                secondary
                :type="dualPane ? 'primary' : 'default'"
                :title="t('sftp.localPane.toggleTitle')"
                @click="toggleDualPane"
              >
                <template #icon>
                  <NIcon><RiMacbookLine /></NIcon>
                </template>
                {{ t("sftp.localPane.toggleButton") }}
              </NButton>
            </div>
            <div class="toolbar-right">
              <NInput
                v-model:value="filterText"
                size="small"
                clearable
                :placeholder="t('sftp.filterPlaceholder')"
                class="filter-input"
              >
                <template #prefix>
                  <NIcon :size="14"><RiSearchLine /></NIcon>
                </template>
              </NInput>
              <NBadge
                class="badge-btn"
                :value="activeUploadCount"
                :show="activeUploadCount > 0"
                :max="99"
                type="info"
              >
                <NButton
                  size="small"
                  quaternary
                  circle
                  :title="t('sftp.uploadListTitle')"
                  @click="uploadModalOpen = true"
                >
                  <template #icon>
                    <NIcon><RiUploadCloudLine /></NIcon>
                  </template>
                </NButton>
              </NBadge>
              <NBadge
                class="badge-btn"
                :value="activeDownloadCount"
                :show="activeDownloadCount > 0"
                :max="99"
                type="info"
              >
                <NButton
                  size="small"
                  quaternary
                  circle
                  :title="t('sftp.downloadListTitle')"
                  @click="downloadModalOpen = true"
                >
                  <template #icon>
                    <NIcon><RiDownloadLine /></NIcon>
                  </template>
                </NButton>
              </NBadge>
            </div>
          </div>

          <div v-if="loadError" class="load-error-banner">
            <span class="load-error-text" :title="loadError">
              {{ t("sftp.message.loadFailed", { error: loadError }) }}
            </span>
            <NButton size="tiny" type="primary" secondary @click="refresh">
              {{ t("sftp.localPane.retry") }}
            </NButton>
            <NButton size="tiny" quaternary @click="loadError = null">
              {{ t("common.dismiss") }}
            </NButton>
          </div>

          <NSpin :show="loading" class="table-wrap" @click="onRemoteTableClick">
            <NDataTable
              size="small"
              remote
              :columns="columns"
              :data="displayFiles"
              :row-key="rowKey"
              :row-props="rowProps"
              :bordered="false"
              :single-line="false"
              flex-height
              class="file-table"
              @update:sorter="onRemoteSort"
              @unstable-column-resize="onColumnResize"
            />
          </NSpin>
          </div>
              </div>
            </template>
          </NSplit>

          <!-- 远程侧拖拽跟随标签。Teleport 到 body：本 aside 有 transform
               （开合动画），fixed 的包含块会变成它导致坐标漂移 -->
          <Teleport to="body">
            <div
              v-if="remoteDrag.dragging.value"
              class="drag-ghost"
              :style="{
                left: `${remoteDrag.ghostX.value}px`,
                top: `${remoteDrag.ghostY.value}px`,
              }"
            >
              {{
                dualPane
                  ? t("sftp.transferBar.dragGhost", { count: remoteDrag.dragCount.value })
                  : t("sftp.transferBar.dragGhostTerm", { count: remoteDrag.dragCount.value })
              }}
            </div>
          </Teleport>
        </div>

        <NDropdown
          trigger="manual"
          placement="bottom-start"
          :show="ctxMenuVisible"
          :options="ctxMenuOptions"
          :x="ctxMenuX"
          :y="ctxMenuY"
          @clickoutside="ctxMenuVisible = false"
          @select="onCtxMenuSelect"
        />

        <Transition name="ai-prompt-fade">
          <div
            v-if="aiPromptVisible"
            class="ai-prompt-popover"
            :style="{ left: `${aiPromptX}px`, top: `${aiPromptY}px` }"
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
                  class="ai-prompt-btn"
                  :aria-label="t('terminal.sendToAi')"
                  @click="submitAiPrompt"
                >
                  <NIcon :size="14">
                    <RiSendPlaneLine />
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
                  class="ai-prompt-btn"
                  :aria-label="t('common.close')"
                  @click="cancelAiPrompt"
                >
                  <NIcon :size="14">
                    <RiCloseLine />
                  </NIcon>
                </NButton>
              </template>
              {{ t('terminal.search.close') }}
            </NTooltip>
          </div>
        </Transition>

        <NModal
          v-model:show="uploadModalOpen"
          preset="card"
          :title="t('sftp.uploadListTitle')"
          style="width: 560px"
          :mask-closable="true"
          :draggable="true"
        >
          <template #header-extra>
            <NButton
              size="tiny"
              quaternary
              :disabled="finishedUploadCount === 0"
              @click="clearFinishedUploads"
            >
              <template #icon>
                <NIcon><RiDeleteBinLine /></NIcon>
              </template>
              {{ t("common.clearCompleted") }}
            </NButton>
          </template>
          <SftpUploadList :tasks="uploads" @cancel="cancelUpload" @retry="retryUpload" />
        </NModal>
        <NModal
          v-model:show="downloadModalOpen"
          preset="card"
          :title="t('sftp.downloadListTitle')"
          style="width: 560px"
          :mask-closable="true"
          :draggable="true"
        >
          <template #header-extra>
            <NButton
              size="tiny"
              quaternary
              :disabled="finishedDownloadCount === 0"
              @click="clearFinishedDownloads"
            >
              <template #icon>
                <NIcon><RiDeleteBinLine /></NIcon>
              </template>
              {{ t("common.clearCompleted") }}
            </NButton>
          </template>
          <SftpDownloadList :tasks="downloads" @cancel="cancelDownload" @retry="retryDownload" />
        </NModal>

        <PropsModal
          v-model:open="propsOpen"
          :sid="props.sid"
          :file="propsTarget"
          @saved="refresh()"
        />

        <MkdirDialog
          v-model:open="mkdirOpen"
          :mode="mkdirMode"
          :current-path="currentPath"
          @submit="onMkdirSubmit"
        />
        <RenameDialog
          v-model:open="renameOpen"
          :old-name="renameTarget?.file_name ?? ''"
          @submit="onRenameSubmit"
        />

        <FileEditor
          v-model:open="editorOpen"
          :sid="props.sid"
          :file="editorFile"
          @saved="onEditorSaved"
        />

        <FilePreview
          v-model:open="previewOpen"
          :sid="props.sid"
          :file="previewFile"
          @download="onDownload"
        />
      </div>
    </aside>
  </Teleport>
</template>

<style scoped>
.sftp-panel {
  position: fixed;
  top: var(--ashell-header-h);
  right: var(--ashell-activity-w, 0px);
  bottom: 0;
  background: var(--ashell-panel-bg);
  border-left: 1px solid var(--ashell-border);
  display: flex;
  flex-direction: column;
  z-index: 1000;
  user-select: text;
}

.sftp-panel.open {
  box-shadow: -8px 0 24px var(--ashell-shadow);
  /* 浮层抽屉永远盖在固定（停靠）面板之上：固定面板豁免互斥会与本浮层并存，
     刚打开的抽屉必须完整可见，不能被渲染序靠后的固定 AI 面板压住 */
  z-index: 1010;
}

/* 左停靠：贴左缘，分隔边与投影翻到右侧；收起向左平移（panelStyle） */
.sftp-panel.dock-left {
  right: auto;
  left: 0;
  border-left: none;
  border-right: 1px solid var(--ashell-border);
}

.sftp-panel.dock-left.open {
  box-shadow: 8px 0 24px var(--ashell-shadow);
}

/* 底部停靠：横向铺满（右缘仍让位活动栏），高度由 panelStyle 内联提供 */
.sftp-panel.dock-bottom {
  left: 0;
  top: auto;
  border-left: none;
  border-top: 1px solid var(--ashell-border);
}

.sftp-panel.dock-bottom.open {
  box-shadow: 0 -8px 24px var(--ashell-shadow);
}

/* 独立窗口模式：面板铺满窗口（顶部让位给窗口标题栏），无侧边阴影 */
.sftp-panel.standalone {
  left: 0;
  right: 0;
  width: auto;
  border-left: none;
}

.sftp-panel.standalone.open {
  box-shadow: none;
}

.sftp-panel.resizing {
  user-select: none;
}

.resize-handle {
  position: absolute;
  top: 0;
  left: -3px;
  width: 6px;
  height: 100%;
  cursor: col-resize;
  z-index: 1;
  background: transparent;
  transition: background 0.15s ease;
}

/* 左停靠：手柄在右缘；底部停靠：手柄移到顶缘（横向通条） */
.sftp-panel.dock-left .resize-handle {
  left: auto;
  right: -3px;
}

.sftp-panel.dock-bottom .resize-handle {
  top: -3px;
  left: 0;
  width: 100%;
  height: 6px;
  cursor: row-resize;
}

.resize-handle:hover,
.sftp-panel.resizing .resize-handle {
  background: color-mix(in srgb, var(--ashell-primary) 45%, transparent);
}

.drop-overlay {
  position: absolute;
  inset: 0;
  z-index: 10;
  display: flex;
  align-items: center;
  justify-content: center;
  background: color-mix(in srgb, var(--ashell-primary) 8%, transparent);
  border: 2px dashed color-mix(in srgb, var(--ashell-primary) 70%, transparent);
  pointer-events: none;
}

.drop-overlay-inner {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 16px 24px;
  border-radius: 8px;
  background: var(--ashell-panel-bg);
  color: var(--ashell-text-strong);
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  box-shadow: 0 4px 16px var(--ashell-shadow);
}

.panel-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: nowrap;
  gap: 8px;
  width: 100%;
  min-width: 0;
  /* 紧凑化：底部停靠时纵向空间昂贵，标题行只留最小呼吸感 */
  padding: 6px 12px;
  border-bottom: 1px solid var(--ashell-border-soft);
  flex-shrink: 0;
}

.panel-body {
  display: flex;
  flex-direction: column;
  flex: 1 1 auto;
  min-height: 0;
  padding: 8px 12px;
}

.drawer-title-wrap {
  display: flex;
  align-items: center;
  gap: 6px;
  flex: 1 1 auto;
  min-width: 0;
}

.drawer-title {
  flex: 0 1 auto;
  min-width: 0;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.panel-header :deep(.n-space) {
  flex-shrink: 0;
  flex-wrap: nowrap !important;
}

.empty-wrap {
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 240px;
}

.sftp-body {
  display: flex;
  flex-direction: column;
  flex: 1 1 auto;
  min-height: 0;
  height: 100%;
  gap: 10px;
}

/* 双栏分栏容器（NSplit）：占满 sftp-body，内部两栏均为横向 flex */
.dual-split {
  flex: 1 1 auto;
  min-height: 0;
}

.dual-split :deep(.n-split-pane-1),
.dual-split :deep(.n-split-pane-2) {
  display: flex;
  flex-direction: row;
  min-width: 0;
}

.local-pane-slot {
  flex: 1 1 auto;
  min-width: 0;
}

/* pane-2 内横向容器：远程栏 */
.remote-side {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
}

/* 分隔条：命中区向两侧加宽便于抓取；常态只是居中 1px 细线（与全局
   边框同色），悬停/拖动时加粗为主题色圆条，避免大色块破坏整体风格 */
.dual-split :deep(.n-split__resize-trigger-wrapper) {
  position: relative;
}

.dual-split :deep(.n-split__resize-trigger-wrapper)::after {
  content: "";
  position: absolute;
  top: 0;
  bottom: 0;
  left: -3px;
  right: -3px;
}

.dual-split :deep(.n-split__resize-trigger) {
  position: relative;
  background: transparent;
}

.dual-split :deep(.n-split__resize-trigger)::before {
  content: "";
  position: absolute;
  top: 0;
  bottom: 0;
  left: 50%;
  width: 1px;
  transform: translateX(-50%);
  border-radius: 1px;
  background: var(--ashell-border, rgba(255, 255, 255, 0.08));
  transition: width 0.15s ease, background-color 0.15s ease;
}

.dual-split :deep(.n-split__resize-trigger:hover),
.dual-split :deep(.n-split__resize-trigger--hover) {
  background: transparent;
}

.dual-split :deep(.n-split__resize-trigger:hover)::before,
.dual-split :deep(.n-split__resize-trigger--hover)::before {
  width: 3px;
  border-radius: 2px;
  background: var(--ashell-primary, #6d5ae8);
}

.drag-ghost {
  position: fixed;
  z-index: 9999;
  pointer-events: none;
  padding: 4px 10px;
  border-radius: 4px;
  background: var(--ashell-accent, #80b5ff);
  color: #fff;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  transform: translate(12px, 12px);
  box-shadow: 0 2px 8px rgba(0, 0, 0, 0.25);
  white-space: nowrap;
}

.remote-pane {
  display: flex;
  flex-direction: column;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  gap: 6px;
}

.path-bar {
  display: flex;
  align-items: center;
  flex-wrap: nowrap;
  gap: 6px;
  padding: 2px 0;
  min-width: 0;
}

/* 与 LocalPane 的 pane-label 同款式（双栏时两栏对称标识） */
.pane-label {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-muted);
  letter-spacing: 0.5px;
  flex-shrink: 0;
  white-space: nowrap;
}

.path-bar > .n-button {
  flex-shrink: 0;
}

.address-bar {
  flex: 1 1 auto;
  min-width: 0;
  display: flex;
  align-items: center;
}

.address-display {
  flex: 1 1 auto;
  min-width: 0;
  height: 28px;
  line-height: 28px;
  padding: 0 10px;
  border: 1px solid var(--ashell-border-soft);
  border-radius: 4px;
  background: var(--ashell-input-bg, transparent);
  font-family: var(--n-font-family-mono);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-strong);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  cursor: text;
  outline: none;
  transition: border-color 0.15s ease, background 0.15s ease;
}

.address-display:hover {
  border-color: var(--ashell-border);
}

.address-display:focus {
  border-color: color-mix(in srgb, var(--ashell-primary) 60%, transparent);
}

/* 面包屑变体：左对齐；宽度不足时前面的段按比例压缩成 …，
   当前段（active）不参与收缩，保证最深层级始终完整可见 */
.address-display.address-crumbs {
  display: flex;
  align-items: center;
  line-height: normal;
  cursor: default;
}

.crumb {
  flex: 0 1 auto;
  min-width: 36px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  padding: 2px 4px;
  border-radius: 3px;
  color: var(--ashell-text-strong);
}

.crumb:not(:first-child)::before {
  content: "›";
  margin-right: 6px;
  color: var(--ashell-text-subtle);
}

.crumb:hover {
  background: var(--ashell-row-hover, rgba(255, 255, 255, 0.06));
  color: var(--ashell-accent, #80b5ff);
}

.crumb.active {
  font-weight: 600;
  /* 当前目录段始终完整可见：不参与溢出压缩 */
  flex-shrink: 0;
}

/* 书签 + 最近访问浮层 */
.bm-pop {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 260px;
  max-width: 380px;
}

.bm-section {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  letter-spacing: 0.5px;
  color: var(--ashell-text-muted);
  margin: 8px 0 4px;
}

.bm-section:first-child {
  margin-top: 0;
}

.bm-section-icon {
  display: inline-flex;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
}

.bm-item {
  display: flex;
  align-items: center;
  gap: 4px;
  border-radius: 4px;
}

.bm-item:hover {
  background: var(--ashell-row-hover, rgba(255, 255, 255, 0.06));
}

.bm-path {
  flex: 1 1 auto;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--n-font-family-mono);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-strong);
  cursor: pointer;
  padding: 4px 2px 4px 6px;
}

.bm-path:hover {
  color: var(--ashell-accent, #80b5ff);
}

/* 键盘导航时的焦点指示（role="button" 的路径项） */
.bm-path:focus-visible {
  outline: 2px solid var(--ashell-primary, #6d5ae8);
  outline-offset: 1px;
  border-radius: 2px;
}

.bm-empty {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  padding: 4px 6px;
}

/* 浮层顶部"收藏/取消收藏当前目录"动作行（星标从路径栏收进浮层） */
.bm-add {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 6px;
  border-radius: 4px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-strong);
  cursor: pointer;
  /* 原生 button 重置：视觉与原 div 一致 */
  background: none;
  border: none;
  width: 100%;
  text-align: left;
  font-family: inherit;
}

.bm-add:focus-visible {
  outline: 2px solid var(--ashell-primary, #6d5ae8);
  outline-offset: 1px;
}

.bm-add:hover {
  background: var(--ashell-row-hover, rgba(255, 255, 255, 0.06));
  color: var(--ashell-accent, #80b5ff);
}

.filter-input {
  width: 170px;
}

.address-input {
  flex: 1 1 auto;
  min-width: 0;
}

.address-input :deep(.n-input__input-el) {
  font-family: var(--n-font-family-mono);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
}

.toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  flex-shrink: 0;
  min-width: 0;
  padding-bottom: 6px;
  border-bottom: 1px solid var(--ashell-border-soft);
}

.toolbar-left,
.toolbar-right {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: nowrap;
  min-width: 0;
}

/* 两侧都不收缩：宽度不足时右组经 wrap 整体换到第二行，
   而不是压缩左组导致按钮溢出垫到过滤框下层 */
.toolbar-left {
  flex-shrink: 0;
}

.toolbar-right {
  flex-shrink: 0;
  margin-left: auto;
}

.toolbar :deep(.n-upload) {
  display: inline-flex;
  width: auto;
  flex: 0 0 auto;
}

.toolbar :deep(.n-upload-trigger) {
  display: inline-flex;
  width: auto;
}

.badge-btn {
  display: inline-flex;
  align-items: center;
}

.badge-btn :deep(.n-badge-sup) {
  pointer-events: none;
}

/* 目录加载失败横幅：错误不随 toast 消失，带重试入口 */
.load-error-banner {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 10px;
  margin-bottom: 6px;
  border: 1px solid color-mix(in srgb, var(--ashell-danger) 35%, transparent);
  background: color-mix(in srgb, var(--ashell-danger) 8%, transparent);
  border-radius: 6px;
  flex-shrink: 0;
}

.load-error-text {
  flex: 1;
  min-width: 0;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-danger);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.table-wrap {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.table-wrap :deep(.n-spin-container),
.table-wrap :deep(.n-spin-content) {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.file-table {
  flex: 1 1 auto;
  min-height: 0;
}

.file-table :deep(.n-data-table) {
  height: 100%;
}

.file-table :deep(.n-data-table-tr) {
  cursor: pointer;
}

.file-table :deep(.n-data-table-tr.row-selected .n-data-table-td) {
  background-color: var(--ashell-row-selected, rgba(99, 153, 255, 0.16));
}

/* 剪切（待粘贴移动）的行：半透明提示“待移动”，仍须保持可读（过 AA） */
.file-table :deep(.n-data-table-tr.row-cut .n-data-table-td) {
  opacity: 0.65;
}

:deep(.name-cell) {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

:deep(.name-cell .name-text) {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: var(--ashell-text-strong);
}

.ai-prompt-popover {
  position: absolute;
  z-index: 1100;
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

.ai-prompt-btn {
  flex-shrink: 0;
}

.ai-prompt-fade-enter-active,
.ai-prompt-fade-leave-active {
  transition: opacity 120ms ease, transform 120ms ease;
}
.ai-prompt-fade-enter-from,
.ai-prompt-fade-leave-to {
  opacity: 0;
  transform: scale(0.8);
}
</style>
