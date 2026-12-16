<script setup lang="ts">
import {
  RiArrowLeftRightLine,
  RiComputerLine,
  RiCpuLine,
  RiFolderOpenLine,
  RiMegaphoneLine,
  RiSparklingLine,
  RiStackLine,
  RiTerminalBoxLine,
} from "@remixicon/vue"
import { h } from "vue"
import {
  NBadge,
  NIcon,
  NPopover,
  NTooltip,
  useThemeVars,
} from "naive-ui"

import { useI18n } from "vue-i18n"
import { useBroadcastStore } from "@/stores/broadcast"
import { useSemanticColors } from "@/composables/useSemanticColors"
import BroadcastPopover from "@/components/BroadcastPopover.vue"
import TipWithKeys from "@/components/TipWithKeys.vue"
import type { TerminalTab } from "@/types"

const { t } = useI18n()
// 广播目标徽标色走语义 token：NBadge 的 color prop 只吃字符串，
// 经 useSemanticColors 在主题切换时同步（不要解构，会丢响应性）
const semantic = useSemanticColors()
defineProps<{
  tabs: TerminalTab[]
  activeKey: string
  sftpOpen: boolean
  hostInfoOpen: boolean
  forwardOpen: boolean
  tmuxOpen: boolean
  aiOpen: boolean
  templateOpen: boolean
  /** 本地文件抽屉开关状态 */
  localFilesOpen: boolean
  /** AI 助手功能总开关；关闭时整个 AI 入口不渲染 */
  aiEnabled: boolean
  hasActiveSession: boolean
  /** 任意终端会话可用（含本地 PTY），用于模板命令等不依赖 SSH 的功能 */
  hasTerminalSession: boolean
  /** AI 助手可用性：比 hasActiveSession 宽，本地 PTY tab 也算可用 */
  hasAiSession: boolean
  /** 激活 tab 是本地终端：本地文件抽屉的可用条件 */
  hasLocalTerminal: boolean
}>()

const emit = defineEmits<{
  "toggle-sftp": []
  "toggle-host-info": []
  "toggle-forward": []
  "toggle-tmux": []
  "toggle-ai": []
  "toggle-template": []
  "toggle-local-files": []
}>()

const broadcastStore = useBroadcastStore()
const vars = useThemeVars()

function renderIcon(comp: unknown) {
  return () => h(NIcon, { size: 20 }, { default: () => h(comp as never) })
}
</script>

