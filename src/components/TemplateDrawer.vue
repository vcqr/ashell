<script setup lang="ts">
import {
  RiAddLine,
  RiCloseLine,
  RiDeleteBinLine,
  RiEditLine,
  RiSearchLine,
  RiTerminalBoxLine,
} from "@remixicon/vue";
import { ref, computed, watch, onMounted } from "vue";
import {
  NButton,
  NCard,
  NForm,
  NFormItem,
  NIcon,
  NInput,
  NModal,
  NPopconfirm,
  NSpace,
  NScrollbar,
  useMessage,
} from "naive-ui";

import { useI18n } from "vue-i18n";
import { useTemplateStore } from "@/stores/templates";
import { getRecentCommands } from "@/composables/useCommandSuggest";
import type { CommandTemplate } from "@/types";
import { usePanelSwitchClosed } from "@/composables/usePanels";

const props = defineProps<{
  open: boolean;
}>();

const emit = defineEmits<{
  "update:open": [value: boolean];
  "run": [command: string];
}>();

// 被互斥切换关闭：跳过离场滑动动画，避免旧面板滑出与新面板滑入交叠出重影
const switchClosed = usePanelSwitchClosed("template");

const { t } = useI18n();
const message = useMessage();
const store = useTemplateStore();

const search = ref("");
const showForm = ref(false);
const editingId = ref<number | null>(null);
const formTitle = ref("");
const formCommand = ref("");
const formDescription = ref("");
const historySearch = ref("");
const allHistory = ref<string[]>([]);

const filteredHistory = computed(() => {
  const q = historySearch.value.trim().toLowerCase();
  if (!q) return allHistory.value;
  return allHistory.value.filter((cmd) => cmd.toLowerCase().includes(q));
});

function loadHistory() {
  allHistory.value = getRecentCommands(500);
}

function pickHistory(cmd: string) {
  formCommand.value = cmd;
}

const filtered = computed(() => {
  const q = search.value.trim().toLowerCase();
  if (!q) return store.templates;
  return store.templates.filter(
    (t) =>
      t.title.toLowerCase().includes(q) ||
      t.command.toLowerCase().includes(q) ||
      (t.description ?? "").toLowerCase().includes(q),
  );
});

onMounted(() => {
  store.load();
});

watch(
  () => props.open,
  (open) => {
    if (open) store.load();
  },
);

function onClose() {
  emit("update:open", false);
}

function runCommand(cmd: string) {
  emit("run", cmd);
}

function openCreate() {
  editingId.value = null;
  formTitle.value = "";
  formCommand.value = "";
  formDescription.value = "";
  historySearch.value = "";
  loadHistory();
  showForm.value = true;
}

function openEdit(tpl: CommandTemplate) {
  editingId.value = tpl.id;
  formTitle.value = tpl.title;
  formCommand.value = tpl.command;
  formDescription.value = tpl.description ?? "";
  historySearch.value = "";
  loadHistory();
  showForm.value = true;
}

async function submitForm() {
  const title = formTitle.value.trim();
  const command = formCommand.value.trim();
  if (!title) {
    message.warning(t("templates.message.titleRequired"));
    return;
  }
  if (!command) {
    message.warning(t("templates.message.commandRequired"));
    return;
  }

  if (editingId.value !== null) {
    const ok = await store.edit(editingId.value, {
      title,
      command,
      description: formDescription.value.trim() || null,
    });
    if (ok) message.success(t("templates.message.updated"));
    else message.error(t("templates.message.updateFailed"));
  } else {
    const ok = await store.add({
      title,
      command,
      description: formDescription.value.trim() || null,
    });
    if (ok) message.success(t("templates.message.created"));
    else message.error(t("templates.message.createFailed"));
  }
  showForm.value = false;
}

async function onDelete(id: number) {
  await store.remove(id);
  message.success(t("templates.message.deleted"));
}
</script>

