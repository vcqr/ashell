<script setup lang="ts">
import { RiCloseLine } from "@remixicon/vue"
import { isTauri, detectMac } from "@/utils/platform"
import { onTitlebarDblclick } from "@/utils/titlebar"
import { onBeforeUnmount, onMounted, ref } from "vue"
import { useI18n } from "vue-i18n"
import { NButton, NIcon } from "naive-ui"

import WindowControls from "@/components/WindowControls.vue"
import SettingsPanel from "@/components/settings/SettingsPanel.vue"
import { listenSettingsGoto, notifySettingsChanged } from "@/utils/settingsSync"

/**
 * 设置独立窗口（顶栏齿轮 / 空状态 / ⌘, / 供应商深链统一弹出，单实例）。
 *
 * 复用同一 index.html，URL query 携带 tab 深链分区；各分区经 invoke/HTTP
 * 直接访问同进程后端，localStorage 同源共享。窗口为无边框自绘 chrome，
 * 样式与 SFTP/AI 独立窗口一致。
 *
 * 主题状态由 App.vue（solo 窗口同样走完整 App 实例）经 props/v-model 下传，
 * 与原 SettingsModal 的接线一致；变更后经 notifySettingsChanged 广播其他
 * 窗口重放（见 utils/settingsSync）。
 */
const props = defineProps<{
  themeMode: "system" | "dark" | "light";
  resolvedTheme: "dark" | "light";
  themeTitle: string;
}>();

const emit = defineEmits<{
  (e: "update:themeMode", value: "system" | "dark" | "light"): void;
}>();

const launch = new URLSearchParams(window.location.search)
const initialTab = launch.get("tab") ?? undefined

const { t } = useI18n()
const isMac = detectMac()

const panelRef = ref<InstanceType<typeof SettingsPanel> | null>(null)
let unlistenGoto: (() => void) | null = null

onMounted(async () => {
  // 深链跳分区：主窗口「添加供应商」等经 ashell:settings-goto 广播；
  // 自窗口 ⌘⇧M 也走同一事件（幂等跳转，无 origin 过滤）
  unlistenGoto = await listenSettingsGoto((tab) => panelRef.value?.setTab(tab))
})
onBeforeUnmount(() => {
  unlistenGoto?.()
  unlistenGoto = null
})

function onThemeModeChange(v: "system" | "dark" | "light") {
  emit("update:themeMode", v)
  // 主题模式写盘由 useTheme 的 watch 完成，这里只负责通知其他窗口重放
  notifySettingsChanged()
}

function closeWindow() {
  if (!isTauri) {
    window.close()
    return
  }
  void import("@tauri-apps/api/window").then(({ getCurrentWindow }) =>
    getCurrentWindow().close(),
  )
}

/** 双击标题栏切换最大化：统一走 onTitlebarDblclick（内建原生路径已被守卫拦下） */
async function toggleMaximize() {
  if (!isTauri) return
  try {
    const { getCurrentWindow } = await import("@tauri-apps/api/window")
    await getCurrentWindow().toggleMaximize()
  } catch {
    // ignore
  }
}
</script>

<template>
  <div class="settingswin-root solo-window">
    <!-- deep：整条子树可拖拽（可交互元素与 ="false" 区域自动排除），与主窗口头部同策略 -->
    <header
      class="settingswin-header"
      data-tauri-drag-region="deep"
      @dblclick="onTitlebarDblclick($event, toggleMaximize)"
    >
      <WindowControls v-if="isMac && isTauri" />
      <div class="brand">
        <div class="brand-logo">
          <img src="/icon.png" alt="AShell" />
        </div>
        <span class="brand-name">{{ t("settings.title") }}</span>
      </div>
      <nav class="drag-spacer" />
      <NButton
        quaternary
        circle
        size="small"
        data-tauri-drag-region="false"
        :title="t('settings.close')"
        @click="closeWindow"
      >
        <template #icon>
          <NIcon><RiCloseLine /></NIcon>
        </template>
      </NButton>
      <WindowControls v-if="!isMac && isTauri" />
    </header>
    <div class="settingswin-body">
      <SettingsPanel
        ref="panelRef"
        :theme-mode="props.themeMode"
        :resolved-theme="props.resolvedTheme"
        :theme-title="props.themeTitle"
        :initial-tab="initialTab"
        @update:theme-mode="onThemeModeChange"
      />
    </div>
  </div>
</template>

<style scoped>
.settingswin-root {
  height: 100vh;
  width: 100vw;
  background: var(--ashell-panel-bg);
  --ashell-activity-w: 0px;
  display: flex;
  flex-direction: column;
}

.settingswin-header {
  height: var(--ashell-header-h);
  display: flex;
  align-items: center;
  padding: 0 12px;
  gap: 8px;
  position: relative;
  z-index: 10;
  flex-shrink: 0;
  background: var(--ashell-panel-bg);
  border-bottom: 1px solid var(--ashell-border);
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

.drag-spacer {
  flex: 1;
  height: 100%;
  min-width: 0;
  -webkit-app-region: no-drag;
}

.settingswin-body {
  flex: 1;
  min-height: 0;
  display: flex;
  overflow: hidden;
}
</style>
