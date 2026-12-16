<script setup lang="ts">
import {
  RiFlashlightLine,
  RiMenuLine,
  RiServerLine,
  RiSettings2Line,
  RiSideBarLine,
  RiTerminalBoxLine,
} from "@remixicon/vue";
import { computed, onErrorCaptured, provide, ref, watch, watchEffect } from "vue";
import {
  NConfigProvider,
  NMessageProvider,
  NDialogProvider,
  NNotificationProvider,
  NIcon,
  NButton,
  NSpace,
  zhCN,
  enUS,
  dateZhCN,
  dateEnUS,
} from "naive-ui";
import { useI18n } from "vue-i18n";
import { currentLocale } from "@/locales";

import TabBar from "@/components/TabBar.vue";
import HostsDrawer from "@/components/HostsDrawer.vue";
import TerminalView from "@/components/TerminalView.vue";
import AiAssistant from "@/components/AiAssistant.vue";
import AiWindow from "@/components/AiWindow.vue";
import ActivityBar from "@/components/ActivityBar.vue";
import SftpDrawer from "@/components/SftpDrawer.vue";
import SftpWindow from "@/components/SftpWindow.vue";
import LocalFilesDrawer from "@/components/LocalFilesDrawer.vue";
import WindowControls from "@/components/WindowControls.vue";
import HostInfoDrawer from "@/components/HostInfoDrawer.vue";
import HostInfoWindow from "@/components/HostInfoWindow.vue";
import ForwardDrawer from "@/components/ForwardDrawer.vue";
import TmuxDrawer from "@/components/TmuxDrawer.vue";
import TemplateDrawer from "@/components/TemplateDrawer.vue";
import TipWithKeys from "@/components/TipWithKeys.vue";
import SettingsModal from "@/components/settings/SettingsModal.vue";
import QuitConfirmModal from "@/components/QuitConfirmModal.vue";
import UpdateChecker from "@/components/UpdateChecker.vue";
import LoginGate from "@/components/LoginGate.vue";
import NotifyBridge from "@/components/NotifyBridge.vue";
import QuickConnectPalette from "@/components/QuickConnectPalette.vue";
import { isTauri } from "@/utils/platform";
import { buildTmuxSwitchCommand } from "@/utils/tmux";
import { installTauriDblclickGuard, onTitlebarDblclick } from "@/utils/titlebar";
import { installCrossWindowPathDropTarget, installFileDropBridge } from "@/composables/useFileDropBridge";
import { installDevtoolsShortcut } from "@/utils/devtools";
import { installSettingsSync } from "@/utils/settingsSync";
import { syncUiFontFromStorage } from "@/composables/useUiFont";
import { syncLocaleFromStorage } from "@/locales";
import {
  formatBinding,
  useKeybindingStore,
  type ShortcutActionId,
} from "@/stores/keybindings";
import { onBeforeUnmount } from "vue";
import { useApiStore } from "@/stores/api";
import { useTerminalStore } from "@/stores/terminal";
import { useStartupStore } from "@/stores/startup";
import { useTrayStore } from "@/stores/tray";
import { useTheme } from "@/composables/useTheme";
import { useLocalPtyCapable } from "@/composables/useLocalPtyCapable";
import {
  useTabs,
  HOST_SESSION_STATUS_KEY,
  type SplitDir,
  type SplitPaneIdx,
} from "@/composables/useTabs";
import { usePanels } from "@/composables/usePanels";
import { useWindowControls } from "@/composables/useWindowControls";
import { useGlobalShortcuts } from "@/composables/useGlobalShortcuts";
import { initWindowRounded } from "@/composables/useWindowRounded";

initWindowRounded();

const apiStore = useApiStore();
apiStore.init();

const terminalStore = useTerminalStore();
void terminalStore.loadSystemFonts();

const startupStore = useStartupStore();

const keybindingStore = useKeybindingStore();

// 本地终端可用性（Windows ConPTY 探测）：欢迎页「新建本地终端」入口置灰
const localPtyCapable = useLocalPtyCapable();

// 空态欢迎页的快捷键提示：从键位 store 动态读取，
// 跟随用户自定义键位与 mac/win 平台差异；绑定为空时返回空串（隐藏提示）
function bindingText(id: ShortcutActionId): string {
  return formatBinding(keybindingStore.getBinding(id)).join("+");
}

// AI daemon 预热的开关门控：启动偏好存于 localStorage，只有前端读得到。
// 开启助手（含启动即开启、设置里后来打开）时才拉起常驻进程；关闭时不预热，
// 不让不用 AI 的用户白担 ~50MB 常驻。首次 spawn 自带懒拉起兜底，此调用仅影响时机。
watch(
  () => startupStore.aiAssistantEnabled,
  (enabled) => {
    if (!enabled || !isTauri) return;
    void import("@tauri-apps/api/core").then(({ invoke }) =>
      invoke("prewarm_ai_daemon").catch(() => {
        /* 预热失败不致命：首次 spawn_sidecar 会再尝试 */
      }),
    );
  },
  { immediate: true },
);

// 托盘设置：启动即加载（顺带把界面语言同步给托盘菜单）
const trayStore = useTrayStore();
void trayStore.load();

// 全局错误边界：捕获子组件未处理的异常，避免白屏
onErrorCaptured((err, _instance, info) => {
  console.error("[AShell] uncaught component error:", err, "\ncomponent:", _instance?.$options?.name ?? "anonymous", "\ninfo:", info);
  return false;
});

const { t } = useI18n();

const naiveLocale = computed(() =>
  currentLocale.value === "zh-CN" ? zhCN : enUS,
);
const naiveDateLocale = computed(() =>
  currentLocale.value === "zh-CN" ? dateZhCN : dateEnUS,
);

const {
  themeMode,
  resolvedTheme,
  themeTitle,
  naiveTheme,
  themeOverrides,
  syncFromStorage: syncThemeFromStorage,
} = useTheme();

