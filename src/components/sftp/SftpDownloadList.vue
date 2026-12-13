<script setup lang="ts">
import {
  RiCloseCircleLine,
  RiRefreshLine,
} from "@remixicon/vue"
import { computed } from "vue"
import { NButton, NEmpty, NIcon, NProgress, NTag } from "naive-ui"
import { useI18n } from "vue-i18n"

import type { TransferStatus, TransferTask } from "@/types"
import { humanDuration, humanSize } from "@/utils/humanSize"
import { progressColor } from "@/utils/progressColor"
import { useTransferSpeed } from "@/composables/useTransferSpeed"

interface Props {
  tasks: TransferTask[]
}

const props = defineProps<Props>()
const emit = defineEmits<{
  cancel: [id: string]
  retry: [id: string]
}>()

const { t } = useI18n()
const list = computed(() => props.tasks)
const { speeds } = useTransferSpeed(list)

function percent(task: TransferTask): number {
  if (!task.total || task.total <= 0) return task.status === "done" ? 100 : 0
  return Math.min(100, Math.floor((task.loaded / task.total) * 100))
}

/** 总量未知（total=0，如目录导入）时只展示已传字节数 */
function sizeText(task: TransferTask): string {
  return task.total > 0
    ? `${humanSize(task.loaded)} / ${humanSize(task.total)}`
    : humanSize(task.loaded)
}

function speedText(task: TransferTask): string {
  const bps = speeds.value[task.id]
  if (!bps || bps <= 0) return ""
  return `${humanSize(bps)}/s`
}

function etaText(task: TransferTask): string {
  const bps = speeds.value[task.id]
  if (!bps || bps <= 0 || !task.total || task.total <= task.loaded) return ""
  return t("sftp.transfer.eta", { time: humanDuration((task.total - task.loaded) / bps) })
}

/** running / pending 时按百分比阶梯着色；其它状态交给 NProgress 的 status 处理 */
function barColor(t: TransferTask): string | undefined {
  if (t.status === "running" || t.status === "pending") {
    return progressColor(percent(t))
  }
  return undefined
}

function statusType(s: TransferStatus): "default" | "info" | "success" | "warning" | "error" {
  switch (s) {
    case "running":
      return "info"
    case "done":
      return "success"
    case "error":
      return "error"
    case "cancelled":
      return "warning"
    default:
      return "default"
  }
}

function statusLabel(s: TransferStatus): string {
  switch (s) {
    case "pending":
      return t("common.status.pending")
    case "running":
      return t("common.status.downloading")
    case "done":
      return t("common.status.completed")
    case "error":
      return t("common.status.failed")
    case "cancelled":
      return t("common.status.cancelled")
    default:
      return s
  }
}
</script>

<template>
  <div class="transfer-list">
    <NEmpty v-if="list.length === 0" :description="t('sftp.downloadList.empty')" />
    <div v-for="task in list" :key="task.id" class="transfer-item">
      <div class="row">
        <div class="name" :title="task.filename">{{ task.filename }}</div>
        <NTag size="small" :type="statusType(task.status)" :bordered="false">
          {{ statusLabel(task.status) }}
        </NTag>
      </div>
      <NProgress
        :percentage="percent(task)"
        :status="task.status === 'error' ? 'error' : task.status === 'done' ? 'success' : 'default'"
        :color="barColor(task)"
        :height="6"
        :show-indicator="false"
      />
      <div v-if="task.status === 'running' && speedText(task)" class="speeds">
        <span>{{ speedText(task) }}</span>
        <span v-if="etaText(task)">{{ etaText(task) }}</span>
      </div>
      <div class="meta">
        <span>
          {{ sizeText(task) }}
          <span class="pct">{{ percent(task) }}%</span>
        </span>
        <NButton
          v-if="task.status === 'pending' || task.status === 'running'"
          size="tiny"
          quaternary
          type="error"
          @click="emit('cancel', task.id)"
        >
          <template #icon>
            <NIcon><RiCloseCircleLine /></NIcon>
          </template>
          {{ t("common.cancel") }}
        </NButton>
      </div>
      <div v-if="task.error" class="err-row">
        <span class="err">{{ task.error }}</span>
        <NButton
          v-if="task.status === 'error' && task.retry"
          size="tiny"
          quaternary
          type="warning"
          @click="emit('retry', task.id)"
        >
          <template #icon>
            <NIcon><RiRefreshLine /></NIcon>
          </template>
          {{ t("sftp.transfer.retry") }}
        </NButton>
      </div>
    </div>
  </div>
</template>

<style scoped>
.transfer-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 4px 2px;
  max-height: 60vh;
  overflow-y: auto;
}

.transfer-item {
  border: 1px solid var(--ashell-border-soft);
  border-radius: 8px;
  padding: 8px 10px;
  background: var(--ashell-panel-bg);
}

.row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 6px;
}

.name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-strong);
  font-family: var(--n-font-family-mono);
}

.meta {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-top: 6px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
}

.speeds {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-top: 6px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  font-variant-numeric: tabular-nums;
}

.err-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: 6px;
}

.pct {
  margin-left: 8px;
  color: var(--ashell-text-strong);
  font-variant-numeric: tabular-nums;
}

.err {
  margin-top: 0;
  color: var(--ashell-danger);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  word-break: break-all;
  flex: 1 1 auto;
  min-width: 0;
}
</style>
