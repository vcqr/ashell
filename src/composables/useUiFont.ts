import { computed, ref, watch, watchEffect } from "vue";
import { isTauri } from "@/utils/platform";
import { notifySettingsChanged } from "@/utils/settingsSync";

/**
 * 界面字体设置：字号（仅文字缩放）+ 界面缩放（整体缩放）+ 自定义字体族。
 *
 * 字号走 CSS 变量 --ashell-ui-font-scale：全项目 font-size 声明统一写成
 * calc(Npx * var(--ashell-ui-font-scale, 1))，naive-ui 公共字号档位在
 * useTheme 里按同比例缩放；布局尺寸（宽高/间距）不受影响。
 * 界面缩放走 Tauri 原生页面缩放（WKWebView pageZoom / WebView2 zoom），
 * 等效浏览器级 zoom：引擎自行重排视口、悬浮层坐标一致、画布按新精度重采样。
 * 不用根元素 CSS zoom——WKWebView 不随之重算视口（内容溢出错乱），且会让
 * JS 定位的弹层（naive-ui Binder 等）按倍率错位。
 * 状态为模块级单例：多处调用共享同一份 ref，watch 直接注册在模块层。
 */

export type UiFontScalePresetKey = "small" | "standard" | "large" | "xlarge";

const SIZE_KEY = "ashell:ui-font-size";
const ZOOM_KEY = "ashell:ui-font-scale";
const FAMILY_KEY = "ashell:ui-font-family";
const MONO_KEY = "ashell:ui-font-mono";

export const UI_FONT_SCALE_MIN = 0.8;
export const UI_FONT_SCALE_MAX = 1.3;
export const UI_FONT_SCALE_STEP = 0.05;

/** 字号与界面缩放共用的小/标准/大/特大档位值 */
export const UI_FONT_SCALE_PRESETS: { key: UiFontScalePresetKey; value: number }[] = [
  { key: "small", value: 0.9 },
  { key: "standard", value: 1 },
  { key: "large", value: 1.1 },
  { key: "xlarge", value: 1.25 },
];

/** 界面字体默认栈（与 main.css body 一致）；自定义值拼在前面 */
export const UI_FONT_DEFAULT_STACK =
  "'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif";
/** 等宽字体默认栈（与 main.css --ashell-mono 一致） */
export const UI_MONO_DEFAULT_STACK =
  "'Fira Code', 'JetBrains Mono', Menlo, Consolas, monospace";

function loadRatio(key: string): number {
  if (typeof localStorage === "undefined") return 1;
  const n = Number(localStorage.getItem(key));
  // getItem 未命中返回 null，Number(null) === 0，须视为无效回落 1（标准/100%）
  if (!Number.isFinite(n) || n <= 0) return 1;
  return Math.min(UI_FONT_SCALE_MAX, Math.max(UI_FONT_SCALE_MIN, n));
}

function loadFamily(key: string): string {
  if (typeof localStorage === "undefined") return "";
  return localStorage.getItem(key) ?? "";
}

/** 单个含空格且未加引号的字体名补上引号（多族栈/已含引号的原样保留） */
function normalizeFamily(value: string): string {
  const s = value.trim();
  if (!s || s.includes('"') || s.includes("'") || s.includes(",")) return s;
  return /\s/.test(s) ? `"${s}"` : s;
}

/** 字号（仅文字缩放比例） */
const uiFontSize = ref(loadRatio(SIZE_KEY));
/** 界面缩放（整体缩放比例，含布局） */
const uiZoom = ref(loadRatio(ZOOM_KEY));
const uiFontFamily = ref(loadFamily(FAMILY_KEY));
const uiFontMono = ref(loadFamily(MONO_KEY));

// 字号与字体族变量落到根元素（字号始终显式落值，main.css 全量消费）
if (typeof document !== "undefined") {
  watchEffect(() => {
    const el = document.documentElement;
    el.style.setProperty("--ashell-ui-font-scale", String(uiFontSize.value));
    const fam = normalizeFamily(uiFontFamily.value);
    if (fam) el.style.setProperty("--ashell-ui-font", fam);
    else el.style.removeProperty("--ashell-ui-font");
    const mono = normalizeFamily(uiFontMono.value);
    if (mono) el.style.setProperty("--ashell-mono", mono);
    else el.style.removeProperty("--ashell-mono");
  });
}

