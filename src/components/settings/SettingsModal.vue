<script setup lang="ts">
/**
 * 设置弹窗（主窗口内浮层）。
 *
 * 设置曾改为独立窗口打开（settings.html 轻量入口），实测多一个常驻
 * webview 的内存开销不划算，恢复为主窗口内弹窗：打开即铺满整个窗口
 * （与旧版全屏 SettingsModal 一致，直角无描边），且不加背景蒙板——
 * 缩小成浮动卡片后不会遮暗后面的应用。
 *
 * 浮动窗口的两项能力保留：
 *   - 标题栏按住拖动移动（按钮等交互元素自动排除）
 *   - 八向手柄拖拽缩放（最小 760×520，上限为视口）
 * 双击标题栏在全屏 ↔ 浮动之间切换；浮动态几何持久化到 localStorage，
 * 供下次切回浮动时还原。打开时按当前视口收敛，屏幕切换/缩放不跑出界外。
 *
 * 面板本体与原独立窗口共用 SettingsPanel.vue（v-if 挂载，关闭即卸载，
 * 不占常驻内存）；上次所在分区由本组件记忆，下次无深链打开时恢复。
 * 主题模式经 v-model 上抛由 useTheme 落盘，并在此 notifySettingsChanged
 * 广播 SFTP/AI 等独立窗口重放（与原 SettingsWindow 行为一致）。
 */
import { RiCloseLine } from "@remixicon/vue";
import { NButton, NIcon } from "naive-ui";
import { computed, nextTick, onBeforeUnmount, reactive, ref, watch } from "vue";
import { useI18n } from "vue-i18n";

import SettingsPanel from "./SettingsPanel.vue";
import { notifySettingsChanged } from "@/utils/settingsSync";

type ThemeMode = "system" | "dark" | "light";
type ResolvedTheme = "dark" | "light";

const props = defineProps<{
  open: boolean;
  themeMode: ThemeMode;
  resolvedTheme: ResolvedTheme;
  themeTitle: string;
  /** 打开时定位到的分区 key（如 AI 引导卡片「添加供应商」跳转），未传恢复上次分区 */
  initialTab?: string;
}>();

const emit = defineEmits<{
  (e: "update:open", value: boolean): void;
  (e: "update:themeMode", value: ThemeMode): void;
}>();

const { t } = useI18n();

// ── 几何状态：打开即全屏；浮动态几何持久化（双击标题栏切回浮动时还原） ──
const DEFAULT_W = 980;
const DEFAULT_H = 680;
const MIN_W = 760;
const MIN_H = 520;
const GEOMETRY_KEY = "ashell:settings-modal-geometry";

interface Geometry {
  x: number;
  y: number;
  w: number;
  h: number;
}

const geometry = reactive<Geometry>({ x: 0, y: 0, w: DEFAULT_W, h: DEFAULT_H });
const viewport = reactive({ w: window.innerWidth, h: window.innerHeight });
let wasOpened = false;

/** 全屏态：铺满视口（打开默认态，样式随之切直角无描边） */
const isFullscreen = computed(
  () =>
    geometry.x === 0 &&
    geometry.y === 0 &&
    geometry.w === viewport.w &&
    geometry.h === viewport.h,
);

function applyFullscreen() {
  geometry.x = 0;
  geometry.y = 0;
  geometry.w = window.innerWidth;
  geometry.h = window.innerHeight;
}

/** 按当前视口收敛：宽高夹到 [MIN, 视口]，位置夹到视口内 */
function clampGeometryToViewport() {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  geometry.w = Math.min(Math.max(geometry.w, MIN_W), vw);
  geometry.h = Math.min(Math.max(geometry.h, MIN_H), vh);
  geometry.x = Math.min(Math.max(geometry.x, 0), vw - geometry.w);
  geometry.y = Math.min(Math.max(geometry.y, 0), vh - geometry.h);
}

/** 还原浮动态：优先 localStorage 记忆，无记忆则默认居中布局 */
function applyFloating() {
  try {
    const raw = localStorage.getItem(GEOMETRY_KEY);
    const g = raw ? (JSON.parse(raw) as Partial<Geometry>) : null;
    if (
      g &&
      typeof g.x === "number" &&
      typeof g.y === "number" &&
      typeof g.w === "number" &&
      typeof g.h === "number"
    ) {
      geometry.x = g.x;
      geometry.y = g.y;
      geometry.w = g.w;
      geometry.h = g.h;
      clampGeometryToViewport();
      return;
    }
  } catch {
    // ignore：脏数据走默认布局
  }
  geometry.w = Math.min(DEFAULT_W, window.innerWidth);
  geometry.h = Math.min(DEFAULT_H, window.innerHeight);
  geometry.x = Math.round((window.innerWidth - geometry.w) / 2);
  geometry.y = Math.round((window.innerHeight - geometry.h) / 2);
}