const {
  hostsOpen,
  tabs,
  activeTabKey,
  activeSftpTab,
  activeAiTab,
  activeTerminalTab,
  activeLocalTab,
  hasLocalTab,
  restoredTabKeys,
  terminalRefs,
  aiAssistantRef,
  setTerminalRef,
  openHost,
  openLocal,
  onTabBarNew,
  closeTab,
  reorderTabs,
  reconnectTab,
  disconnectTab,
  getSessionContent,
  duplicateTab,
  openInNewWindow,
  renameTab,
  closeOtherTabs,
  closeLeftTabs,
  closeRightTabs,
  onSidReady,
  onStatusChange,
  onTitleChange,
  onCwdChange,
  closeHostsIfOpen,
  toggleHosts,
  sendCommandToActive,
  hostSessionStatus,
  splitEnabled,
  splitDir,
  splitGrid,
  splitRatio,
  splitRatio2,
  splitPaneKeys,
  activateTab,
  focusPane,
  focusNextPane,
  disableSplit,
  splitTab,
  splitGridTab,
} = useTabs();

// ── 资源管理器右键「在 Ashell 中打开」──
// 以目录为 cwd 开一个本地终端标签（shell 留空走默认 shell 设置），标题用目录名。
// 首启走拉模式（launch_take_dir 一次性领取，避免后端 emit 早于前端挂监听的竞态）；
// 二次拉起走推模式（single-instance 回调只发主窗口）。独立窗口复用本组件，
// 但 take 语义保证只有先挂载的主窗口能领到首启目录。
function openDirInTab(dir: string) {
  const name = dir.split(/[\\/]/).filter(Boolean).pop() ?? dir;
  openLocal(undefined, undefined, { initialCwd: dir, title: name });
}

if (isTauri) {
  void import("@tauri-apps/api/core").then(({ invoke }) =>
    invoke<string | null>("launch_take_dir")
      .then((dir) => {
        if (dir) openDirInTab(dir);
      })
      .catch(() => {}),
  );
  void import("@tauri-apps/api/event").then(({ listen }) =>
    listen<string>("open-in-ashell", (e) => {
      if (typeof e.payload === "string" && e.payload) openDirInTab(e.payload);
    }).catch(() => {}),
  );
}

// ── 退出确认（托盘关闭策略为"退出应用"时的误触保护）──
// 本窗口的活动终端连接数推送给后端（主窗口与各独立终端窗口各报各的，
// 后端求和）；退出路径被后端拦截后经 tray-quit-confirm 事件唤起弹窗。
// 事件只发给主窗口，独立窗口虽复用本组件但收不到，不会重复弹。
const activeConnCount = computed(
  () =>
    tabs.value.filter(
      (t) => t.status === "connected" || t.status === "connecting",
    ).length,
);
watch(activeConnCount, (count) => {
  if (!isTauri) return;
  void import("@tauri-apps/api/core").then(({ invoke }) =>
    invoke("tray_report_active_connections", { count }).catch(() => {}),
  );
}, { immediate: true });

const quitConfirmOpen = ref(false);
const quitConfirmCount = ref(0);

if (isTauri) {
  void import("@tauri-apps/api/event").then(({ listen }) =>
    listen<number>("tray-quit-confirm", (e) => {
      quitConfirmCount.value = e.payload ?? 0;
      quitConfirmOpen.value = true;
    }).catch(() => {}),
  );
}

function onQuitResolve(
  action: "quit" | "hide" | "cancel",
  remember: boolean,
) {
  quitConfirmOpen.value = false;
  if (!isTauri || action === "cancel") return;
  void import("@tauri-apps/api/core").then(({ invoke }) =>
    invoke("tray_resolve_close", { action, remember })
      .then(() => {
        // hide + 记住会改写关闭策略，重新拉一次保持 store 与后端一致
        if (action === "hide") void trayStore.load();
      })
      .catch(() => {}),
  );
}

// 主机会话状态下发给主机树/卡片视图(状态点);HostsDrawer 中间层无需透传
provide(HOST_SESSION_STATUS_KEY, hostSessionStatus);

// ── 分屏布局（split view）──
// 每个包一层 .terminal-pane 绝对定位容器：未分屏时占满整个内容区（等价于
// 历史上 TerminalView 直接作为 .app-content 子元素），分屏时按方向与比例切分
// （双格 = 单条分隔条；四格 = 2×2 网格 + 竖横两条分隔条），分隔条是 8px 命中区
// 的细线。TerminalView 实例自带的 ResizeObserver 会在窗格几何变化时自动 fit
// 并把新行列发给后端，无需额外处理。

/** 分隔条总宽（px）：两侧窗格各让出一半，避免终端画布贴死。 */
const SPLIT_GAP = 8;
/** 窗格最小占比，拖拽与恢复时夹取。 */
const SPLIT_MIN_RATIO = 0.15;
const SPLIT_MAX_RATIO = 0.85;

const appContentRef = ref<HTMLDivElement | null>(null);

/** 当前布局的窗格槽数：双格 2，四格 4。 */
const splitSlotCount = computed(() => (splitGrid.value ? 4 : 2));

/** 当前实际可见的 tab key 集合（v-show 判定源）。 */
const visiblePaneKeys = computed<Set<string>>(() => {
  if (!splitEnabled.value) {
    return new Set(activeTabKey.value ? [activeTabKey.value] : []);
  }
  const s = new Set<string>();
  for (const k of splitPaneKeys.value) if (k) s.add(k);
  return s;
});

/** tab 所在窗格下标；不在任何窗格（隐藏）返回 -1。 */
function paneIndex(key: string): SplitPaneIdx | -1 {
  if (!splitEnabled.value) return activeTabKey.value === key ? 0 : -1;
  return (splitPaneKeys.value.indexOf(key) as SplitPaneIdx | -1) ?? -1;
}

