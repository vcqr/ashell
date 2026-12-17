import { computed, onBeforeUnmount, ref, watch, watchEffect } from "vue";
import { darkTheme, type GlobalThemeOverrides } from "naive-ui";
import { useI18n } from "vue-i18n";
import { useTerminalStore } from "@/stores/terminal";
import {
  contrastTextColor,
  darken,
  lighten,
  normalizeHex,
  parseHex,
  relativeLuminance,
} from "@/utils/color";
import { notifySettingsChanged } from "@/utils/settingsSync";
import {
  UI_FONT_DEFAULT_STACK,
  UI_MONO_DEFAULT_STACK,
  useUiFont,
} from "@/composables/useUiFont";

export type ThemeMode = "system" | "dark" | "light";
export type ResolvedTheme = "dark" | "light";

const THEME_KEY = "ashell:theme-mode";
const ACCENT_KEY = "ashell:accent-color";

/** 强调色三档（基础/悬停/按下），dark 与 light 主题各一组 */
export interface AccentTriple {
  base: string;
  hover: string;
  pressed: string;
}

export interface AccentPreset {
  /** 预设标识；violet 为内置默认（可由 "" 表示） */
  key: string;
  dark: AccentTriple;
  light: AccentTriple;
}

/** 内置默认强调色（品牌紫）；ACCENT_PRESETS[0]，未知存储值回落到这里 */
const VIOLET_ACCENT: AccentPreset = {
  key: "violet",
  dark: { base: "#6d5ae8", hover: "#8272f0", pressed: "#5a47cf" },
  light: { base: "#5f4fd9", hover: "#6d5ae8", pressed: "#5342c2" },
};

/**
 * 强调色预设：暗色用亮一档、亮色主题底是白/浅灰，压实心按钮文字的
 * 基础色要深一档才能过 WCAG AA（4.5:1），与原品牌紫的分档策略一致。
 */
export const ACCENT_PRESETS: AccentPreset[] = [
  VIOLET_ACCENT,
  {
    key: "indigo",
    dark: { base: "#5b6bf2", hover: "#7683f5", pressed: "#4a56d8" },
    light: { base: "#4552da", hover: "#5b6bf2", pressed: "#3842b8" },
  },
  {
    key: "blue",
    dark: { base: "#4d8dff", hover: "#6da3ff", pressed: "#3d78e6" },
    light: { base: "#2e6be0", hover: "#4d8dff", pressed: "#2758c4" },
  },
  {
    key: "sky",
    dark: { base: "#4db6f8", hover: "#6cc5fa", pressed: "#3a97d8" },
    light: { base: "#0f8fce", hover: "#4db6f8", pressed: "#0c74a9" },
  },
  {
    key: "cyan",
    dark: { base: "#2ec2d4", hover: "#4dd3e2", pressed: "#24a2b3" },
    light: { base: "#0e94a8", hover: "#2ec2d4", pressed: "#0b7c8c" },
  },
  {
    key: "green",
    dark: { base: "#3ecf8e", hover: "#5edda5", pressed: "#31b478" },
    light: { base: "#189a58", hover: "#3ecf8e", pressed: "#127a46" },
  },
  {
    key: "lime",
    dark: { base: "#9ed645", hover: "#ade060", pressed: "#86bd37" },
    light: { base: "#6fa020", hover: "#9ed645", pressed: "#5b8319" },
  },
  {
    key: "gold",
    dark: { base: "#d9a514", hover: "#e6b737", pressed: "#b8890e" },
    light: { base: "#9c7508", hover: "#d9a514", pressed: "#7d5d06" },
  },
  {
    key: "orange",
    dark: { base: "#ef8e38", hover: "#f5a55c", pressed: "#d3762a" },
    light: { base: "#c26a10", hover: "#ef8e38", pressed: "#9c570d" },
  },
  {
    key: "coffee",
    dark: { base: "#c08a52", hover: "#cd9c68", pressed: "#a67440" },
    light: { base: "#9c6a35", hover: "#c08a52", pressed: "#7d5429" },
  },
  {
    key: "rose",
    dark: { base: "#ef5f8a", hover: "#f37ba0", pressed: "#d44f75" },
    light: { base: "#cf3a63", hover: "#ef5f8a", pressed: "#ab2d4f" },
  },
  {
    key: "magenta",
    dark: { base: "#d75ce0", hover: "#e075e8", pressed: "#bf49c8" },
    light: { base: "#b943c2", hover: "#d75ce0", pressed: "#9935a1" },
  },
  {
    key: "graphite",
    dark: { base: "#a5adbb", hover: "#b3bac7", pressed: "#8d95a5" },
    light: { base: "#59606e", hover: "#a5adbb", pressed: "#454c58" },
  },
];