<template>
  <Teleport to="body">
    <aside
      class="tpl-panel"
      :class="{ open: props.open, 'switch-closed': switchClosed }"
      :aria-hidden="!props.open"
    >
      <header class="panel-header">
        <NSpace align="center" :size="8">
          <NIcon :size="16"><RiTerminalBoxLine /></NIcon>
          <span class="drawer-title">{{ t("templates.title") }}</span>
        </NSpace>
        <NSpace :size="6" align="center" :wrap="false">
          <NButton size="small" type="primary" @click="openCreate">
            <template #icon>
              <NIcon><RiAddLine /></NIcon>
            </template>
            {{ t("templates.newButton") }}
          </NButton>
          <NButton
            size="small"
            quaternary
            circle
            :title="t('templates.close')"
            @click="onClose"
          >
            <template #icon>
              <NIcon><RiCloseLine /></NIcon>
            </template>
          </NButton>
        </NSpace>
      </header>

      <div class="search-bar">
        <NInput
          v-model:value="search"
          :placeholder="t('templates.searchPlaceholder')"
          clearable
          size="small"
        >
          <template #prefix>
            <NIcon :size="14"><RiSearchLine /></NIcon>
          </template>
        </NInput>
      </div>

      <div class="panel-body">
        <NScrollbar>
          <div v-if="filtered.length === 0" class="empty-state">
            {{ store.templates.length === 0 ? t("templates.empty") : t("templates.noMatch") }}
          </div>
          <div v-else class="tpl-list">
            <div
              v-for="tpl in filtered"
              :key="tpl.id"
              class="tpl-item"
            >
              <!-- 运行模板命令的主操作：用原生 button 保证键盘可达与读屏可发现 -->
              <button
                type="button"
                class="tpl-info"
                @click="runCommand(tpl.command)"
              >
                <div class="tpl-title">{{ tpl.title }}</div>
                <div class="tpl-command"><code>{{ tpl.command }}</code></div>
                <div v-if="tpl.description" class="tpl-desc">{{ tpl.description }}</div>
              </button>
              <div class="tpl-actions">
                <button
                  class="tpl-action-btn"
                  :title="t('templates.edit')"
                  @click="openEdit(tpl)"
                >
                  <NIcon :size="14"><RiEditLine /></NIcon>
                </button>
                <NPopconfirm @positive-click="onDelete(tpl.id)">
                  <template #trigger>
                    <button
                      class="tpl-action-btn danger"
                      :title="t('templates.delete')"
                    >
                      <NIcon :size="14"><RiDeleteBinLine /></NIcon>
                    </button>
                  </template>
                  {{ t("templates.deleteConfirm", { name: tpl.title }) }}
                </NPopconfirm>
              </div>
            </div>
          </div>
        </NScrollbar>
      </div>

      <!-- Create / Edit modal -->
      <NModal v-model:show="showForm" :mask-closable="false">
        <NCard
          style="width: min(460px, 90vw)"
          :title="editingId !== null ? t('templates.editTitle') : t('templates.newTitle')"
          :bordered="false"
          role="dialog"
          aria-modal="true"
        >
          <NForm label-placement="top" size="small">
            <NFormItem :label="t('templates.form.title')">
              <NInput
                v-model:value="formTitle"
                :placeholder="t('templates.form.titlePlaceholder')"
              />
            </NFormItem>
            <NFormItem :label="t('templates.form.command')">
              <NInput
                v-model:value="formCommand"
                type="textarea"
                :autosize="{ minRows: 2, maxRows: 6 }"
                :placeholder="t('templates.form.commandPlaceholder')"
              />
            </NFormItem>
            <NFormItem v-if="allHistory.length > 0" :label="t('templates.form.pickFromHistory')">
              <div class="history-picker">
                <NInput
                  v-model:value="historySearch"
                  size="small"
                  clearable
                  :placeholder="t('templates.form.historyPlaceholder')"
                >
                  <template #prefix>
                    <NIcon :size="14"><RiSearchLine /></NIcon>
                  </template>
                </NInput>
                <div v-if="filteredHistory.length > 0" class="history-list">
                  <div
                    v-for="cmd in filteredHistory.slice(0, 50)"
                    :key="cmd"
                    class="history-item"
                    :title="cmd"
                    @click="pickHistory(cmd)"
                  >
                    <code>{{ cmd }}</code>
                  </div>
                </div>
                <div v-else class="history-empty">{{ t("templates.form.noHistoryMatch") }}</div>
              </div>
            </NFormItem>
            <NFormItem :label="t('templates.form.description')">
              <NInput
                v-model:value="formDescription"
                :placeholder="t('templates.form.descriptionPlaceholder')"
              />
            </NFormItem>
          </NForm>
          <template #footer>
            <NSpace justify="end">
              <NButton @click="showForm = false">{{ t("templates.form.cancel") }}</NButton>
              <NButton type="primary" @click="submitForm">{{ t("templates.form.submit") }}</NButton>
            </NSpace>
          </template>
        </NCard>
      </NModal>
    </aside>
  </Teleport>