/** 按窗格下标计算绝对定位几何（双格 0-1，四格 0-3 = 左上/右上/左下/右下）。 */
function paneStyleByIdx(idx: SplitPaneIdx): Record<string, string> {
  const gap = SPLIT_GAP / 2;
  if (splitGrid.value) {
    const x = `${(splitRatio.value * 100).toFixed(4)}%`;
    const y = `${(splitRatio2.value * 100).toFixed(4)}%`;
    const leftCol = idx % 2 === 0;
    const topRow = idx < 2;
    return {
      ...(leftCol
        ? { left: "0", width: `calc(${x} - ${gap}px)` }
        : { left: `calc(${x} + ${gap}px)`, right: "0" }),
      ...(topRow
        ? { top: "0", height: `calc(${y} - ${gap}px)` }
        : { top: `calc(${y} + ${gap}px)`, bottom: "0" }),
    };
  }
  const pct = `${(splitRatio.value * 100).toFixed(4)}%`;
  if (splitDir.value === "h") {
    return idx === 0
      ? { left: "0", top: "0", bottom: "0", width: `calc(${pct} - ${gap}px)` }
      : { left: `calc(${pct} + ${gap}px)`, top: "0", bottom: "0", right: "0" };
  }
  return idx === 0
    ? { left: "0", right: "0", top: "0", height: `calc(${pct} - ${gap}px)` }
    : { left: "0", right: "0", top: `calc(${pct} + ${gap}px)`, bottom: "0" };
}

/** 单个 tab 的窗格容器样式：隐藏 / 单窗格占满 / 分屏几何。 */
function paneStyle(key: string): Record<string, string> {
  if (!visiblePaneKeys.value.has(key)) return { display: "none" };
  if (!splitEnabled.value) {
    return { left: "0", right: "0", top: "0", bottom: "0" };
  }
  const idx = paneIndex(key);
  return idx >= 0 ? paneStyleByIdx(idx as SplitPaneIdx) : { display: "none" };
}

/** 空窗格（槽位为 null）下标；没有空窗格返回 -1。 */
const emptyPaneIdx = computed<SplitPaneIdx | -1>(() => {
  if (!splitEnabled.value) return -1;
  const idx = splitPaneKeys.value.findIndex((k) => k === null);
  return idx >= 0 && idx < splitSlotCount.value ? (idx as SplitPaneIdx) : -1;
});

/**
 * 点击窗格区域时切换焦点窗格。只有点在终端本体（.terminal-host）上才算
 * "进入这个窗格工作"——点在搜索条 / 命令建议等浮层上不切换，避免激活窗格
 * 时 TerminalView 的 rAF focus 把焦点从浮层输入框里抢走。
 */
function onPaneMousedown(key: string, e: MouseEvent) {
  const el = e.target as HTMLElement | null;
  if (!el || !el.closest(".terminal-host")) return;
  const idx = paneIndex(key);
  if (idx >= 0) focusPane(idx as SplitPaneIdx);
}

// ---- 分隔条拖拽（pointer capture：指针出界也持续跟踪，且不惊动 xterm）----
const splitDragging = ref(false);
/** 正在拖动的分隔条轴向：x = 竖条（调左右占比），y = 横条（调上下占比）。 */
const splitDragAxis = ref<"x" | "y">("x");

function onDividerPointerdown(e: PointerEvent, axis: "x" | "y") {
  if (!splitEnabled.value) return;
  e.preventDefault();
  splitDragging.value = true;
  splitDragAxis.value = axis;
  // pointer capture 让指针拖出条外仍持续跟踪；个别环境（无活动指针）会抛错，忽略
  try {
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  } catch {
    // ignore
  }
}

function onDividerPointermove(e: PointerEvent, axis: "x" | "y") {
  if (!splitDragging.value || !appContentRef.value) return;
  const rect = appContentRef.value.getBoundingClientRect();
  const clamp = (raw: number) =>
    Math.min(SPLIT_MAX_RATIO, Math.max(SPLIT_MIN_RATIO, raw));
  if (axis === "x") {
    splitRatio.value = clamp((e.clientX - rect.left) / rect.width);
  } else if (splitGrid.value) {
    // 四分屏的横条调独立的比例（splitRatio2），双格横条仍调 splitRatio
    splitRatio2.value = clamp((e.clientY - rect.top) / rect.height);
  } else {
    splitRatio.value = clamp((e.clientY - rect.top) / rect.height);
  }
}

