<script setup lang="ts">
import {
  RiAppsLine,
  RiBox3Line,
  RiCloseLine,
  RiCloudLine,
  RiEqualizerLine,
  RiInboxLine,
  RiInformationLine,
  RiKey2Line,
  RiKeyboardLine,
  RiNotification3Line,
  RiPaletteLine,
  RiRocketLine,
  RiShieldCheckLine,
  RiSmartphoneLine,
  RiSparklingLine,
  RiTerminalBoxLine,
  RiWindowLine,
} from "@remixicon/vue";
import { computed, nextTick, onBeforeUnmount, ref, watch, type Component } from "vue";
import {
  NModal,
  NCard,
  NButton,
  NIcon,
  NInput,
} from "naive-ui";

import { useI18n } from "vue-i18n";
import { isTauri } from "@/utils/platform";
import { splitHighlightSegments } from "@/utils/hosts-view";
import { useSettingsSearch } from "@/composables/useSettingsSearch";
import GeneralSection from "./GeneralSection.vue";
import ThemeSection from "./ThemeSection.vue";
import TerminalSection from "./TerminalSection.vue";
import ShortcutsSection from "./ShortcutsSection.vue";
import IconsSection from "./IconsSection.vue";
import StartupSection from "./StartupSection.vue";
import WindowSection from "./WindowSection.vue";
import TraySection from "./TraySection.vue";
import AiSection from "./AiSection.vue";
import AiProvidersSection from "./AiProvidersSection.vue";
import NotificationSection from "./NotificationSection.vue";
import RemoteSection from "./RemoteSection.vue";
import SecuritySection from "./SecuritySection.vue";
import AgentTokensSection from "./AgentTokensSection.vue";
import AboutSection from "./AboutSection.vue";
import BackupSection from "./BackupSection.vue";

type ThemeMode = "system" | "dark" | "light";
type ResolvedTheme = "dark" | "light";
type SettingsTab =
  | "general"
  | "theme"
  | "terminal"
  | "shortcuts"
  | "window"
  | "tray"
  | "icons"
  | "startup"
  | "ai-providers"
  | "ai"
  | "notify"
  | "remote"
  | "backup"
  | "security"
  | "agent-tokens"
  | "about";

const props = defineProps<{
  open: boolean;
  themeMode: ThemeMode;
  resolvedTheme: ResolvedTheme;
  themeTitle: string;
  /** 打开时直接定位到的分区 key（如 AI 引导卡片「添加供应商」跳转），未传则保持上次位置 */
  initialTab?: string;
}>();

const emit = defineEmits<{
  (e: "update:open", value: boolean): void;
  (e: "update:themeMode", value: ThemeMode): void;
}>();

const { t } = useI18n();
const activeTab = ref<SettingsTab>("general");

// 带 initialTab 打开时定位到指定分区；不带则沿用上次的 activeTab
watch(
  () => [props.open, props.initialTab] as const,
  ([open, tab]) => {
    if (open && tab) activeTab.value = tab as SettingsTab;
  },
);

/** 左侧导航按功能域分组：外观/终端/快捷键归"通用"，窗口/托盘/图标/启动归
 *  "系统"，AI 单列，安全/备份归"数据"，关于收尾（无组标题）。 */
const navGroups = computed<
  { label: string; items: { key: SettingsTab; icon: Component }[] }[]
>(() => [
  {
    label: t("settings.groups.general"),
    items: [
      { key: "general", icon: RiEqualizerLine },
      { key: "theme", icon: RiPaletteLine },
      { key: "terminal", icon: RiTerminalBoxLine },
      { key: "shortcuts", icon: RiKeyboardLine },
    ],
  },
  {
    label: t("settings.groups.system"),
    // Web 端无系统托盘，隐藏托盘设置页
    items: [
      { key: "window", icon: RiWindowLine },
      ...(isTauri ? [{ key: "tray" as SettingsTab, icon: RiInboxLine }] : []),
      { key: "icons", icon: RiAppsLine },
      { key: "startup", icon: RiRocketLine },
    ],
  },
  {
    label: t("settings.groups.features"),
    // 供应商管理排在 AI 助手前：配置顺序上先有供应商、再进 AI 助手绑定引擎
    items: [
      { key: "ai-providers", icon: RiBox3Line },
      { key: "ai", icon: RiSparklingLine },
      { key: "notify", icon: RiNotification3Line },
      { key: "remote", icon: RiSmartphoneLine },
    ],
  },
  {
    label: t("settings.groups.data"),
    items: [
      { key: "security", icon: RiShieldCheckLine },
      { key: "agent-tokens", icon: RiKey2Line },
      { key: "backup", icon: RiCloudLine },
    ],
  },
  {
    label: "",
    items: [{ key: "about", icon: RiInformationLine }],
  },
]);

