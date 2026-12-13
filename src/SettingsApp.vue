<script setup lang="ts">
/**
 * 设置独立窗口的轻量根组件（settings.html 独立入口，不经 App.vue）。
 *
 * 设置窗口只需要：主题/语言/i18n、窗口外观自应用、设置面板本体与跨窗口
 * 同步——不挂 useTabs/usePanels/终端/AI 面板等主窗口重型设施，启动只需
 * 百毫秒级。窗口以 visible:false 创建（newWindow.ts），挂载 + 双 rAF
 * （合成器提交首帧）后 show，首帧即真实面板，无黑闪。
 */
import { computed, onBeforeUnmount, onMounted, watch } from "vue";
import {
  NConfigProvider,
  NMessageProvider,
  NDialogProvider,
  NNotificationProvider,
  zhCN,
  enUS,
  dateZhCN,
  dateEnUS,
} from "naive-ui";
import { currentLocale } from "@/locales";

import SettingsWindow from "@/components/SettingsWindow.vue";
import { isTauri } from "@/utils/platform";
import { installTauriDblclickGuard } from "@/utils/titlebar";
import { installDevtoolsShortcut } from "@/utils/devtools";
import { initWindowRounded } from "@/composables/useWindowRounded";
import { applySavedUiZoom, syncUiFontFromStorage } from "@/composables/useUiFont";
import { useTheme } from "@/composables/useTheme";
import { syncLocaleFromStorage } from "@/locales";
import { installSettingsSync, emitSettingsGoto } from "@/utils/settingsSync";
import { useApiStore } from "@/stores/api";
import { useTerminalStore } from "@/stores/terminal";
import { useStartupStore } from "@/stores/startup";
import { useKeybindingStore, matchesBinding } from "@/stores/keybindings";

const naiveLocale = computed(() =>
  currentLocale.value === "zh-CN" ? zhCN : enUS,
);
const naiveDateLocale = computed(() =>
  currentLocale.value === "zh-CN" ? dateZhCN : dateEnUS,
);

const {
  themeMode,
  resolvedTheme,
  naiveTheme,
  themeOverrides,
  themeTitle,
  syncFromStorage: syncThemeFromStorage,
} = useTheme();

// ── 窗口级引导（对齐主窗口 useWindowControls 中与终端无关的部分）──
initWindowRounded();
installTauriDblclickGuard();
installDevtoolsShortcut();

const apiStore = useApiStore();
apiStore.init();

const terminalStore = useTerminalStore();
// 窗口透明度/毛玻璃自应用 + 壁纸拉取（窗口外观全部由此重放，含 CSS 变量）
terminalStore.reloadWindowAppearance();
// 界面字号缩放（原生 pageZoom）在首帧 show 前应用，避免启动后再缩放闪跳
applySavedUiZoom();
// GeneralSection 的界面字体列表依赖系统字体缓存
void terminalStore.loadSystemFonts();

// ── 跨窗口设置重放（与 App.vue 同款）──
const keybindingStore = useKeybindingStore();
void installSettingsSync(() => {
  syncThemeFromStorage();
  syncUiFontFromStorage();
  syncLocaleFromStorage();
  keybindingStore.reload();
  terminalStore.reloadWindowAppearance();
});

// ── AI daemon 预热门控（与 App.vue 同款）──
// 设置窗口里切换「AI 助手」开关时从这里拉起/预热；主窗口的 watch 感知不到
// 本窗口的 store 变化，两边各装一份（invoke 是进程级的，幂等无害）
const startupStore = useStartupStore();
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

// ── 窗口内快捷键（对齐 App.vue solo 分支的重定向语义）──
// ⌘, 关闭本窗口；⌘⇧M 就地跳供应商分区。录制中跳过，让录制器独占按键。
function closeSelfWindow() {
  if (!isTauri) {
    window.close();
    return;
  }
  void import("@tauri-apps/api/window").then(({ getCurrentWindow }) =>
    getCurrentWindow().close(),
  );
}
function onKeydown(e: KeyboardEvent) {
  if (keybindingStore.recording) return;
  if (matchesBinding(keybindingStore.getBinding("panel.settings"), e)) {
    e.preventDefault();
    e.stopPropagation();
    closeSelfWindow();
    return;
  }
  if (matchesBinding(keybindingStore.getBinding("panel.aiProviders"), e)) {
    e.preventDefault();
    e.stopPropagation();
    emitSettingsGoto("ai-providers");
  }
}
window.addEventListener("keydown", onKeydown, true);
onBeforeUnmount(() => {
  window.removeEventListener("keydown", onKeydown, true);
});

// ── 挂载后双 rAF 再 show：等合成器提交面板首帧，窗口出现即真实内容 ──
onMounted(() => {
  if (!isTauri) return;
  void import("@tauri-apps/api/window").then(({ getCurrentWindow }) => {
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        getCurrentWindow().show().catch(() => {
          // ignore：index.html 内联脚本 3 秒兜底
        });
      }),
    );
  });
});
</script>

<template>
  <NConfigProvider :theme="naiveTheme" :theme-overrides="themeOverrides" :locale="naiveLocale" :date-locale="naiveDateLocale">
    <NMessageProvider>
      <NDialogProvider>
        <NNotificationProvider>
          <SettingsWindow
            v-model:theme-mode="themeMode"
            :resolved-theme="resolvedTheme"
            :theme-title="themeTitle"
          />
        </NNotificationProvider>
      </NDialogProvider>
    </NMessageProvider>
  </NConfigProvider>
</template>