function onDividerPointerup(e: PointerEvent) {
  if (!splitDragging.value) return;
  splitDragging.value = false;
  try {
    (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
  } catch {
    // ignore
  }
}

// 拖拽期间锁定光标与文本选区，松开后还原
watch(splitDragging, (v) => {
  document.body.style.cursor = v
    ? splitDragAxis.value === "x"
      ? "col-resize"
      : "row-resize"
    : "";
  document.body.style.userSelect = v ? "none" : "";
});

const splitRatioPct = computed(() => `${(splitRatio.value * 100).toFixed(4)}%`);
const splitRatio2Pct = computed(() =>
  `${(splitRatio2.value * 100).toFixed(4)}%`,
);

/** TabBar 右键菜单分屏入口（事件参数为 tab key 在前）。 */
function onTabSplit(key: string, dir: SplitDir) {
  splitTab(dir, key);
}

function onTabSplitGrid(key: string) {
  splitGridTab(key);
}

const {
  aiOpen,
  sftpOpen,
  hostInfoOpen,
  forwardOpen,
  tmuxOpen,
  templateOpen,
  localFilesOpen,
  settingsOpen,
  activityBarVisible,
  toggleAi,
  toggleSftp,
  toggleHostInfo,
  toggleForward,
  toggleTmux,
  toggleTemplate,
  toggleLocalFiles,
  toggleSettings,
  toggleActivityBar,
  onSendToAi,
  onSftpSendToAi,
} = usePanels(activeSftpTab, activeAiTab, activeTerminalTab, aiAssistantRef, activeLocalTab, hasLocalTab);

// ── 设置弹窗入口 ──
//
// 全部入口（顶栏齿轮 / 空状态 / ⌘, / AI 引导卡「添加供应商」）统一打开主窗口
// 内的设置弹窗（支持拖动移动与拖拽缩放，见 settings/SettingsModal.vue）。
// ⌘, 走 usePanels 的 toggleSettings 开关语义；深链 tab 经 settingsInitialTab
// 定位，关闭后清掉，下次打开恢复「记住上次分区」的默认行为。
const settingsInitialTab = ref<string | undefined>(undefined);

function openSettings(opts: { tab?: string } = {}) {
  settingsInitialTab.value = opts.tab;
  settingsOpen.value = true;
}

// ── 供应商管理入口（设置弹窗「模型供应商」分区）──
//
// 顶栏独立按钮已移除：引导卡片「添加供应商」与全局快捷键统一打开设置弹窗
// 并定位到该分区。
function openProvidersInSettings() {
  openSettings({ tab: "ai-providers" });
}

// ⌘⇧M 开关语义：已开且停在供应商分区则关闭，否则打开并跳过去
function toggleProvidersInSettings() {
  if (settingsOpen.value && settingsInitialTab.value === "ai-providers") {
    settingsOpen.value = false;
    settingsInitialTab.value = undefined;
    return;
  }
  openProvidersInSettings();
}

watch(settingsOpen, (open) => {
  if (!open) settingsInitialTab.value = undefined;
});

// 独立窗口：由 openSftpInNewWindow / openAiInNewWindow / openHostInfoInNewWindow
// 创建，URL 带 newwin=1&kind=sftp|ai|hostinfo。走完整 App 实例
// （providers/api init/theme），但只渲染对应 solo 布局。
const launchParams = new URLSearchParams(window.location.search);
const soloKind = launchParams.get("newwin") === "1" ? launchParams.get("kind") : null;
const soloSftp = soloKind === "sftp";
const soloAi = soloKind === "ai";
const soloHostInfo = soloKind === "hostinfo";

// 活动栏宽度挂 documentElement：内容区让位计算与右侧抽屉（SFTP / 本地文件 /
// 模板等，均 Teleport 到 body）共用同一变量。此前挂在 .app-root 上，Teleport
// 出去的抽屉读不到（回退 0px），会盖住活动栏；固定停靠的抽屉还会与终端之间
// 露出一条活动栏宽度的空隙。solo 独立窗口无活动栏，恒为 0。
watchEffect(() => {
  const w =
    !soloSftp && !soloAi && !soloHostInfo && tabs.value.length > 0 && activityBarVisible.value
      ? "44px"
      : "0px";
  document.documentElement.style.setProperty("--ashell-activity-w", w);
});
onBeforeUnmount(() => {
  document.documentElement.style.setProperty("--ashell-activity-w", "0px");
});

const { isMac, toggleMaximize } = useWindowControls(terminalRefs, activeTabKey);

// 标题栏双击守卫：deep 拖拽区上的多次点击（双击/三击）不再走 Tauri 内建脚本
// （macOS 原生路径依赖 mouseup 像级同位，触控板轻点经常不触发），统一由头部
// @dblclick → onTitlebarDblclick 处理；App.vue 同时是 solo 独立窗口的根组件，
// 守卫按文档只装一次，对没有 deep 区域的 solo 窗口无影响
installTauriDblclickGuard();

// OS 拖文件到终端 → 填充路径（监听 tauri://drag-drop 拿真实路径后按落点派发，
// 主窗口与所有 solo 弹窗共用本组件，一处安装覆盖全部）
installFileDropBridge();

// SFTP 独立窗口行拖出窗口 → 广播路径，主窗口按屏幕落点派发到终端填充。
// 每个窗口都装：solo 窗口无终端，落点判定必然为空，天然无副作用
void installCrossWindowPathDropTarget();

// ── 跨窗口设置重放 ──
// 主窗口设置弹窗改动落盘并广播（ashell:settings-changed）后，solo 独立
// 窗口（SFTP/AI/主机信息）在本组件的这份监听里重读 localStorage 重放
// 外观簇：主题/强调色/界面字体与缩放/窗口效果与壁纸/语言/快捷键。每个
// 窗口都装；origin 过滤防自环，重放全部走直赋值入口，不会再广播（见
// utils/settingsSync 的防自环约定）。
void installSettingsSync(() => {
  syncThemeFromStorage();
  syncUiFontFromStorage();
  syncLocaleFromStorage();
  useKeybindingStore().reload();
  useTerminalStore().reloadWindowAppearance();
});

// SFTP 面板右键目录 -> 当前终端 cd 到该目录（sendCommand 自动补 \r 执行）
function onSftpOpenTerminalHere(path: string) {
  sendCommandToActive(`cd '${path.replace(/'/g, `'\\''`)}'`)
}

// tmux 会话面板「接入」：向当前终端注入 switch-client（已在 tmux 内时瞬时
// 切换）或 attach（裸 shell），不新建 SSH 连接；命令组装与一期共用同一套
// 会话名转义规则（utils/tmux.ts）
function onTmuxAttach(name: string) {
  sendCommandToActive(buildTmuxSwitchCommand(name));
}

// 本地文件抽屉右键"在终端中打开"：按绑定本地终端的 shell 生成对应语法的 cd
// 命令（PowerShell/cmd/POSIX 的引号规则不同），发送给抽屉绑定的那个本地 tab
// ——即使活动 tab 已切到别处（固定停靠的抽屉），也始终作用于它跟随的终端。
function onLocalOpenInTerminal(path: string) {
  const tab = activeLocalTab.value;
  if (!tab) return;
  const shell = tab.shell ?? "auto";
  const cmd =
    shell === "cmd"
      ? `cd /d "${path}"`
      : shell === "bash" ||
          shell === "git-bash" ||
          shell === "zsh" ||
          shell === "sh" ||
          shell === "fish"
        ? `cd '${path.replace(/'/g, `'\\''`)}'`
        : `cd '${path.replace(/'/g, "''")}'`;
  terminalRefs.get(tab.key)?.sendCommand(cmd);
}

// 开发者模式快捷键：F12 / Ctrl+Shift+I 切换 WebView 开发者工具
// （开关在 设置-通用-开发者选项；Web 形态内部自动跳过）
installDevtoolsShortcut();

// ── 快速连接面板（Ctrl/Cmd+Shift+K）──
// 居中浮层不参与抽屉互斥，状态留在 App 局部即可
const quickConnectOpen = ref(false);
function toggleQuickConnect() {
  quickConnectOpen.value = !quickConnectOpen.value;
}