function close() {
  emit("update:open", false);
}

// ---- 设置内搜索：对 i18n 文案建分区级索引（含行 label/desc），命中即列出
// 分区扁平列表并展示命中的具体文案片段，点击跳转；清空恢复分组视图 ----
const {
  searchQuery,
  isSearching,
  filterMatchedTabs,
  matchedSnippetsByTab,
  clear: clearSearch,
} = useSettingsSearch();

/** 每个命中分区最多展示的匹配文案条数，超出折叠为 +N */
const SNIPPET_LIMIT = 3;

/** tab → 图标映射：搜索态扁平列表按 key 取图标（与 navGroups 单一来源） */
const tabIcons = computed<Record<string, Component>>(() => {
  const map: Record<string, Component> = {};
  for (const group of navGroups.value) {
    for (const item of group.items) map[item.key] = item.icon;
  }
  return map;
});

/** 搜索态命中分区（保持 nav 顺序）；非搜索态为空数组（模板走分组分支） */
const searchMatchedTabs = computed<SettingsTab[]>(() =>
  filterMatchedTabs(Object.keys(tabIcons.value) as SettingsTab[]) ?? [],
);

function navLabelSegments(key: string) {
  return splitHighlightSegments(t(`settings.tabs.${key}`), searchQuery.value);
}

/** 该分区命中的具体文案（截取前 SNIPPET_LIMIT 条） */
function snippetsFor(key: string): string[] {
  return (matchedSnippetsByTab.value[key] ?? []).slice(0, SNIPPET_LIMIT);
}

/** 未展示的剩余匹配条数 */
function extraSnippets(key: string): number {
  const total = matchedSnippetsByTab.value[key]?.length ?? 0;
  return Math.max(0, total - SNIPPET_LIMIT);
}

function snippetSegments(text: string) {
  return splitHighlightSegments(text, searchQuery.value);
}

// ---- 面板内命中高亮：CSS Custom Highlight API。分区是 v-if 单挂载 + 手写
// 模板，逐组件加高亮不现实；Highlight 用 Range 标记文本、不改 DOM，不会与
// Vue 补丁冲突。不支持的浏览器（非 Chromium）自动跳过，nav 片段行仍可指示 ----
const PANEL_HIGHLIGHT = "settings-search-hit";
let panelObserver: MutationObserver | null = null;

/** 右栏内容根节点。不用模板 ref：NModal 会克隆 slot vnode 重渲染，
 *  克隆链上 ref 丢失（同下方非 scoped 样式注释的坑），DOM 却真实存在 */
function contentEl(): HTMLElement | null {
  return document.querySelector<HTMLElement>(".settings-content");
}

interface HighlightSupport {
  highlights: Map<string, unknown>;
  Highlight: new (...ranges: Range[]) => unknown;
}

function highlightSupport(): HighlightSupport | null {
  const highlights = (
    CSS as unknown as { highlights?: { set?: unknown; delete?: unknown } }
  ).highlights;
  const ctor = (window as unknown as { Highlight?: HighlightSupport["Highlight"] })
    .Highlight;
  // 注意两点：① 该 API 的调用面只有 CSS.highlights.set/delete + new Highlight()，
  // 不存在 CSS.highlight() 方法；② CSS.highlights 是 WebIDL maplike，
  // 不是 JS Map 实例（Chromium 上 instanceof Map 为 false）。
  // 都按方法/构造器存在性探测
  if (
    typeof highlights?.set !== "function" ||
    typeof highlights?.delete !== "function" ||
    typeof ctor !== "function"
  ) {
    return null;
  }
  return { highlights: highlights as unknown as Map<string, unknown>, Highlight: ctor };
}

function rebuildPanelHighlight(scrollToFirst: boolean) {
  const support = highlightSupport();
  if (!support) return;
  support.highlights.delete(PANEL_HIGHLIGHT);
  const root = contentEl();
  const q = searchQuery.value.trim().toLowerCase();
  if (!root || !q) return;

  const ranges: Range[] = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = node.nodeValue ?? "";
    if (!text.trim()) continue;
    const lower = text.toLowerCase();
    let idx = lower.indexOf(q);
    while (idx !== -1) {
      const range = document.createRange();
      range.setStart(node, idx);
      range.setEnd(node, idx + q.length);
      ranges.push(range);
      idx = lower.indexOf(q, idx + q.length);
    }
  }
  if (ranges.length === 0) return;
  support.highlights.set(PANEL_HIGHLIGHT, new support.Highlight(...ranges));
  const firstRange = ranges[0];
  if (scrollToFirst && firstRange) {
    firstRange.startContainer.parentElement?.scrollIntoView({ block: "center" });
  }
}

