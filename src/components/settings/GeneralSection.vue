<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import {
  NForm,
  NInput,
  NSelect,
  NSwitch,
  NButton,
  NColorPicker,
  NSlider,
  NRadioGroup,
  NRadioButton,
  NIcon,
  type SelectOption,
} from "naive-ui";
import { RiCheckLine } from "@remixicon/vue";
import { useI18n } from "vue-i18n";
import {
  localePreference,
  setLocalePreference,
  type LocalePreference,
} from "@/locales";
import { detectWindows, isTauri } from "@/utils/platform";
import { devtoolsEnabled, setDevtoolsEnabled } from "@/utils/devtools";
import { useProxyStore, type ProxyMode } from "@/stores/proxy";
import { useTerminalStore } from "@/stores/terminal";
import {
  useAccentColor,
  resolveAccent,
  type AccentPreset,
  type ResolvedTheme,
} from "@/composables/useTheme";
import {
  UI_FONT_SCALE_PRESETS,
  useUiFont,
  type UiFontScalePresetKey,
} from "@/composables/useUiFont";
import { contrastTextColor } from "@/utils/color";
import { notifySettingsChanged } from "@/utils/settingsSync";

const props = defineProps<{ resolvedTheme: ResolvedTheme }>();

const { t } = useI18n();

/* ---------------- 主题色（强调色） ---------------- */

const { accentColor, accentPresets, setAccentColor } = useAccentColor();

const ACCENT_LABEL_KEYS: Record<string, string> = {
  violet: "accentViolet",
  indigo: "accentIndigo",
  blue: "accentBlue",
  sky: "accentSky",
  cyan: "accentCyan",
  green: "accentGreen",
  lime: "accentLime",
  gold: "accentGold",
  orange: "accentOrange",
  coffee: "accentCoffee",
  rose: "accentRose",
  magenta: "accentMagenta",
  graphite: "accentGraphite",
};

function accentLabel(p: AccentPreset): string {
  return t(`settings.general.${ACCENT_LABEL_KEYS[p.key] ?? p.key}`);
}

function isAccentActive(p: AccentPreset): boolean {
  // violet 是内置默认，未选择（空）与显式选紫等价
  return p.key === "violet"
    ? accentColor.value === "" || accentColor.value === "violet"
    : accentColor.value === p.key;
}

/** 色块取当前明暗档的基础色 */
function accentSwatch(p: AccentPreset): string {
  return resolveAccent(p.key, props.resolvedTheme).base;
}

function accentSwatchText(p: AccentPreset): string {
  return contrastTextColor(accentSwatch(p));
}

const presetSwatches = computed(() =>
  accentPresets.map((p) => resolveAccent(p.key, props.resolvedTheme).base),
);

// 自定义取色器始终显示当前生效色（选中预设时即其基础色）
const customAccentValue = computed(() =>
  accentColor.value.startsWith("#")
    ? accentColor.value
    : resolveAccent(accentColor.value || "violet", props.resolvedTheme).base,
);

function onAccentPreset(p: AccentPreset) {
  setAccentColor(p.key);
}

function onAccentCustom(v: string) {
  setAccentColor(v);
}

/* ---------------- 界面字体 ---------------- */

const {
  uiFontSize,
  uiZoom,
  uiFontFamily,
  uiFontMono,
  activeSizePreset,
  setFontSize,
  setSizePreset,
  setUiZoom,
  resetUiFont,
} = useUiFont();

// 复用终端设置的系统字体列表（App 启动时已加载并缓存在 terminal store）
const terminalStore = useTerminalStore();

/** 界面字体选项：默认 + 系统字体（支持输入自定义字体族） */
const uiFontOptions = computed<SelectOption[]>(() => {
  const base: SelectOption = { label: t("settings.general.fontDefault"), value: "" };
  const fonts = terminalStore.systemFonts;
  if (!fonts.length) return [base];
  return [
    base,
    {
      type: "group",
      label: t("settings.general.systemGroup"),
      key: "ui-system-fonts",
      children: fonts.map((name) => ({ label: name, value: `'${name}'` })),
    },
  ];
});

/** 等宽字体选项：默认 + 系统字体（追加 monospace 兜底） */
const monoFontOptions = computed<SelectOption[]>(() => {
  const base: SelectOption = { label: t("settings.general.fontDefault"), value: "" };
  const fonts = terminalStore.systemFonts;
  if (!fonts.length) return [base];
  return [
    base,
    {
      type: "group",
      label: t("settings.general.systemGroup"),
      key: "mono-system-fonts",
      children: fonts.map((name) => ({
        label: name,
        value: `'${name}', monospace`,
      })),
    },
  ];
});

// 空串与 null 归一：NSelect 以 null 表示未选择
function onUiFontChange(v: string | null) {
  uiFontFamily.value = v ?? "";
}