/** 自定义色派生：镜像品牌紫的明暗分档结构（hover 提亮、pressed 压暗） */
function deriveCustomAccent(hex: string, mode: ResolvedTheme): AccentTriple {
  if (mode === "dark") {
    return { base: hex, hover: lighten(hex, 8), pressed: darken(hex, 9) };
  }
  return { base: darken(hex, 10), hover: hex, pressed: darken(hex, 18) };
}

/** 按存储值（预设 key 或 #hex）与当前明暗档解析三档色；未知值回落默认紫 */
export function resolveAccent(value: string, mode: ResolvedTheme): AccentTriple {
  if (value.startsWith("#")) return deriveCustomAccent(value, mode);
  const preset = ACCENT_PRESETS.find((p) => p.key === value) ?? VIOLET_ACCENT;
  return mode === "dark" ? preset.dark : preset.light;
}

function loadAccentColor(): string {
  if (typeof localStorage === "undefined") return "";
  return (localStorage.getItem(ACCENT_KEY) ?? "").trim().toLowerCase();
}

// 模块级单例：设置页与 App 共享同一份强调色状态
const accentColor = ref(loadAccentColor());

/** 设置强调色："" / "violet" 还原默认，#hex 走自定义派生，预设 key 直接生效 */
export function setAccentColor(value: string) {
  const v = value.trim().toLowerCase();
  if (!v || v === "violet") {
    accentColor.value = "";
    notifySettingsChanged();
    return;
  }
  if (v.startsWith("#")) {
    const n = normalizeHex(v);
    if (n) {
      accentColor.value = n;
      notifySettingsChanged();
    }
    return;
  }
  if (ACCENT_PRESETS.some((p) => p.key === v)) {
    accentColor.value = v;
    notifySettingsChanged();
  }
}

watch(accentColor, (v) => {
  try {
    if (v) localStorage.setItem(ACCENT_KEY, v);
    else localStorage.removeItem(ACCENT_KEY);
  } catch {
    // ignore
  }
});

/** 强调色状态（供设置页主题色选择使用；标签在组件内走 i18n） */
export function useAccentColor() {
  return { accentColor, accentPresets: ACCENT_PRESETS, setAccentColor, resolveAccent };
}

function loadThemeMode(): ThemeMode {
  if (typeof localStorage === "undefined") return "system";
  const raw = localStorage.getItem(THEME_KEY);
  return raw === "dark" || raw === "light" || raw === "system" ? raw : "system";
}

function getSystemTheme(): ResolvedTheme {
  if (typeof window === "undefined") return "dark";
  return window.matchMedia("(prefers-color-scheme: light)").matches
    ? "light"
    : "dark";
}

/**
 * 主题管理：主题模式（system/dark/light）、强调色、系统主题监听、Naive UI overrides。
 * themeMode 为可写 ref，供设置窗口经 v-model 修改。
 */