function schedulePanelHighlight(scrollToFirst: boolean) {
  void nextTick(() => rebuildPanelHighlight(scrollToFirst));
}

watch(searchQuery, () => schedulePanelHighlight(false));

// 切分区后右栏重挂载，nextTick 后重建并跳到第一处命中
watch(activeTab, () => {
  if (isSearching.value) schedulePanelHighlight(true);
});

// 搜索期间分区自身状态变化（条件行出现/消失）会重渲染文本节点，
// MutationObserver 兜底重建；Highlight 不改 DOM，回调不会自我触发
watch(isSearching, (searching) => {
  if (!searching) {
    panelObserver?.disconnect();
    panelObserver = null;
    highlightSupport()?.highlights.delete(PANEL_HIGHLIGHT);
    return;
  }
  schedulePanelHighlight(false);
  const el = contentEl();
  if (!el) return;
  panelObserver = new MutationObserver(() => schedulePanelHighlight(false));
  panelObserver.observe(el, { childList: true, subtree: true });
});

onBeforeUnmount(() => {
  panelObserver?.disconnect();
  panelObserver = null;
  highlightSupport()?.highlights.delete(PANEL_HIGHLIGHT);
});

// 关闭弹窗时清空搜索，下次打开回到常规分组视图
watch(
  () => props.open,
  (open) => {
    if (!open) clearSearch();
  },
)
</script>

<template>
  <NModal :show="open" :mask-closable="false" @update:show="(v: boolean) => emit('update:open', v)">
    <NCard
      style="width: 100vw; height: 100vh; border-radius: 0"
      :title="t('settings.title')"
      size="medium"
      :bordered="false"
      class="settings-card"
      role="dialog"
      aria-modal="true"
    >
      <template #header-extra>
        <NButton
          quaternary
          circle
          size="small"
          :title="t('settings.close')"
          @click="close"
        >
          <template #icon>
            <NIcon><RiCloseLine /></NIcon>
          </template>
        </NButton>
      </template>

      <div class="settings-layout">
        <nav class="settings-tabs" :aria-label="t('settings.sections')">
          <NInput
            v-model:value="searchQuery"
            size="small"
            clearable
            :placeholder="t('settings.searchPlaceholder')"
            class="settings-search"
            @keydown.escape.prevent="clearSearch"
          />
          <!-- 搜索态：扁平命中列表（隐藏分组标题，保持 nav 顺序） -->
          <template v-if="isSearching">
            <div
              v-if="searchMatchedTabs.length === 0"
              class="settings-search-empty"
            >
              {{ t("settings.searchNoMatch") }}
            </div>
            <button
              v-for="key in searchMatchedTabs"
              :key="key"
              class="settings-tab"
              :class="{ active: activeTab === key }"
              type="button"
              @click="activeTab = key"
            >
              <NIcon :size="16" class="settings-tab-icon">
                <component :is="tabIcons[key] ?? RiEqualizerLine" />
              </NIcon>
              <span class="settings-tab-main">
                <span class="settings-tab-label">
                  <span
                    v-for="(seg, si) in navLabelSegments(key)"
                    :key="si"
                    :class="{ hit: seg.hit }"
                  >{{ seg.text }}</span>
                </span>
                <!-- 命中的具体文案片段：告诉用户"匹配到了这一分区里的什么" -->
                <span
                  v-if="snippetsFor(key).length"
                  class="settings-tab-snippets"
                >
                  <template v-for="(sn, i) in snippetsFor(key)" :key="i">
                    <span v-if="i > 0" class="settings-tab-snippet-sep">·</span>
                    <span class="settings-tab-snippet">
                      <span
                        v-for="(seg, j) in snippetSegments(sn)"
                        :key="j"
                        :class="{ hit: seg.hit }"
                      >{{ seg.text }}</span>
                    </span>
                  </template>
                  <span
                    v-if="extraSnippets(key) > 0"
                    class="settings-tab-snippet-more"
                  >+{{ extraSnippets(key) }}</span>
                </span>
              </span>
            </button>
          </template>
          <template v-else>
            <template v-for="group in navGroups" :key="group.label || 'tail'">
              <div v-if="group.label" class="settings-group-label">
                {{ group.label }}
              </div>
              <button
                v-for="item in group.items"
                :key="item.key"
                class="settings-tab"
                :class="{ active: activeTab === item.key }"
                type="button"
                @click="activeTab = item.key"
              >
                <NIcon :size="16" class="settings-tab-icon">
                  <component :is="item.icon" />
                </NIcon>
                {{ t(`settings.tabs.${item.key}`) }}
              </button>
            </template>
          </template>
        </nav>

        <div class="settings-content">
          <div class="settings-content-inner">
            <GeneralSection
              v-if="activeTab === 'general'"
              :resolved-theme="resolvedTheme"
            />
            <ThemeSection
              v-else-if="activeTab === 'theme'"
              :theme-mode="themeMode"
              :resolved-theme="resolvedTheme"
              :theme-title="themeTitle"
              @update:theme-mode="(v: ThemeMode) => emit('update:themeMode', v)"
            />
            <TerminalSection v-else-if="activeTab === 'terminal'" />
            <ShortcutsSection v-else-if="activeTab === 'shortcuts'" />
            <WindowSection v-else-if="activeTab === 'window'" />
            <TraySection v-else-if="activeTab === 'tray'" />
            <IconsSection v-else-if="activeTab === 'icons'" />
            <StartupSection v-else-if="activeTab === 'startup'" />
            <AiProvidersSection v-else-if="activeTab === 'ai-providers'" />
            <AiSection v-else-if="activeTab === 'ai'" />
            <NotificationSection v-else-if="activeTab === 'notify'" />
            <RemoteSection v-else-if="activeTab === 'remote'" />
            <SecuritySection v-else-if="activeTab === 'security'" />
            <AgentTokensSection v-else-if="activeTab === 'agent-tokens'" />
            <BackupSection v-else-if="activeTab === 'backup'" />
            <AboutSection v-else-if="activeTab === 'about'" />
          </div>
        </div>
      </div>
    </NCard>
  </NModal>