function onMonoFontChange(v: string | null) {
  uiFontMono.value = v ?? "";
}

const sizePercent = computed(() => Math.round(uiFontSize.value * 100));
const zoomPercent = computed(() => Math.round(uiZoom.value * 100));

const SCALE_LABEL_KEYS: Record<UiFontScalePresetKey, string> = {
  small: "scaleSmall",
  standard: "scaleStandard",
  large: "scaleLarge",
  xlarge: "scaleXlarge",
};

function scaleLabel(key: UiFontScalePresetKey): string {
  return t(`settings.general.${SCALE_LABEL_KEYS[key]}`);
}

function onSizePreset(key: string) {
  setSizePreset(key as UiFontScalePresetKey);
}

function onSizeSlider(v: number) {
  setFontSize(v / 100);
}

function onZoomSlider(v: number) {
  setUiZoom(v / 100);
}

function formatScaleTooltip(v: number): string {
  return `${Math.round(v)}%`;
}

const languageOptions: SelectOption[] = [
  { label: "简体中文", value: "zh-CN" },
  { label: "English", value: "en-US" },
  { label: "Auto (Follow system)", value: "auto" },
];

function onChange(value: LocalePreference) {
  setLocalePreference(value);
  // 语言不广播到语言 handler 之外（syncLocaleFromStorage 复用 setLocalePreference，
  // 在其内部通知会形成 A→B→A 风暴），在用户动作入口通知其他窗口重放
  notifySettingsChanged();
}

const devtoolsOn = ref(devtoolsEnabled());

async function onDevtoolsChange(value: boolean) {
  devtoolsOn.value = value;
  try {
    await setDevtoolsEnabled(value);
  } catch {
    // 后端调用失败（如前端新于后端）时回退开关，避免 UI 与实际状态不一致
    devtoolsOn.value = !value;
  }
}

const proxyStore = useProxyStore();

onMounted(() => {
  proxyStore.load();
  // 右键菜单开关：仅 Windows 桌面端，注册表当前状态从后端读取
  if (isTauri && detectWindows()) {
    void import("@tauri-apps/api/core").then(({ invoke }) =>
      invoke<boolean>("context_menu_installed")
        .then((installed) => {
          contextMenuAvailable.value = true;
          contextMenuOn.value = installed;
        })
        .catch(() => {}),
    );
  }
});

const proxyModeOptions = computed<SelectOption[]>(() => [
  { label: t("settings.general.proxyFollowSystem"), value: "system" },
  { label: t("settings.general.proxyDirect"), value: "direct" },
  { label: t("settings.general.proxyCustom"), value: "custom" },
]);

const proxyError = ref("");

function onProxyModeChange(value: ProxyMode) {
  proxyError.value = "";
  proxyStore.save({ mode: value }).catch(() => {
    proxyError.value = t("settings.general.proxySaveFailed");
  });
}

const proxyUrlPattern = /^(https?|socks5h?):\/\//i;

// ── 资源管理器右键菜单「在 Ashell 中打开」（仅 Windows 桌面端）──
// 命令探测成功才显示该行（兼容旧后端/浏览器形态）；开关失败时回滚并提示
const contextMenuAvailable = ref(false);
const contextMenuOn = ref(false);
const contextMenuError = ref("");

async function onContextMenuChange(value: boolean) {
  contextMenuOn.value = value;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("context_menu_set", { enable: value });
  } catch {
    contextMenuOn.value = !value;
    contextMenuError.value = t("settings.general.contextMenuSetFailed");
  }
}

function saveProxyUrl() {
  const url = proxyStore.url.trim();
  if (url && !proxyUrlPattern.test(url)) {
    proxyError.value = t("settings.general.proxyUrlInvalid");
    return;
  }
  proxyError.value = "";
  proxyStore.save({ url }).catch(() => {
    proxyError.value = t("settings.general.proxySaveFailed");
  });
}

function saveProxyNoProxy() {
  proxyError.value = "";
  proxyStore
    .save({ noProxy: proxyStore.noProxy.trim() })
    .catch(() => {
      proxyError.value = t("settings.general.proxySaveFailed");
    });
}
</script>