// ⌘, / ⌘⇧M 等面板快捷键统一在 useGlobalShortcuts 安装：主窗口与 solo
// 独立窗口共用本组件，各自实例独立监听。
useGlobalShortcuts({
  isMac,
  tabs,
  activeTabKey,
  openLocal,
  closeTab,
  toggleHosts,
  toggleQuickConnect,
  toggleSettings,
  toggleAi,
  toggleSftp,
  toggleAiProviders: toggleProvidersInSettings,
  toggleHostInfo,
  toggleForward,
  toggleTemplate,
  toggleActivityBar,
  splitRight: () => splitTab("h"),
  splitDown: () => splitTab("v"),
  splitGrid: () => splitGridTab(),
  splitClose: disableSplit,
  focusNextPane,
});

// ── Web 形态浏览器保护 ──
if (!isTauri) {
  const keybindingStore = useKeybindingStore();

  // 1) 有活跃终端会话时，刷新/关闭弹浏览器原生确认（含 Ctrl+W / Cmd+R 触发的场景，
  //    两者无法从 keydown 层面阻止，beforeunload 是唯一防线）
  const onBeforeUnload = (e: BeforeUnloadEvent) => {
    if (
      tabs.value.some((t) => t.status === "connected" || t.status === "connecting")
    ) {
      e.preventDefault();
      e.returnValue = "";
    }
  };
  window.addEventListener("beforeunload", onBeforeUnload);

  // 2) 终端常用但浏览器会抢的组合键：捕获阶段取消浏览器默认行为。
  //    preventDefault 不会阻断事件传播，xterm 与应用自身快捷键照常收到按键。
  //    浏览器硬保留（无法拦截）的 Ctrl/Cmd+W/T/N 由上面的 beforeunload 兜底。
  const GUARD_KEYS = new Set([
    "s", // 保存页面（终端流控 XOFF）
    "p", // 打印
    "o", // 打开文件
    "d", // 书签（终端 EOF/注销）
    "u", // 查看源码（终端删除到行首）
    "r", // 刷新（终端反向搜索；误触刷新会丢全部会话）
    "g", // 快速查找
    "k", // 搜索栏（终端删除到行尾）
    "b", // 书签栏（tmux 前缀）
    "h", // 历史记录（终端退格）
    "f", // 页内查找（应用有终端搜索）
    "j", // 下载列表
    "t", // 新标签（部分浏览器可拦截）
    "n", // 新窗口（同上）
    "w", // 关标签（Firefox 可拦截，Chrome 由 beforeunload 兜底）
  ]);
  const GUARD_FKEYS = new Set(["F1", "F3", "F5", "F6", "F7", "F10"]);
  const onGuardKey = (e: KeyboardEvent) => {
    if (keybindingStore.recording) return;
    // Ctrl+Shift+B = 活动栏开关（panel.activityBar 默认键位），web 版 Chrome
    // 同键是书签栏开关——特判防下浏览器默认，放行后 useGlobalShortcuts
    // 照常收到并处理面板开关（guard 只 preventDefault 不阻断传播）
    if (e.ctrlKey && e.shiftKey && !e.altKey && !e.metaKey && e.key.toLowerCase() === "b") {
      e.preventDefault();
      return;
    }
    if (e.shiftKey) return; // 其余 Shift 组合多为浏览器窗口功能，终端场景少用
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    if (
      (e.ctrlKey || e.metaKey || e.altKey) &&
      (GUARD_KEYS.has(key) || (e.ctrlKey && GUARD_FKEYS.has(key)))
    ) {
      e.preventDefault();
    }
  };
  window.addEventListener("keydown", onGuardKey, { capture: true });

  onBeforeUnmount(() => {
    window.removeEventListener("beforeunload", onBeforeUnload);
    window.removeEventListener("keydown", onGuardKey, { capture: true });
  });
}
</script>