</template>

<style scoped>
.settings-layout {
  display: flex;
  gap: 24px;
  flex: 1;
  min-height: 0;
}

.settings-tabs {
  width: 190px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding-right: 12px;
  border-right: 1px solid var(--ashell-border-soft);
  overflow-y: auto;
}

.settings-group-label {
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  letter-spacing: 0.5px;
  color: var(--ashell-text-subtle);
  padding: 9px 12px 4px;
  user-select: none;
}
.settings-group-label:first-child {
  padding-top: 2px;
}

.settings-tab {
  width: 100%;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--ashell-text-muted);
  cursor: pointer;
  font: inherit;
  font-size: calc(14px * var(--ashell-ui-font-scale, 1));
  padding: 8px 12px;
  text-align: left;
  display: flex;
  align-items: center;
  gap: 9px;
  white-space: nowrap;
  transition:
    background 0.15s ease,
    color 0.15s ease;
}

/* 搜索框与搜索态 */
.settings-search {
  margin: 0 0 8px;
}

.settings-search-empty {
  padding: 12px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  text-align: center;
}

.settings-tab-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}

/* 命中分区条目：主行（图标+标签）+ 片段行（命中的行文案） */
.settings-tab-main {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.settings-tab-snippets {
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  line-height: 1.4;
  color: var(--ashell-text-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.settings-tab-snippet-sep {
  margin: 0 4px;
  color: var(--ashell-text-subtle);
}

.settings-tab-snippet-more {
  margin-left: 4px;
  color: var(--ashell-text-subtle);
}

.settings-tab .hit {
  color: var(--ashell-accent);
  font-weight: 600;
}

.settings-tab-icon {
  flex-shrink: 0;
  opacity: 0.75;
}

.settings-tab:hover {
  background: var(--ashell-hover);
  color: var(--ashell-text);
}

.settings-tab.active {
  background: var(--ashell-active);
  color: var(--ashell-text-strong);
}
.settings-tab.active .settings-tab-icon {
  opacity: 1;
}

.settings-content {
  flex: 1;
  min-width: 0;
  min-height: 0;
  overflow: auto;
  padding-right: 4px;
}

/* 右栏内部内容限宽并居中：导航贴左，表单不至于在全屏下横向拉散 */
.settings-content-inner {
  width: 100%;
  max-width: 760px;
  min-height: 100%;
  margin: 0 auto;
  display: flex;
  flex-direction: column;
}
</style>

<style>
/* Not scoped: NModal clones the NCard vnode and re-renders it inside its own
   BodyWrapper, which strips this component's scope id from .settings-card.
   See memory: scoped-style-on-child-root-unreliable. */
.settings-card .n-card-content {
  min-height: 0;
  overflow: hidden;
  display: flex;
  flex-direction: column;
}

/* 设置面板命中高亮：CSS Custom Highlight API 的命名高亮是文档级的，
   与 Range 配套使用（见 script 内 rebuildPanelHighlight），不改 DOM。
   同样必须留在非 scoped 块。强调色实底 + 对比字（默认紫下为白字，
   双主题均过 AA；选亮色强调时 useTheme 会内联换成深字），免调参 */
::highlight(settings-search-hit) {
  background-color: var(--ashell-primary);
  color: var(--ashell-primary-contrast, #fff);
}
</style>