/** 只在浮动态持久化几何（全屏态没有可记忆的浮动布局） */
function saveFloatingGeometry() {
  if (isFullscreen.value) return;
  try {
    localStorage.setItem(GEOMETRY_KEY, JSON.stringify({ ...geometry }));
  } catch {
    // ignore
  }
}

/** 双击标题栏：全屏 ↔ 浮动切换 */
function toggleFullscreen() {
  if (isFullscreen.value) {
    applyFloating();
  } else {
    saveFloatingGeometry();
    applyFullscreen();
  }
}

const interacting = ref(false);

// ── 标题栏拖动移动 ──
let dragState: { px: number; py: number; x: number; y: number } | null = null;

function onDragStart(e: PointerEvent) {
  // 全屏态无移动空间；边缘几像素还要让给系统无边框窗口的原生热区
  if (isFullscreen.value) return;
  if (e.button !== 0) return;
  // 关闭按钮等交互元素不触发移动
  const target = e.target as HTMLElement | null;
  if (target?.closest("button, input, textarea, select, a, [data-no-drag]")) return;
  dragState = { px: e.clientX, py: e.clientY, x: geometry.x, y: geometry.y };
  interacting.value = true;
  // 捕获指针：拖出窗口边缘仍能持续收到 move/up（事件重定向到该元素后冒泡）
  (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  window.addEventListener("pointermove", onDragMove);
  window.addEventListener("pointerup", onDragEnd);
  window.addEventListener("pointercancel", onDragEnd);
  e.preventDefault();
}

function onDragMove(e: PointerEvent) {
  if (!dragState) return;
  geometry.x = Math.min(
    Math.max(dragState.x + e.clientX - dragState.px, 0),
    window.innerWidth - geometry.w,
  );
  geometry.y = Math.min(
    Math.max(dragState.y + e.clientY - dragState.py, 0),
    window.innerHeight - geometry.h,
  );
}

function onDragEnd() {
  dragState = null;
  interacting.value = false;
  window.removeEventListener("pointermove", onDragMove);
  window.removeEventListener("pointerup", onDragEnd);
  window.removeEventListener("pointercancel", onDragEnd);
  saveFloatingGeometry();
}

// ── 八向手柄拖拽缩放 ──
type Dir = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";
const HANDLES: Dir[] = ["n", "s", "e", "w", "ne", "nw", "se", "sw"];

let resizeState:
  | { dir: Dir; px: number; py: number; x: number; y: number; w: number; h: number }
  | null = null;

function onResizeStart(dir: Dir, e: PointerEvent) {
  if (e.button !== 0) return;
  resizeState = {
    dir,
    px: e.clientX,
    py: e.clientY,
    x: geometry.x,
    y: geometry.y,
    w: geometry.w,
    h: geometry.h,
  };
  interacting.value = true;
  // 同拖动：捕获指针防拖出窗口后丢 up；角手柄叠在标题栏上，避免触发移动
  (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  window.addEventListener("pointermove", onResizeMove);
  window.addEventListener("pointerup", onResizeEnd);
  window.addEventListener("pointercancel", onResizeEnd);
  e.preventDefault();
  e.stopPropagation();
}

function onResizeMove(e: PointerEvent) {
  if (!resizeState) return;
  const { dir, px, py, x, y, w, h } = resizeState;
  const dx = e.clientX - px;
  const dy = e.clientY - py;
  const vw = window.innerWidth;
  const vh = window.innerHeight;

  let nx = x;
  let ny = y;
  let nw = w;
  let nh = h;

  // 东/南向直接改尺寸；西/北向先挪位置再反推尺寸（都夹下限与视口边界）
  if (dir.includes("e")) nw = Math.min(Math.max(w + dx, MIN_W), vw - x);
  if (dir.includes("s")) nh = Math.min(Math.max(h + dy, MIN_H), vh - y);
  if (dir.includes("w")) {
    nx = Math.min(Math.max(x + dx, 0), x + w - MIN_W);
    nw = w + (x - nx);
  }
  if (dir.includes("n")) {
    ny = Math.min(Math.max(y + dy, 0), y + h - MIN_H);
    nh = h + (y - ny);
  }

  geometry.x = nx;
  geometry.y = ny;
  geometry.w = nw;
  geometry.h = nh;
}

function onResizeEnd() {
  resizeState = null;
  interacting.value = false;
  window.removeEventListener("pointermove", onResizeMove);
  window.removeEventListener("pointerup", onResizeEnd);
  window.removeEventListener("pointercancel", onResizeEnd);
  saveFloatingGeometry();
}

// ── 打开/关闭生命周期 ──
const panelRef = ref<InstanceType<typeof SettingsPanel> | null>(null);
const dialogEl = ref<HTMLElement | null>(null);

/** 上次所在分区：面板关闭即卸载，这里记住以便下次无深链打开时恢复 */
const lastTab = ref<string | undefined>(undefined);

function close() {
  emit("update:open", false);
}

function onThemeModeChange(v: ThemeMode) {
  emit("update:themeMode", v);
  // 主题模式写盘由 useTheme 的 watch 完成，这里负责通知其他窗口重放
  notifySettingsChanged();
}

function onDocKeydown(e: KeyboardEvent) {
  if (e.key !== "Escape") return;
  // 搜索框用 Esc 清空搜索（已 preventDefault）；naive 弹层/抽屉打开时
  // Esc 归它们自己处理，避免"关一层顺带关掉整个设置"
  if (e.defaultPrevented) return;
  if (document.querySelector(".n-modal-container, .n-drawer-container")) return;
  close();
}

function onViewportResize() {
  viewport.w = window.innerWidth;
  viewport.h = window.innerHeight;
  clampGeometryToViewport();
}

function teardownInteractions() {
  dragState = null;
  resizeState = null;
  interacting.value = false;
  window.removeEventListener("pointermove", onDragMove);
  window.removeEventListener("pointermove", onResizeMove);
  window.removeEventListener("pointerup", onDragEnd);
  window.removeEventListener("pointerup", onResizeEnd);
  window.removeEventListener("pointercancel", onDragEnd);
  window.removeEventListener("pointercancel", onResizeEnd);
}

watch(
  () => props.open,
  (open) => {
    if (open) {
      wasOpened = true;
      viewport.w = window.innerWidth;
      viewport.h = window.innerHeight;
      applyFullscreen();
      document.addEventListener("keydown", onDocKeydown);
      window.addEventListener("resize", onViewportResize);
      // 键盘可达：焦点落到弹窗容器（role=dialog + aria-label 可被读屏播报）
      void nextTick(() => dialogEl.value?.focus());
    } else if (wasOpened) {
      // 只有真正打开过才需要关闭收尾（immediate 首跑会走这里，不能提前落盘）
      // 关闭时面板尚未卸载（pre watcher 先于渲染），就地记住分区
      const tab = panelRef.value?.activeTab;
      if (tab) lastTab.value = tab;
      teardownInteractions();
      document.removeEventListener("keydown", onDocKeydown);
      window.removeEventListener("resize", onViewportResize);
    }
  },
  { immediate: true },
);

// 打开中收到深链（已开时 ⌘⇧M 等）：面板可能本帧才挂载，nextTick 后跳分区
watch(
  () => [props.open, props.initialTab] as const,
  ([open, tab]) => {
    if (open && tab) void nextTick(() => panelRef.value?.setTab(tab));
  },
);

onBeforeUnmount(() => {
  teardownInteractions();
  document.removeEventListener("keydown", onDocKeydown);
  window.removeEventListener("resize", onViewportResize);
});
</script>

<template>
  <Teleport to="body">
    <Transition name="settings-modal-fade">
      <div
        v-if="open"
        ref="dialogEl"
        class="settings-modal"
        :class="{ interacting, fullscreen: isFullscreen }"
        role="dialog"
        aria-modal="true"
        :aria-label="t('settings.title')"
        tabindex="-1"
        :style="{
          left: `${geometry.x}px`,
          top: `${geometry.y}px`,
          width: `${geometry.w}px`,
          height: `${geometry.h}px`,
        }"
      >
        <header
          class="settings-modal-header"
          @pointerdown="onDragStart"
          @dblclick="toggleFullscreen"
        >
          <div class="brand">
            <div class="brand-logo">
              <img src="/icon.png" alt="AShell" />
            </div>
            <span class="brand-name">{{ t("settings.title") }}</span>
          </div>
          <div class="settings-modal-spacer" />
          <NButton
            quaternary
            circle
            size="small"
            :title="t('settings.close')"
            :aria-label="t('settings.close')"
            @click="close"
          >
            <template #icon>
              <NIcon><RiCloseLine /></NIcon>
            </template>
          </NButton>
        </header>

        <div class="settings-modal-body">
          <SettingsPanel
            ref="panelRef"
            :theme-mode="themeMode"
            :resolved-theme="resolvedTheme"
            :theme-title="themeTitle"
            :initial-tab="initialTab ?? lastTab"
            @update:theme-mode="onThemeModeChange"
          />
        </div>

        <!-- 八向缩放手柄：仅浮动态渲染，贴内边放置（overflow:hidden 会裁掉负偏移）。
             全屏态必须去掉：系统为无边框窗口在视口边缘保留了原生缩放热区，
             DOM 手柄与它重叠会让拖拽缩放设置弹窗误触发整个应用窗口的缩放 -->
        <template v-if="!isFullscreen">
          <div
            v-for="dir in HANDLES"
            :key="dir"
            class="settings-modal-handle"
            :class="`handle-${dir}`"
            @pointerdown="onResizeStart(dir, $event)"
          />
        </template>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
/* 无蒙板：浮层本体即全部，缩小后不遮暗、不拦截后面的应用交互。
   底色保持中性 panel-bg（naive 卡片色）：分组卡片的强调色染色由
   main.css 的 .settings-block 负责（卡片跟强调色、页面底色中性），
   浅色主题下若页面底用 --ashell-bg（#f5f5f8）会与卡片融为一体 */
.settings-modal {
  position: fixed;
  z-index: 2000;
  display: flex;
  flex-direction: column;
  background: var(--ashell-panel-bg);
  border: 1px solid var(--ashell-border);
  border-radius: 12px;
  box-shadow:
    0 16px 48px rgba(0, 0, 0, 0.35),
    0 4px 16px rgba(0, 0, 0, 0.2);
  overflow: hidden;
  outline: none;
}

/* 全屏态：铺满视口，与旧版全屏 SettingsModal 一致的直角无描边 */
.settings-modal.fullscreen {
  border: none;
  border-radius: 0;
  box-shadow: none;
}

/* 拖动/缩放进行中：禁选中、压掉子元素 hover 反馈避免闪烁 */
.settings-modal.interacting {
  user-select: none;
}
.settings-modal.interacting :deep(*) {
  pointer-events: none;
}

.settings-modal-header {
  height: var(--ashell-header-h);
  display: flex;
  align-items: center;
  padding: 0 12px;
  gap: 8px;
  flex-shrink: 0;
  cursor: move;
  touch-action: none;
  background: var(--ashell-panel-bg);
  border-bottom: 1px solid var(--ashell-border);
}

/* 全屏态不可拖动，恢复默认光标 */
.settings-modal.fullscreen .settings-modal-header {
  cursor: default;
}

.brand {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
  padding: 0 4px;
  min-width: 0;
}

.brand-logo {
  width: 24px;
  height: 24px;
  border-radius: 6px;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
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
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.settings-modal-spacer {
  flex: 1;
  min-width: 0;
}

.settings-modal-body {
  flex: 1;
  min-height: 0;
  display: flex;
  overflow: hidden;
}

/* ── 八向缩放手柄 ── */
.settings-modal-handle {
  position: absolute;
  z-index: 20;
  touch-action: none;
}

.handle-n {
  top: 0;
  left: 10px;
  right: 10px;
  height: 5px;
  cursor: ns-resize;
}
.handle-s {
  bottom: 0;
  left: 10px;
  right: 10px;
  height: 5px;
  cursor: ns-resize;
}
.handle-e {
  right: 0;
  top: 10px;
  bottom: 10px;
  width: 5px;
  cursor: ew-resize;
}
.handle-w {
  left: 0;
  top: 10px;
  bottom: 10px;
  width: 5px;
  cursor: ew-resize;
}
.handle-ne {
  top: 0;
  right: 0;
  width: 14px;
  height: 14px;
  cursor: nesw-resize;
}
.handle-nw {
  top: 0;
  left: 0;
  width: 14px;
  height: 14px;
  cursor: nwse-resize;
}
.handle-se {
  bottom: 0;
  right: 0;
  width: 14px;
  height: 14px;
  cursor: nwse-resize;
}
.handle-sw {
  bottom: 0;
  left: 0;
  width: 14px;
  height: 14px;
  cursor: nesw-resize;
}

/* ── 出入过渡：淡入淡出 ── */
.settings-modal-fade-enter-active,
.settings-modal-fade-leave-active {
  transition: opacity 0.18s ease;
}
.settings-modal-fade-enter-from,
.settings-modal-fade-leave-to {
  opacity: 0;
}
</style>