export function useTheme() {
  const terminalStore = useTerminalStore();
  const { t } = useI18n();
  const { uiFontFamily, uiFontMono, uiFontSize } = useUiFont();

  // naive 公共字号档位（默认 14/15/16/12px）按界面字号等比缩放，
  // 组件内从这些档位派生的文字随「字号」设置变化
  const scaledFont = (px: number) =>
    `${Math.round(px * uiFontSize.value * 100) / 100}px`;

  // 自定义字体族拼在默认栈前面（可填多族逗号列表），留空还原默认
  const fontStack = computed(() => {
    const custom = uiFontFamily.value.trim();
    return custom ? `${custom}, ${UI_FONT_DEFAULT_STACK}` : UI_FONT_DEFAULT_STACK;
  });
  const monoStack = computed(() => {
    const custom = uiFontMono.value.trim();
    return custom ? `${custom}, ${UI_MONO_DEFAULT_STACK}` : UI_MONO_DEFAULT_STACK;
  });

  const darkThemeOverrides = computed<GlobalThemeOverrides>(() => {
    const accent = resolveAccent(accentColor.value, "dark");
    // 金色/亮绿/亮青这类高亮度强调色，实心主色按钮改深字保证对比，
    // 其余沿用白字（原品牌紫的处理）
    const buttonText = contrastTextColor(accent.base);
    return {
      common: {
        borderRadius: "8px",
        fontFamily: fontStack.value,
        fontFamilyMono: monoStack.value,
        fontSize: scaledFont(14),
        fontSizeMini: scaledFont(12),
        fontSizeTiny: scaledFont(12),
        fontSizeSmall: scaledFont(14),
        fontSizeMedium: scaledFont(14),
        fontSizeLarge: scaledFont(15),
        fontSizeHuge: scaledFont(16),
        ...accentToOverrides(accent),
        // naive 通用悬停色（下拉选项/菜单项/quaternary 按钮等）染强调色淡色调，
        // 与 --ashell-hover 的暗色档（12%）一致
        hoverColor: `color-mix(in srgb, ${accent.base} 12%, transparent)`,
        // 「按钮色2」三档：quaternary 图标按钮的悬停/按压、secondary 按钮底色，
        // 以及 Tag/Breadcrumb/FloatButton 共用；原为中性灰 rgba(46,51,56,.05~.13)
        buttonColor2: `color-mix(in srgb, ${accent.base} 8%, transparent)`,
        buttonColor2Hover: `color-mix(in srgb, ${accent.base} 12%, transparent)`,
        buttonColor2Pressed: `color-mix(in srgb, ${accent.base} 16%, transparent)`,
        // 关闭/清除图标的悬停底色（抽屉/卡片/弹窗的 ✕、输入框清除按钮等），
        // 原为中性灰 rgba(255,255,255,.12)
        closeColorHover: `color-mix(in srgb, ${accent.base} 12%, transparent)`,
        clearColorHover: `color-mix(in srgb, ${accent.base} 12%, transparent)`,
        // 透明度两层语义（见 main.css --ashell-panel-bg 注释）：bodyColor /
        // Layout.color 是 canvas 层，跟随窗口透明度透出毛玻璃；card/modal/
        // popover/sider/header 是文字承载面，固定不透明保可读
        bodyColor: `rgba(19, 19, 22, ${terminalStore.windowOpacity})`,
        cardColor: "#18181d",
        modalColor: "#18181d",
        popoverColor: "#212128",
        // 暗色 textColor3（alpha .52，5.7:1）本身达 AA 不覆写；placeholder 档
        // （alpha .38，3.6:1）偏虚，提到应用 subtle 档
        placeholderColor: "rgba(255, 255, 255, 0.5)",
      },
      Layout: {
        color: `rgba(19, 19, 22, ${terminalStore.windowOpacity})`,
        siderColor: "#18181d",
        headerColor: "#18181d",
      },
      Tree: {
        nodeTextColor: "rgba(255,255,255,0.85)",
      },
      Button: {
        textColorPrimary: buttonText,
        textColorHoverPrimary: buttonText,
        textColorPressedPrimary: buttonText,
        textColorFocusPrimary: buttonText,
      },
      // 按钮提示气泡（NTooltip）：强调色淡染底 + 浅字，取代纯中性深灰——
      // 色相随主题走但饱和度压低，不抢焦点（原强调色实底太抢眼）。
      // 尺寸紧凑：naive 默认 14px 字 + 8px 14px 内边距 + 距按钮 10px，在
      // 小圆按钮上又大又远。字号对齐 Mini/Tiny 12px 档；间距经
      // peers.Popover 覆写 space/spaceArrow——带 arrow 模式的 margin 取
      // spaceArrow，arrow 已在 main.css 隐藏，两档一并压到 3px。
      // tip-keys 键位段的分隔线颜色在 main.css 按主题适配
      Tooltip: {
        color: `color-mix(in srgb, ${accent.base} 18%, #1c1c22)`,
        textColor: "rgba(255, 255, 255, 0.9)",
        padding: "2px 6px",
        borderRadius: "6px",
        peers: {
          Popover: { fontSize: scaledFont(12), space: "3px", spaceArrow: "3px" },
        },
      },
    };
  });

  /**
 * 提示气泡（浅色主题）底色与文字：强调色淡彩底（base 10% 混白），
 * 文字优先用深强调色（pressed）；高亮度强调色（青/青柠/亮黄自定义等）
 * 的 pressed 对淡彩底对比不足（实测 4.37 / 4.04 / 1.66，WCAG AA 小文本
 * 要求 4.5），不达标时回落深中性字。
 */
function tooltipTextOnTint(base: string, pressed: string): string {
  const rgb = parseHex(base);
  if (!rgb) return "#1f2329";
  const bg = { r: rgb.r * 0.1 + 255 * 0.9, g: rgb.g * 0.1 + 255 * 0.9, b: rgb.b * 0.1 + 255 * 0.9 };
  const lumBg = relativeLuminance(
    `#${[bg.r, bg.g, bg.b].map((c) => Math.round(c).toString(16).padStart(2, "0")).join("")}`,
  );
  const lumText = relativeLuminance(pressed);
  const [hi, lo] = lumBg > lumText ? [lumBg, lumText] : [lumText, lumBg];
  return (hi + 0.05) / (lo + 0.05) >= 4.5 ? pressed : "#1f2329";
}

const lightThemeOverrides = computed<GlobalThemeOverrides>(() => {
    const accent = resolveAccent(accentColor.value, "light");
    const buttonText = contrastTextColor(accent.base);
    return {
      common: {
        borderRadius: "8px",
        fontFamily: fontStack.value,
        fontFamilyMono: monoStack.value,
        fontSize: scaledFont(14),
        fontSizeMini: scaledFont(12),
        fontSizeTiny: scaledFont(12),
        fontSizeSmall: scaledFont(14),
        fontSizeMedium: scaledFont(14),
        fontSizeLarge: scaledFont(15),
        fontSizeHuge: scaledFont(16),
        ...accentToOverrides(accent),
        // naive 通用悬停色染强调色淡色调（原为中性墨色 8%，避免在浅色头部
        // 上隐形的问题由 color-mix 半透明形式天然规避），与 --ashell-hover 亮色档一致
        hoverColor: `color-mix(in srgb, ${accent.base} 8%, transparent)`,
        // 「按钮色2」三档（暗色注释同）：亮底用更低强度
        buttonColor2: `color-mix(in srgb, ${accent.base} 4%, transparent)`,
        buttonColor2Hover: `color-mix(in srgb, ${accent.base} 8%, transparent)`,
        buttonColor2Pressed: `color-mix(in srgb, ${accent.base} 12%, transparent)`,
        closeColorHover: `color-mix(in srgb, ${accent.base} 8%, transparent)`,
        clearColorHover: `color-mix(in srgb, ${accent.base} 8%, transparent)`,
        bodyColor: `rgba(245, 245, 248, ${terminalStore.windowOpacity})`,
        cardColor: "#ffffff",
        modalColor: "#ffffff",
        popoverColor: "#ffffff",
        // 亮色 textColor3 默认实色 #767C82 只有 4.22:1、placeholder 更虚，
        // 都提到 ink 62%（~4.9:1）过 AA
        textColor3: "rgba(20, 24, 33, 0.62)",
        placeholderColor: "rgba(20, 24, 33, 0.62)",
      },
      Layout: {
        color: `rgba(245, 245, 248, ${terminalStore.windowOpacity})`,
        siderColor: "#ffffff",
        headerColor: "#ffffff",
      },
      Tree: {
        nodeTextColor: "rgba(20,24,33,0.86)",
      },
      Button: {
        textColorPrimary: buttonText,
        textColorHoverPrimary: buttonText,
        textColorPressedPrimary: buttonText,
        textColorFocusPrimary: buttonText,
      },
      // 提示气泡（暗色注释同）：浅色主题用白底淡彩 + 深强调色字，
      // 对比不足的高亮度强调色自动回落深中性字（见 tooltipTextOnTint）
      Tooltip: {
        color: `color-mix(in srgb, ${accent.base} 10%, #ffffff)`,
        textColor: tooltipTextOnTint(accent.base, accent.pressed),
        padding: "2px 6px",
        borderRadius: "6px",
        peers: {
          Popover: { fontSize: scaledFont(12), space: "3px", spaceArrow: "3px" },
        },
      },
      // 键位标签（NTag primary）：文字用深一档 pressed——base 色在浅底卡片
      // 上对高亮度强调色（青柠/金）只有约 3-4:1，不达 AA；pressed 全预设
      // ≥4.5。深色主题 base 本身是亮档，保持默认即可
      Tag: {
        textColorPrimary: accent.pressed,
      },
    };
  });

  const themeMode = ref<ThemeMode>(loadThemeMode());
  const systemTheme = ref<ResolvedTheme>(getSystemTheme());

  const resolvedTheme = computed<ResolvedTheme>(() =>
    themeMode.value === "system" ? systemTheme.value : themeMode.value,
  );
  const naiveTheme = computed(() =>
    resolvedTheme.value === "dark" ? darkTheme : null,
  );
  const themeOverrides = computed(() =>
    resolvedTheme.value === "dark"
      ? darkThemeOverrides.value
      : lightThemeOverrides.value,
  );
  const themeTitle = computed(() => {
    if (themeMode.value === "system") {
      const resolved =
        resolvedTheme.value === "dark" ? t("app.theme.dark") : t("app.theme.light");
      return t("app.theme.followSystem", { resolved });
    }
    const mode =
      themeMode.value === "dark" ? t("app.theme.dark") : t("app.theme.light");
    return t("app.theme.current", { mode });
  });

  watch(themeMode, (mode) => {
    try {
      localStorage.setItem(THEME_KEY, mode);
    } catch {
      // ignore
    }
  });

  watchEffect(() => {
    if (typeof document === "undefined") return;
    document.documentElement.dataset.ashellTheme = resolvedTheme.value;
  });

  // 强调色写入根元素内联变量，覆盖 main.css 的 --ashell-primary* 定义；
  // 默认紫时移除内联值，让样式表接管。明暗切换时按当前档重算。
  watchEffect(() => {
    if (typeof document === "undefined") return;
    const el = document.documentElement;
    if (!accentColor.value) {
      el.style.removeProperty("--ashell-primary");
      el.style.removeProperty("--ashell-primary-hover");
      el.style.removeProperty("--ashell-primary-pressed");
      el.style.removeProperty("--ashell-primary-contrast");
      return;
    }
    const accent = resolveAccent(accentColor.value, resolvedTheme.value);
    el.style.setProperty("--ashell-primary", accent.base);
    el.style.setProperty("--ashell-primary-hover", accent.hover);
    el.style.setProperty("--ashell-primary-pressed", accent.pressed);
    // 主色底上的文字色跟随（金/青/绿等亮底换深字）
    el.style.setProperty("--ashell-primary-contrast", contrastTextColor(accent.base));
  });

  if (typeof window !== "undefined") {
    const media = window.matchMedia("(prefers-color-scheme: light)");
    const onSystemThemeChange = () => {
      systemTheme.value = getSystemTheme();
    };
    media.addEventListener("change", onSystemThemeChange);
    onBeforeUnmount(() =>
      media.removeEventListener("change", onSystemThemeChange),
    );
  }

  // 跨窗口设置重放：重读持久化的主题模式与强调色（直接给 ref 赋值，
  // 不经 setAccentColor——那会再广播，形成 A→B→A 风暴）；
  // watchEffect 会自动把 data-ashell-theme 与 --ashell-primary* 刷到本窗口
  function syncFromStorage() {
    themeMode.value = loadThemeMode();
    accentColor.value = loadAccentColor();
  }

  return { themeMode, resolvedTheme, naiveTheme, themeOverrides, themeTitle, syncFromStorage };
}

/** naive 主色四项覆盖 */
function accentToOverrides(accent: AccentTriple) {
  return {
    primaryColor: accent.base,
    primaryColorHover: accent.hover,
    primaryColorPressed: accent.pressed,
    primaryColorSuppl: accent.base,
  };
}