<template>
  <NConfigProvider :theme="naiveTheme" :theme-overrides="themeOverrides" :locale="naiveLocale" :date-locale="naiveDateLocale">
    <NMessageProvider>
      <NDialogProvider>
        <NNotificationProvider>
          <NotifyBridge />
          <LoginGate>
            <UpdateChecker v-if="isTauri && !soloSftp && !soloAi && !soloHostInfo" />
            <SftpWindow v-if="soloSftp" />
            <AiWindow v-else-if="soloAi" />
            <HostInfoWindow v-else-if="soloHostInfo" />
            <div v-else class="app-root">
              <!-- 毛玻璃浓度色罩：原生毛玻璃（Windows 的 Acrylic 走 DWM 系统背景
                   路径不接受自定义色罩，macOS 的 UnderWindowBackground 同样无浓度
                   参数），浓度统一由这层 DOM 色罩控制（透明度 = 磨砂浓度滑杆）。
                   置于壁纸层之下：设壁纸时壁纸作为底层背景盖住色罩，与历史行为一致。 -->
              <div
                v-if="terminalStore.windowBlur"
                class="acrylic-tint-layer"
                :style="{ opacity: String(terminalStore.acrylicTint) }"
              />
              <div
                v-if="terminalStore.wallpaperUrl"
                class="wallpaper-layer"
                :style="{
                  backgroundImage: `url(${terminalStore.wallpaperUrl})`,
                  opacity: 'var(--ashell-wallpaper-opacity, 1)',
                }"
              />
              <!-- deep：整条子树可拖拽（可交互元素与 ="false" 区域自动排除）；双击最大化
                   统一走 onTitlebarDblclick，内建脚本的原生路径已被守卫拦下不叠加 -->
              <header
                class="app-header"
                data-tauri-drag-region="deep"
                @dblclick="onTitlebarDblclick($event, toggleMaximize)"
              >
                <WindowControls v-if="isMac && isTauri" />
                <div v-if="!isMac || !isTauri" class="brand">
                  <div class="brand-logo">
                    <img src="/icon.png" alt="AShell" />
                  </div>
                  <span class="brand-name">AShell</span>
                </div>
                <TipWithKeys action="panel.hosts">
                  <template #trigger>
                    <NButton
                      quaternary
                      circle
                      size="small"
                      class="collapse-btn"
                      data-tauri-drag-region="false"
                      @click="hostsOpen = !hostsOpen"
                    >
                      <template #icon>
                        <NIcon :size="16"><RiMenuLine /></NIcon>
                      </template>
                    </NButton>
                  </template>
                  {{ hostsOpen ? t("app.hideHosts") : t("app.showHosts") }}
                </TipWithKeys>
                <div class="tabs-wrap" data-tauri-drag-region="false">
                  <TabBar
                    :tabs="tabs"
                    :active-key="activeTabKey"
                    :split-enabled="splitEnabled"
                    :split-grid="splitGrid"
                    :get-session-content="getSessionContent"
                    @update:active-key="activateTab"
                    @close="closeTab"
                    @new="onTabBarNew"
                    @reorder="reorderTabs"
                    @reconnect="reconnectTab"
                    @disconnect="disconnectTab"
                    @duplicate="duplicateTab"
                    @rename="renameTab"
                    @close-others="closeOtherTabs"
                    @close-left="closeLeftTabs"
                    @close-right="closeRightTabs"
                    @open-in-new-window="openInNewWindow"
                    @split="onTabSplit"
                    @split-grid="onTabSplitGrid"
                    @split-close="disableSplit"
                  />
                </div>
                <nav class="drag-spacer" />
                <NSpace
                  :size="8"
                  align="center"
                  class="header-actions"
                  data-tauri-drag-region="false"
                >
                  <TipWithKeys v-if="tabs.length > 0" action="panel.activityBar">
                    <template #trigger>
                      <NButton
                        circle
                        quaternary
                        size="small"
                        :type="activityBarVisible ? 'primary' : 'default'"
                        :aria-label="activityBarVisible ? t('app.hideSidebar') : t('app.showSidebar')"
                        @click="activityBarVisible = !activityBarVisible"
                      >
                        <template #icon>
                          <NIcon :size="16"><RiSideBarLine /></NIcon>
                        </template>
                      </NButton>
                    </template>
                    {{ activityBarVisible ? t("app.hideSidebar") : t("app.showSidebar") }}
                  </TipWithKeys>
                  <TipWithKeys action="panel.settings">
                    <template #trigger>
                      <NButton
                        circle
                        quaternary
                        size="small"
                        :aria-label="t('app.settings')"
                        @click="openSettings()"
                      >
                        <template #icon>
                          <NIcon :size="16"><RiSettings2Line /></NIcon>
                        </template>
                      </NButton>
                    </template>
                    {{ t("app.settings") }}
                  </TipWithKeys>
                </NSpace>
                <WindowControls v-if="!isMac && isTauri" />
              </header>

              <div
                ref="appContentRef"
                class="app-content"
                :style="{
                  top: 'var(--ashell-header-h)',
                  left: 'var(--ashell-hosts-width, 0px)',
                  right:
                    'calc(var(--ashell-activity-w, 0px) + var(--ashell-local-files-w, 0px) + var(--ashell-ai-w, 0px))',
                  bottom: 0,
                }"
                @mousedown="closeHostsIfOpen"
              >
                <div
                  v-for="tab in tabs"
                  :key="tab.key"
                  class="terminal-pane"
                  :style="paneStyle(tab.key)"
                  @mousedown.capture="onPaneMousedown(tab.key, $event)"
                >
                  <TerminalView
                    :ref="(el) => setTerminalRef(tab.key, el)"
                    :tab="tab"
                    :active="tab.key === activeTabKey"
                    :auto-connect="
                      !restoredTabKeys.has(tab.key) ||
                      startupStore.autoConnectRememberedTabs
                    "
                    @sid-ready="onSidReady"
                    @status-change="onStatusChange"
                    @title-change="onTitleChange"
                    @cwd-change="onCwdChange"
                    @send-to-ai="onSendToAi"
                    @close-tab="closeTab"
                  />
                </div>
                <!-- 分屏时的空窗格占位：点击聚焦该窗格，随后点标签页即在此打开 -->
                <div
                  v-if="emptyPaneIdx !== -1"
                  class="terminal-pane pane-placeholder"
                  :style="paneStyleByIdx(emptyPaneIdx)"
                  @mousedown="focusPane(emptyPaneIdx)"
                >
                  <NIcon :size="40" depth="3"><RiTerminalBoxLine /></NIcon>
                  <p>{{ t("app.splitPane.empty") }}</p>
                </div>
                <!-- 双格分隔条：8px 命中区，视觉上是一条 1px 线 -->
                <div
                  v-if="splitEnabled && !splitGrid"
                  class="split-divider"
                  :class="{
                    'dir-h': splitDir === 'h',
                    'dir-v': splitDir === 'v',
                    dragging: splitDragging,
                  }"
                  :style="
                    splitDir === 'h' ? { left: splitRatioPct } : { top: splitRatioPct }
                  "
                  @pointerdown="onDividerPointerdown($event, splitDir === 'h' ? 'x' : 'y')"
                  @pointermove="onDividerPointermove($event, splitDir === 'h' ? 'x' : 'y')"
                  @pointerup="onDividerPointerup"
                  @pointercancel="onDividerPointerup"
                />
                <!-- 四分屏（2×2）的分隔条：竖横各一条，各自调一个比例 -->
                <div
                  v-if="splitEnabled && splitGrid"
                  class="split-divider dir-h"
                  :class="{ dragging: splitDragging && splitDragAxis === 'x' }"
                  :style="{ left: splitRatioPct }"
                  @pointerdown="onDividerPointerdown($event, 'x')"
                  @pointermove="onDividerPointermove($event, 'x')"
                  @pointerup="onDividerPointerup"
                  @pointercancel="onDividerPointerup"
                />
                <div
                  v-if="splitEnabled && splitGrid"
                  class="split-divider dir-v"
                  :class="{ dragging: splitDragging && splitDragAxis === 'y' }"
                  :style="{ top: splitRatio2Pct }"
                  @pointerdown="onDividerPointerdown($event, 'y')"
                  @pointermove="onDividerPointermove($event, 'y')"
                  @pointerup="onDividerPointerup"
                  @pointercancel="onDividerPointerup"
                />
                <div v-if="tabs.length === 0" class="empty-state">
                  <div class="empty-hero">
                    <div class="empty-logo"><img src="/icon-nobg.png" alt="AShell" /></div>
                    <div>
                      <div class="empty-title">{{ t("app.emptyState.welcome") }}</div>
                      <div class="empty-tagline">{{ t("app.emptyState.tagline") }}</div>
                    </div>
                  </div>
                  <div class="empty-section">
                    <div class="empty-section-title">
                      <span>{{ t("app.emptyState.startTitle") }}</span>
                    </div>
                    <button
                      type="button"
                      class="empty-row"
                      data-testid="empty-new-local"
                      :disabled="!localPtyCapable"
                      :title="localPtyCapable ? undefined : t('terminal.fatalCodes.conpty_unsupported')"
                      @click="openLocal()"
                    >
                      <NIcon :size="16"><RiTerminalBoxLine /></NIcon>
                      <span class="empty-row-label">{{ t("app.emptyState.openLocal") }}</span>
                      <span class="empty-row-keys">{{ bindingText("tab.new") }}</span>
                    </button>
                    <button
                      type="button"
                      class="empty-row"
                      data-testid="empty-open-hosts"
                      @click="hostsOpen = true"
                    >
                      <NIcon :size="16"><RiServerLine /></NIcon>
                      <span class="empty-row-label">{{ t("app.emptyState.openHosts") }}</span>
                      <span class="empty-row-keys">{{ bindingText("panel.hosts") }}</span>
                    </button>
                    <button
                      type="button"
                      class="empty-row"
                      data-testid="empty-quick-connect"
                      @click="quickConnectOpen = true"
                    >
                      <NIcon :size="16"><RiFlashlightLine /></NIcon>
                      <span class="empty-row-label">{{ t("app.emptyState.quickConnect") }}</span>
                      <span class="empty-row-keys">{{ bindingText("panel.quickConnect") }}</span>
                    </button>
                    <button
                      type="button"
                      class="empty-row"
                      data-testid="empty-open-settings"
                      @click="openSettings()"
                    >
                      <NIcon :size="16"><RiSettings2Line /></NIcon>
                      <span class="empty-row-label">{{ t("app.emptyState.settings") }}</span>
                      <span class="empty-row-keys">{{ bindingText("panel.settings") }}</span>
                    </button>
                  </div>
                </div>
              </div>

              <ActivityBar
                v-if="tabs.length > 0 && activityBarVisible"
                :tabs="tabs"
                :active-key="activeTabKey"
                :sftp-open="sftpOpen"
                :host-info-open="hostInfoOpen"
                :forward-open="forwardOpen"
                :tmux-open="tmuxOpen"
                :ai-open="aiOpen"
                :template-open="templateOpen"
                :local-files-open="localFilesOpen"
                :ai-enabled="startupStore.aiAssistantEnabled"
                :has-active-session="!!activeSftpTab"
                :has-terminal-session="!!activeTerminalTab"
                :has-ai-session="!!activeAiTab"
                :has-local-terminal="!!activeLocalTab"
                @toggle-sftp="toggleSftp"
                @toggle-host-info="toggleHostInfo"
                @toggle-forward="toggleForward"
                @toggle-tmux="toggleTmux"
                @toggle-ai="toggleAi"
                @toggle-template="toggleTemplate"
                @toggle-local-files="toggleLocalFiles"
              />

              <HostsDrawer v-model:open="hostsOpen" @open-host="openHost" />
              <QuickConnectPalette
                v-model:open="quickConnectOpen"
                @open-host="openHost"
              />
              <LocalFilesDrawer
                v-model:open="localFilesOpen"
                :cwd="activeLocalTab?.cwd ?? ''"
                :tab-title="activeLocalTab?.title"
                @open-in-terminal="onLocalOpenInTerminal"
              />
              <SftpDrawer
                v-model:open="sftpOpen"
                :sid="activeSftpTab?.sid ?? null"
                :host-name="activeSftpTab?.title"
                :host-addr="activeSftpTab?.hostInfo?.addr"
                :host-id="activeSftpTab?.hostId ?? null"
                :cwd="activeSftpTab?.cwd ?? ''"
                @send-to-ai="onSftpSendToAi"
                @open-terminal-here="onSftpOpenTerminalHere"
              />
              <HostInfoDrawer
                v-model:open="hostInfoOpen"
                :sid="activeSftpTab?.sid ?? null"
                :host-name="activeSftpTab?.title"
                :host-icon="activeSftpTab?.icon ?? null"
                :host-info="activeSftpTab?.hostInfo"
              />
              <ForwardDrawer
                v-model:open="forwardOpen"
                :sid="activeSftpTab?.sid ?? null"
                :host-name="activeSftpTab?.title"
              />
              <TmuxDrawer
                v-model:open="tmuxOpen"
                :sid="activeSftpTab?.sid ?? null"
                :host-id="activeSftpTab?.hostId ?? null"
                :host-name="activeSftpTab?.title"
                @attach="onTmuxAttach"
              />
              <TemplateDrawer
                v-model:open="templateOpen"
                @run="sendCommandToActive"
              />
              <AiAssistant
                v-if="startupStore.aiAssistantEnabled"
                ref="aiAssistantRef"
                v-model:open="aiOpen"
                :sid="activeAiTab?.sid ?? null"
                :host-name="activeAiTab?.title ?? null"
                @open-providers="openProvidersInSettings"
              />

              <SettingsModal
                v-model:open="settingsOpen"
                v-model:theme-mode="themeMode"
                :resolved-theme="resolvedTheme"
                :theme-title="themeTitle"
                :initial-tab="settingsInitialTab"
              />

              <QuitConfirmModal
                v-model:show="quitConfirmOpen"
                :count="quitConfirmCount"
                :can-hide="trayStore.enabled"
                @resolve="onQuitResolve"
              />
            </div>
          </LoginGate>
        </NNotificationProvider>
      </NDialogProvider>
    </NMessageProvider>
  </NConfigProvider>