/** 通过 Tauri 原生页面缩放应用界面缩放；非桌面形态（浏览器开发）忽略 */
export function applyUiZoom(scale: number): void {
  if (!isTauri) return;
  void import("@tauri-apps/api/webview")
    .then(({ getCurrentWebview }) => getCurrentWebview().setZoom(scale))
    .catch(() => {
      // ignore：权限缺失或窗口已关闭
    });
}

let zoomTimer: ReturnType<typeof setTimeout> | null = null;

// 界面缩放滑杆拖动期间 IPC 频繁，防抖合并后再下发
watch(uiZoom, () => {
  if (!isTauri) return;
  if (zoomTimer !== null) clearTimeout(zoomTimer);
  zoomTimer = setTimeout(() => {
    zoomTimer = null;
    applyUiZoom(uiZoom.value);
  }, 80);
});

// 持久化（字体族 trim 后落盘）
watch([uiFontSize, uiZoom, uiFontFamily, uiFontMono], ([size, zoom, fam, mono]) => {
  try {
    localStorage.setItem(SIZE_KEY, String(size));
    localStorage.setItem(ZOOM_KEY, String(zoom));
    const f = fam.trim();
    const m = mono.trim();
    if (f) localStorage.setItem(FAMILY_KEY, f);
    else localStorage.removeItem(FAMILY_KEY);
    if (m) localStorage.setItem(MONO_KEY, m);
    else localStorage.removeItem(MONO_KEY);
  } catch {
    // ignore
  }
});

/**
 * 启动时同步持久化的界面缩放值。由 useWindowControls 在首帧 show 之前调用，
 * 避免窗口显示后再缩放造成闪跳。
 */
export function applySavedUiZoom(): void {
  applyUiZoom(uiZoom.value);
}

/**
 * 跨窗口设置重放：重读持久化的字号/缩放/字体族（直接给 ref 赋值，不经
 * set* 动作入口——那会再广播，形成 A→B→A 风暴）。CSS 变量由上方 watchEffect
 * 自动刷新；界面缩放由 uiZoom 的防抖 watch 自动 applyUiZoom 到本窗口。
 */
export function syncUiFontFromStorage(): void {
  uiFontSize.value = loadRatio(SIZE_KEY);
  uiZoom.value = loadRatio(ZOOM_KEY);
  uiFontFamily.value = loadFamily(FAMILY_KEY);
  uiFontMono.value = loadFamily(MONO_KEY);
}

/**
 * 界面字体设置。ref 为可写状态，设置页直接 v-model；
 * setFontSize / setUiZoom / resetUiFont 为动作入口。
 */
export function useUiFont() {
  const activeSizePreset = computed<UiFontScalePresetKey | null>(() => {
    const found = UI_FONT_SCALE_PRESETS.find(
      (p) => Math.abs(p.value - uiFontSize.value) < 0.001,
    );
    return found?.key ?? null;
  });

  function setFontSize(v: number) {
    uiFontSize.value = Math.min(UI_FONT_SCALE_MAX, Math.max(UI_FONT_SCALE_MIN, v));
    notifySettingsChanged();
  }

  function setSizePreset(key: UiFontScalePresetKey) {
    const preset = UI_FONT_SCALE_PRESETS.find((p) => p.key === key);
    if (preset) {
      uiFontSize.value = preset.value;
      notifySettingsChanged();
    }
  }

  function setUiZoom(v: number) {
    uiZoom.value = Math.min(UI_FONT_SCALE_MAX, Math.max(UI_FONT_SCALE_MIN, v));
    notifySettingsChanged();
  }

  function resetUiFont() {
    uiFontSize.value = 1;
    uiZoom.value = 1;
    uiFontFamily.value = "";
    uiFontMono.value = "";
    notifySettingsChanged();
  }

  return {
    uiFontSize,
    uiZoom,
    uiFontFamily,
    uiFontMono,
    activeSizePreset,
    setFontSize,
    setSizePreset,
    setUiZoom,
    resetUiFont,
  };
}
