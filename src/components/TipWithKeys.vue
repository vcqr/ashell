<script setup lang="ts">
/**
 * 带快捷键提示的 NTooltip 封装：在默认插槽文案后追加对应动作的当前键位
 * （如「设置 ⌘,」）。键位经 keybindingStore 实时格式化——跟随用户自定义
 * 键位、mac/win 平台差异与「界面字号」缩放；动作未绑定快捷键时自动省略
 * 键位段，只显示文案。其余 props（placement / show-arrow / trigger 等）
 * 与插槽原样透传 NTooltip，可完全替代 NTooltip 使用。
 */
import { computed, useAttrs } from "vue";
import { NTooltip } from "naive-ui";
import {
  formatBinding,
  useKeybindingStore,
  type ShortcutActionId,
} from "@/stores/keybindings";

defineOptions({ name: "TipWithKeys", inheritAttrs: false });

const props = defineProps<{
  /** 对应快捷键动作 id（stores/keybindings 的 SHORTCUT_ACTIONS），未传则不显示键位 */
  action?: ShortcutActionId;
}>();

const attrs = useAttrs();
const keybindingStore = useKeybindingStore();

/** 当前动作的键位串（如 "⌘," / "Ctrl+,"），未绑定返回空串 */
const keys = computed(() =>
  props.action
    ? formatBinding(keybindingStore.getBinding(props.action)).join("+")
    : "",
);
</script>

<template>
  <NTooltip v-bind="attrs">
    <template #trigger>
      <slot name="trigger" />
    </template>
    <slot />
    <span v-if="keys" class="tip-keys">{{ keys }}</span>
  </NTooltip>
</template>
