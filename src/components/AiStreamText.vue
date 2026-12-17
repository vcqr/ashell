<script setup lang="ts">
/**
 * AI 流式打字段的显示层：liveText 每 50ms 一拍更新，读取必须隔离在本
 * 子组件内——若由 AiAssistant 模板直接读取，整个面板（含完整消息列表）
 * 会跟随每拍以 20Hz 重建虚拟 DOM，拖垮主线程并挤压终端键盘/回显处理。
 *
 * liveText 属于本消息时显示流式原文（纯文本节点，无 markdown 解析）；
 * 否则渲染默认 slot（父组件的 markdown 全文 / 等待点阵等回退分支，
 * slot 惰性求值，流式期间不执行）。
 */
import { computed } from 'vue'
import { useAiStore } from '@/stores/ai'

const props = defineProps<{
  msgId: number
  /** 流式原文节点的附加 class（父模板原有的 companion class） */
  bodyClass?: string
}>()

// 条件双根（流式 div / slot），不做 attrs 透传，class 经 bodyClass 显式合并
defineOptions({ inheritAttrs: false })

const aiStore = useAiStore()
const live = computed(() =>
  aiStore.liveText?.msgId === props.msgId ? aiStore.liveText.text : null,
)
</script>

<template>
  <div v-if="live !== null" class="streaming-raw" :class="bodyClass">{{ live }}</div>
  <slot v-else />
</template>