<template>
  <aside
    class="activity-bar"
    :style="{
      '--ab-bg': vars?.bodyColor ?? 'var(--ashell-panel-bg)',
      '--ab-border': vars?.borderColor ?? 'var(--ashell-border)',
      '--ab-hover': vars?.hoverColor ?? 'var(--ashell-hover)',
    }"
  >
    <!-- 广播：点击展开配置 popover -->
    <NPopover
      trigger="click"
      placement="left-start"
      :show-arrow="false"
    >
      <template #trigger>
        <NTooltip placement="left" :show-arrow="false">
          <template #trigger>
            <button
              class="ab-btn"
              :class="{
                active:
                  broadcastStore.enabled &&
                  broadcastStore.targetKeys.size > 0,
              }"
              type="button"
            >
              <NBadge
                :value="broadcastStore.targetKeys.size"
                :show="
                  broadcastStore.enabled &&
                  broadcastStore.targetKeys.size > 0
                "
                :max="9"
                :color="semantic.warning"
                processing
              >
                <component :is="renderIcon(RiMegaphoneLine)" />
              </NBadge>
            </button>
          </template>
          {{
            broadcastStore.enabled && broadcastStore.targetKeys.size > 0
              ? t("terminal.activityBar.broadcasting", { count: broadcastStore.targetKeys.size })
              : t("terminal.activityBar.broadcast")
          }}
        </NTooltip>
      </template>
      <BroadcastPopover :tabs="tabs" :active-key="activeKey" />
    </NPopover>

    <div class="ab-divider" />

    <!-- 模板命令 -->
    <TipWithKeys placement="left" :show-arrow="false" action="panel.template">
      <template #trigger>
        <button
          class="ab-btn"
          :class="{ active: templateOpen }"
          type="button"
          :disabled="!hasTerminalSession"
          @click="emit('toggle-template')"
        >
          <component :is="renderIcon(RiTerminalBoxLine)" />
        </button>
      </template>
      {{ hasTerminalSession ? t("terminal.activityBar.templates") : t("terminal.activityBar.templatesDisabled") }}
    </TipWithKeys>

    <!-- 文件浏览入口按激活 tab 类型互斥切换：
         本地终端 -> 本地文件；远程（SSH/Telnet/串口）-> SFTP -->
    <NTooltip v-if="hasLocalTerminal" placement="left" :show-arrow="false">
      <template #trigger>
        <button
          class="ab-btn"
          :class="{ active: localFilesOpen }"
          type="button"
          @click="emit('toggle-local-files')"
        >
          <component :is="renderIcon(RiComputerLine)" />
        </button>
      </template>
      {{ t("terminal.activityBar.localFiles") }}
    </NTooltip>

    <TipWithKeys v-else placement="left" :show-arrow="false" action="panel.sftp">
      <template #trigger>
        <button
          class="ab-btn"
          :class="{ active: sftpOpen }"
          type="button"
          :disabled="!hasActiveSession"
          @click="emit('toggle-sftp')"
        >
          <component :is="renderIcon(RiFolderOpenLine)" />
        </button>
      </template>
      {{ hasActiveSession ? t("terminal.activityBar.sftp") : t("terminal.activityBar.sftpDisabled") }}
    </TipWithKeys>

    <!-- 主机信息 -->
    <TipWithKeys placement="left" :show-arrow="false" action="panel.hostInfo">
      <template #trigger>
        <button
          class="ab-btn"
          :class="{ active: hostInfoOpen }"
          type="button"
          :disabled="!hasActiveSession"
          @click="emit('toggle-host-info')"
        >
          <component :is="renderIcon(RiCpuLine)" />
        </button>
      </template>
      {{ hasActiveSession ? t("terminal.activityBar.hostInfo") : t("terminal.activityBar.hostInfoDisabled") }}
    </TipWithKeys>

    <!-- 端口转发 -->
    <TipWithKeys placement="left" :show-arrow="false" action="panel.forward">
      <template #trigger>
        <button
          class="ab-btn"
          :class="{ active: forwardOpen }"
          type="button"
          :disabled="!hasActiveSession"
          @click="emit('toggle-forward')"
        >
          <component :is="renderIcon(RiArrowLeftRightLine)" />
        </button>
      </template>
      {{ hasActiveSession ? t("terminal.activityBar.forward") : t("terminal.activityBar.forwardDisabled") }}
    </TipWithKeys>

    <!-- tmux 会话 -->
    <NTooltip placement="left" :show-arrow="false">
      <template #trigger>
        <button
          class="ab-btn"
          :class="{ active: tmuxOpen }"
          type="button"
          :disabled="!hasActiveSession"
          @click="emit('toggle-tmux')"
        >
          <component :is="renderIcon(RiStackLine)" />
        </button>
      </template>
      {{ hasActiveSession ? t("terminal.activityBar.tmux") : t("terminal.activityBar.tmuxDisabled") }}
    </NTooltip>

    <!-- AI 助手 -->
    <TipWithKeys v-if="aiEnabled" placement="left" :show-arrow="false" action="panel.ai">
      <template #trigger>
        <button
          class="ab-btn"
          :class="{ active: aiOpen }"
          type="button"
          :disabled="!hasAiSession"
          @click="emit('toggle-ai')"
        >
          <component :is="renderIcon(RiSparklingLine)" />
        </button>
      </template>
      {{ hasAiSession ? t("terminal.activityBar.ai") : t("terminal.activityBar.aiDisabled") }}
    </TipWithKeys>
  </aside>
</template>

<style scoped>
.activity-bar {
  position: fixed;
  top: var(--ashell-header-h);
  right: 0;
  bottom: 0;
  width: 44px;
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 8px 0;
  gap: 4px;
  background: var(--ab-bg);
  border-left: 1px solid var(--ab-border);
  z-index: 999;
  user-select: none;
}

.ab-btn {
  width: 36px;
  height: 36px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  color: var(--ashell-text-muted);
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  position: relative;
  flex-shrink: 0;
  transition: background 0.15s ease, color 0.15s ease;
}

.ab-btn:hover:not(:disabled) {
  background: var(--ab-hover);
  color: var(--ashell-text-strong);
}

.ab-btn:disabled {
  opacity: 0.38;
  cursor: not-allowed;
}

.ab-btn.active {
  color: var(--ashell-primary);
  background: color-mix(in srgb, var(--ashell-primary) 14%, transparent);
}

.ab-btn.active::before {
  content: "";
  position: absolute;
  left: -4px;
  top: 50%;
  transform: translateY(-50%);
  width: 3px;
  height: 20px;
  border-radius: 0 2px 2px 0;
  background: var(--ashell-primary);
}

.ab-divider {
  width: 24px;
  height: 1px;
  background: var(--ab-border);
  margin: 2px 0;
  flex-shrink: 0;
}
</style>