<template>
  <section class="settings-section">
    <div class="settings-section-title">{{ t("settings.general.title") }}</div>
    <NForm size="small" :show-feedback="false">
      <div class="settings-block">
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.general.language") }}</div>
            <div class="setting-row-desc">{{ t("settings.general.languageDesc") }}</div>
          </div>
          <div class="setting-row-control w-select">
            <NSelect
              :value="localePreference"
              :options="languageOptions"
              @update:value="onChange"
            />
          </div>
        </div>
      </div>

      <div class="settings-subgroup">{{ t("settings.general.accent") }}</div>
      <div class="settings-block">
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.general.accentColor") }}</div>
            <div class="setting-row-desc">{{ t("settings.general.accentDesc") }}</div>
          </div>
          <div class="setting-row-control">
            <div class="accent-swatches">
              <button
                v-for="p in accentPresets"
                :key="p.key"
                type="button"
                class="accent-swatch"
                :class="{ active: isAccentActive(p) }"
                :style="{ background: accentSwatch(p), '--swatch': accentSwatch(p) }"
                :title="accentLabel(p)"
                @click="onAccentPreset(p)"
              >
                <NIcon
                  v-if="isAccentActive(p)"
                  :size="13"
                  :color="accentSwatchText(p)"
                >
                  <RiCheckLine />
                </NIcon>
              </button>
              <NColorPicker
                class="accent-custom"
                :value="customAccentValue"
                :modes="['hex']"
                :show-alpha="false"
                :swatches="presetSwatches"
                size="small"
                :title="t('settings.general.accentCustom')"
                @update:value="onAccentCustom"
              />
            </div>
          </div>
        </div>
      </div>

      <div class="settings-subgroup">{{ t("settings.general.font") }}</div>
      <div class="settings-block">
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.general.fontSize") }}</div>
            <div class="setting-row-desc">
              {{ t("settings.general.fontSizeDesc", { scale: sizePercent }) }}
            </div>
          </div>
          <div class="setting-row-control">
            <NRadioGroup
              :value="activeSizePreset ?? ''"
              name="ui-font-size"
              size="small"
              @update:value="onSizePreset"
            >
              <NRadioButton
                v-for="p in UI_FONT_SCALE_PRESETS"
                :key="p.key"
                :value="p.key"
              >
                {{ scaleLabel(p.key) }}
              </NRadioButton>
            </NRadioGroup>
          </div>
        </div>
        <div class="font-scale-row">
          <NSlider
            :value="sizePercent"
            :min="80"
            :max="130"
            :step="5"
            :format-tooltip="formatScaleTooltip"
            @update:value="onSizeSlider"
          />
          <span class="font-scale-value">{{ sizePercent }}%</span>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.general.zoom") }}</div>
            <div class="setting-row-desc">
              {{ t("settings.general.zoomDesc", { scale: zoomPercent }) }}
            </div>
          </div>
          <div class="setting-row-control zoom-control">
            <NSlider
              class="zoom-slider"
              :value="zoomPercent"
              :min="80"
              :max="130"
              :step="5"
              :format-tooltip="formatScaleTooltip"
              @update:value="onZoomSlider"
            />
            <span class="font-scale-value">{{ zoomPercent }}%</span>
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.general.uiFont") }}</div>
            <div class="setting-row-desc">{{ t("settings.general.uiFontDesc") }}</div>
          </div>
          <div class="setting-row-control">
            <NSelect
              class="font-input"
              :value="uiFontFamily || null"
              :options="uiFontOptions"
              :loading="terminalStore.systemFontsLoading"
              filterable
              tag
              clearable
              size="small"
              :placeholder="t('settings.general.fontDefault')"
              @update:value="onUiFontChange"
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.general.monoFont") }}</div>
            <div class="setting-row-desc">{{ t("settings.general.monoFontDesc") }}</div>
          </div>
          <div class="setting-row-control">
            <NSelect
              class="font-input"
              :value="uiFontMono || null"
              :options="monoFontOptions"
              :loading="terminalStore.systemFontsLoading"
              filterable
              tag
              clearable
              size="small"
              :placeholder="t('settings.general.fontDefault')"
              @update:value="onMonoFontChange"
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.general.resetFont") }}</div>
            <div class="setting-row-desc">{{ t("settings.general.resetFontDesc") }}</div>
          </div>
          <div class="setting-row-control">
            <NButton size="small" @click="resetUiFont">
              {{ t("settings.general.resetFontAction") }}
            </NButton>
          </div>
        </div>
      </div>

      <template v-if="isTauri">
        <div class="settings-subgroup">{{ t("settings.general.proxyTitle") }}</div>
        <div class="settings-block">
          <div class="setting-row">
            <div class="setting-row-main">
              <div class="setting-row-label">{{ t("settings.general.proxyMode") }}</div>
            </div>
            <div class="setting-row-control w-select">
              <NSelect
                :value="proxyStore.mode"
                :options="proxyModeOptions"
                @update:value="onProxyModeChange"
              />
            </div>
          </div>
          <template v-if="proxyStore.mode === 'custom'">
            <div class="setting-row">
              <div class="setting-row-main">
                <div class="setting-row-label">{{ t("settings.general.proxyUrl") }}</div>
              </div>
              <div class="setting-row-control w-url">
                <NInput
                  v-model:value="proxyStore.url"
                  :placeholder="t('settings.general.proxyUrlPlaceholder')"
                  @blur="saveProxyUrl"
                  @keyup.enter="saveProxyUrl"
                />
              </div>
            </div>
            <div class="setting-row">
              <div class="setting-row-main">
                <div class="setting-row-label">{{ t("settings.general.proxyNoProxy") }}</div>
                <div class="setting-row-desc">{{ t("settings.general.proxyNoProxyDesc") }}</div>
              </div>
              <div class="setting-row-control w-url">
                <NInput
                  v-model:value="proxyStore.noProxy"
                  :placeholder="t('settings.general.proxyNoProxyPlaceholder')"
                  @blur="saveProxyNoProxy"
                  @keyup.enter="saveProxyNoProxy"
                />
              </div>
            </div>
          </template>
        </div>
        <p v-if="proxyError" class="settings-hint proxy-error">
          {{ proxyError }}
        </p>
        <p class="settings-hint">{{ t("settings.general.proxyDesc") }}</p>

        <div class="settings-subgroup">{{ t("settings.general.developerTitle") }}</div>
        <div class="settings-block">
          <div class="setting-row">
            <div class="setting-row-main">
              <div class="setting-row-label">{{ t("settings.general.devtools") }}</div>
              <div class="setting-row-desc">{{ t("settings.general.devtoolsDesc") }}</div>
            </div>
            <div class="setting-row-control">
              <NSwitch :value="devtoolsOn" @update:value="onDevtoolsChange" />
            </div>
          </div>
        </div>

        <template v-if="contextMenuAvailable">
          <div class="settings-subgroup">{{ t("settings.general.integrationTitle") }}</div>
          <div class="settings-block">
            <div class="setting-row">
              <div class="setting-row-main">
                <div class="setting-row-label">{{ t("settings.general.contextMenu") }}</div>
                <div class="setting-row-desc">{{ t("settings.general.contextMenuDesc") }}</div>
              </div>
              <div class="setting-row-control">
                <NSwitch :value="contextMenuOn" @update:value="onContextMenuChange" />
              </div>
            </div>
          </div>
          <p v-if="contextMenuError" class="settings-hint context-menu-error">
            {{ contextMenuError }}
          </p>
        </template>
      </template>
    </NForm>
  </section>