</template>

<style scoped>
.app-root {
  height: 100vh;
  width: 100vw;
  background: var(--ashell-bg);
  position: relative;
}

.wallpaper-layer {
  position: absolute;
  inset: 0;
  background-size: cover;
  background-position: center;
  background-repeat: no-repeat;
  z-index: 0;
  pointer-events: none;
}

/* 毛玻璃浓度色罩（见模板内注释）：盖在亚克力原生效果之上、壁纸与内容之下 */
.acrylic-tint-layer {
  position: absolute;
  inset: 0;
  background: var(--ashell-bg-solid, #131316);
  z-index: 0;
  pointer-events: none;
}

/* 头部与终端内容区同色（--ashell-bg）：激活标签的连通面板需要与下方
   画布无缝衔接，渐变分隔的"色带感"已随标签栏重构一并移除 */
.app-header {
  height: var(--ashell-header-h);
  display: flex;
  align-items: center;
  padding: 0 12px;
  gap: 8px;
  position: relative;
  background: var(--ashell-bg);
  border-bottom: 1px solid var(--ashell-border);
  z-index: 10;
}

.collapse-btn {
  color: var(--ashell-text-muted);
  flex-shrink: 0;
}

.brand {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
  padding: 0 4px;
}

.brand-logo {
  width: 24px;
  height: 24px;
  border-radius: 6px;
  display: flex;
  align-items: center;
  justify-content: center;
}

.brand-logo img {
  width: 100%;
  height: 100%;
  object-fit: contain;
}

.brand-name {
  font-weight: 600;
  font-size: calc(14px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-strong);
  letter-spacing: 0.5px;
}

.tabs-wrap {
  flex: 0 1 auto;
  min-width: 0;
  align-self: stretch;
  display: flex;
  align-items: stretch;
}

.drag-spacer {
  flex: 1;
  height: 100%;
  min-width: 0;
  -webkit-app-region: no-drag;
}

.header-actions {
  flex-shrink: 0;
}

.app-content {
  position: absolute;
  overflow: auto;
  background: transparent;
  z-index: 1;
}

/* ===== 分屏窗格 ===== */
.terminal-pane {
  position: absolute;
  overflow: hidden;
}

/* 空窗格占位：虚线框 + 居中提示，可点击聚焦 */
.pane-placeholder {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  color: var(--ashell-text-muted, rgba(128, 128, 128, 0.6));
  background: var(--ashell-panel-bg);
  border: 1px dashed var(--ashell-border, rgba(128, 128, 128, 0.3));
  border-radius: 8px;
  margin: 2px;
  user-select: none;
  cursor: pointer;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
}

.pane-placeholder p {
  margin: 0;
  padding: 0 16px;
  text-align: center;
}

/* 分隔条：8px 命中区，中间 1px 视觉线；悬停/拖拽时高亮 */
.split-divider {
  position: absolute;
  z-index: 3;
  background: transparent;
  touch-action: none;
}

.split-divider.dir-h {
  top: 0;
  bottom: 0;
  width: 8px;
  transform: translateX(-50%);
  cursor: col-resize;
}

.split-divider.dir-v {
  left: 0;
  right: 0;
  height: 8px;
  transform: translateY(-50%);
  cursor: row-resize;
}

.split-divider::before {
  content: "";
  position: absolute;
  background: var(--ashell-border, rgba(128, 128, 128, 0.3));
  transition: background 120ms ease;
}

.split-divider.dir-h::before {
  top: 0;
  bottom: 0;
  left: 50%;
  width: 1px;
  transform: translateX(-50%);
}

.split-divider.dir-v::before {
  left: 0;
  right: 0;
  top: 50%;
  height: 1px;
  transform: translateY(-50%);
}

.split-divider:hover::before,
.split-divider.dragging::before {
  background: var(--ashell-accent, #80b5ff);
}

/* ===== 空态欢迎页（Zed 式：居中品牌头部 + 开始命令列表）===== */
.empty-state {
  position: fixed;
  top: var(--ashell-header-h);
  left: 0;
  right: 0;
  bottom: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  padding-left: var(--ashell-hosts-width, 0px);
  pointer-events: none;
  animation: empty-fade-up 0.3s ease both;
}

.empty-state > * {
  pointer-events: auto;
}

@keyframes empty-fade-up {
  from {
    opacity: 0;
    transform: translateY(6px);
  }
}

@media (prefers-reduced-motion: reduce) {
  .empty-state {
    animation: none;
  }
}

/* 品牌头部：logo + 标题 + 斜体标语（整组居中） */
.empty-hero {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 14px;
}

.empty-logo {
  width: 64px;
  height: 64px;
  border-radius: 14px;
  display: flex;
  align-items: center;
  justify-content: center;
}

.empty-logo img {
  width: 100%;
  height: 100%;
  object-fit: contain;
}

.empty-title {
  font-size: calc(20px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
  letter-spacing: 0.3px;
  line-height: 1.2;
}

.empty-tagline {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  margin-top: 5px;
  font-style: italic;
}

/* 开始：小节标签 + 延伸横线 + 命令行 */
.empty-section {
  width: 100%;
  max-width: 380px;
  box-sizing: border-box;
  margin-top: 20px;
}

.empty-section-title {
  display: flex;
  align-items: center;
  gap: 12px;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  font-weight: 500;
  color: var(--ashell-text-subtle);
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.empty-section-title::after {
  content: "";
  flex: 1;
  height: 1px;
  background: var(--ashell-border);
}

.empty-row {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  /* 内容在高亮框内缩进 12px，框缘与小节标题左缘对齐 */
  padding: 10px 12px;
  border: none;
  background: transparent;
  border-radius: 8px;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-family: inherit;
  color: var(--ashell-text);
  text-align: left;
  cursor: pointer;
}

.empty-row + .empty-row {
  margin-top: 2px;
}

.empty-row:hover {
  background: var(--ashell-hover);
}

/* 无 ConPTY 系统下「新建本地终端」置灰： muted + 不响应 hover 高亮 */
.empty-row:disabled {
  color: var(--ashell-text-muted);
  cursor: not-allowed;
}

.empty-row:disabled:hover {
  background: transparent;
}

.empty-row .n-icon {
  color: var(--ashell-text-muted);
  flex-shrink: 0;
}

.empty-row-keys {
  margin-left: auto;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  white-space: nowrap;
}
</style>