</template>

<style scoped>
.tpl-panel {
  position: fixed;
  top: var(--ashell-header-h);
  right: var(--ashell-activity-w, 0px);
  bottom: 0;
  width: 360px;
  background: var(--ashell-panel-bg);
  border-left: 1px solid var(--ashell-border);
  display: flex;
  flex-direction: column;
  z-index: 1000;
  /* 关闭态平移叠加活动栏宽度：面板锚定 right: var(--ashell-activity-w)，
     只平移自身宽度会残留一条活动栏宽度的面板左缘盖住活动栏 */
  transform: translateX(calc(100% + var(--ashell-activity-w, 0px)));
  transition: transform 0.25s ease, box-shadow 0.15s ease;
  user-select: text;
}

.tpl-panel.open {
  transform: translateX(0);
  box-shadow: -8px 0 24px var(--ashell-shadow);
  /* 浮层抽屉永远盖在固定（停靠）面板之上（固定面板豁免互斥会并存） */
  z-index: 1010;
}

/* 被互斥切换关闭：跳过离场滑动，避免与新面板滑入交叠出重影 */
.tpl-panel.switch-closed {
  transition: none;
}

.panel-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  /* 与各抽屉统一的紧凑头部规格（同 SftpDrawer） */
  padding: 6px 12px;
  border-bottom: 1px solid var(--ashell-border-soft);
  flex-shrink: 0;
}

.drawer-title {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
}

.search-bar {
  padding: 8px 14px;
  border-bottom: 1px solid var(--ashell-border-soft);
  flex-shrink: 0;
}

.panel-body {
  flex: 1;
  min-height: 0;
}

.empty-state {
  text-align: center;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  padding: 32px 0;
}

.tpl-list {
  display: flex;
  flex-direction: column;
  padding: 8px;
  gap: 4px;
}

.tpl-item {
  display: flex;
  align-items: stretch;
  gap: 4px;
  padding: 8px 10px;
  border-radius: 8px;
  transition: background 0.15s ease;
}

.tpl-item:hover {
  background: color-mix(in srgb, var(--ashell-primary) 10%, transparent);
}

.tpl-info {
  flex: 1;
  min-width: 0;
  cursor: pointer;
  /* 原生 button 重置：视觉与原 div 一致 */
  display: block;
  width: 100%;
  text-align: left;
  background: none;
  border: none;
  padding: 0;
  font: inherit;
  color: inherit;
}

.tpl-info:focus-visible {
  outline: 2px solid var(--ashell-primary, #6d5ae8);
  outline-offset: 2px;
  border-radius: 4px;
}

.tpl-title {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
  margin-bottom: 2px;
}

.tpl-command {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tpl-command code {
  font-family: var(--ashell-mono);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
}

.tpl-desc {
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  margin-top: 2px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.tpl-actions {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex-shrink: 0;
  opacity: 0;
  transition: opacity 0.15s ease;
}

.tpl-item:hover .tpl-actions {
  opacity: 1;
}

.tpl-action-btn {
  width: 24px;
  height: 24px;
  border: none;
  border-radius: 5px;
  background: transparent;
  cursor: pointer;
  color: var(--ashell-text-subtle);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  transition: color 0.15s ease, background 0.15s ease;
}

.tpl-action-btn:hover {
  background: color-mix(in srgb, var(--ashell-primary) 18%, transparent);
  color: var(--ashell-text-strong);
}

.tpl-action-btn.danger:hover {
  background: color-mix(in srgb, var(--ashell-danger) 20%, transparent);
  color: var(--ashell-danger);
}

/* ── History picker (inside form modal) ── */

.history-picker {
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.history-list {
  max-height: 160px;
  overflow-y: auto;
  border: 1px solid var(--ashell-border-soft);
  border-radius: 6px;
  padding: 4px;
}

.history-item {
  padding: 4px 8px;
  border-radius: 4px;
  cursor: pointer;
  transition: background 0.12s ease;
}

.history-item:hover {
  background: color-mix(in srgb, var(--ashell-primary) 12%, transparent);
}

.history-item code {
  font-family: var(--ashell-mono);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text);
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.history-empty {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  text-align: center;
  padding: 8px 0;
}
</style>