</template>

<style scoped>
/* 分组标题、页面骨架样式已抽到 src/assets/main.css 统一维护 */

.w-select {
  width: 240px;
}

.w-url {
  width: 320px;
}

.proxy-error,
.context-menu-error {
  color: var(--ashell-danger);
}

/* ---------- 主题色（强调色）色板 ---------- */
.accent-swatches {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  /* 行内空间不足时整组保持原宽并换行（13 个预设一行放不下），
     避免色块被压缩成椭圆 */
  flex: none;
  max-width: 420px;
  justify-content: flex-end;
}

.accent-swatch {
  flex: none;
  width: 22px;
  height: 22px;
  padding: 0;
  border: none;
  border-radius: 50%;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: transform 0.12s ease, box-shadow 0.12s ease;
}

.accent-swatch:hover {
  transform: scale(1.12);
}

/* 选中态：与底色之间留一圈面板色缝隙的双环 */
.accent-swatch.active {
  box-shadow:
    0 0 0 2px var(--ashell-panel-bg-soft),
    0 0 0 4px var(--swatch, var(--ashell-primary));
}

/* 自定义取色器压成小方块，与色块同高。注意：NColorPicker 根元素不继承
   父组件 scoped 属性，直接写 .accent-custom 匹配不上，必须走 :deep() */
.accent-swatches > :deep(.accent-custom) {
  flex: none;
  width: 34px;
  overflow: hidden;
  border-radius: 6px;
}

.accent-swatches > :deep(.accent-custom .n-color-picker-trigger) {
  padding: 0 3px;
}

/* 隐藏小方块内的 hex 值文字，纯色块更干净 */
.accent-swatches > :deep(.accent-custom .n-color-picker__value) {
  display: none;
}

/* ---------- 字体设置 ---------- */
.font-scale-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 0;
}

/* 与 .setting-row 同节奏的分隔线（自定义行插在行序列中间，骨架选择器接不上） */
.settings-block > .font-scale-row,
.settings-block > .font-scale-row + .setting-row {
  border-top: 1px solid var(--ashell-border-soft);
}

.font-scale-row :deep(.n-slider) {
  flex: 1;
}

.font-scale-value {
  min-width: 44px;
  text-align: right;
  font-size: 12px;
  color: var(--ashell-text-muted);
  font-variant-numeric: tabular-nums;
}

/* 界面缩放行：滑杆收窄放在右侧控件列里 */
.zoom-control {
  gap: 12px;
}

.zoom-slider {
  width: 220px;
}

.font-input {
  width: 240px;
}
</style>
