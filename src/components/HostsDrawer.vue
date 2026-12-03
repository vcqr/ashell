<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch, watchEffect } from "vue"
import { NModal, NCard, useMessage } from "naive-ui"
import { useI18n } from "vue-i18n"
import HostTree from "@/components/HostTree.vue"
import HostForm from "@/components/HostForm.vue"
import { useHostStore } from "@/stores/hosts"
import { useApiStore } from "@/stores/api"
import { useHostsPin } from "@/composables/useHostsPin"
import { useDrawerWidth } from "@/composables/useDrawerWidth"
import type { Host, HostCreate, HostNode, HostUpdate } from "@/types"

const props = defineProps<{
  open: boolean
}>()

const emit = defineEmits<{
  "update:open": [value: boolean]
  "open-host": [node: HostNode, forceNew?: boolean]
}>()

const { t } = useI18n()
const store = useHostStore()
const apiStore = useApiStore()
const message = useMessage()
const hostsPinned = useHostsPin()

const formOpen = ref(false)
const formMode = ref<"create" | "edit">("create")
const formInitial = ref<Host | null>(null)
const formDefaultGid = ref<number>(0)
const formSubmitting = ref(false)

const initialized = ref(false)

async function ensureLoaded() {
  if (initialized.value) return
  if (!apiStore.ready) {
    await apiStore.init()
  }
  if (!apiStore.ready) {
    message.error(t("hosts.message.backendNotReady", { error: apiStore.error ?? "unknown" }))
    return
  }
  try {
    await store.refresh()
    initialized.value = true
  } catch (e) {
    message.error(t("hosts.message.loadFailed", { error: String(e) }))
  }
}

onMounted(() => {
  if (props.open) ensureLoaded()
})

watch(
  () => props.open,
  (v) => {
    if (v) ensureLoaded()
  },
)

function onCreateHost(parentGid: number) {
  formMode.value = "create"
  formInitial.value = null
  formDefaultGid.value = parentGid
  formOpen.value = true
}

function onEditHost(host: Host) {
  formMode.value = "edit"
  formInitial.value = host
  formDefaultGid.value = host.gid
  formOpen.value = true
}

async function onFormSubmit(data: HostCreate | HostUpdate) {
  formSubmitting.value = true
  try {
    if (formMode.value === "create") {
      await store.addHost(data as HostCreate)
      message.success(t("hosts.message.created"))
    } else {
      const target = formInitial.value
      if (!target) return
      await store.editHost(target.id, data as HostUpdate)
      message.success(t("hosts.message.saved"))
    }
    formOpen.value = false
  } catch (e) {
    message.error(t("hosts.message.saveFailed", { error: String(e) }))
  } finally {
    formSubmitting.value = false
  }
}

function onFormCancel() {
  if (formSubmitting.value) return
  formOpen.value = false
}

/* ---- resize via right-edge drag handle ---- */
const { width, resizing, onResizeStart } = useDrawerWidth({
  storageKey: "ashell:hosts-width",
  minWidth: 240,
  defaultWidth: 320,
  // Panel anchored to the left edge; width = cursor X.
  anchor: "left",
})

const panelStyle = computed(() => ({
  width: `${width.value}px`,
  // pinned 停靠态直接显隐不滑入：滑入期间内容区让位变量已就位，会看到面板盖在已让位的空白上
  transition: resizing.value || hostsPinned.value
    ? "none"
    : "transform 0.25s ease, box-shadow 0.15s ease",
  transform: props.open ? "translateX(0)" : "translateX(-100%)",
}))

// 固定时内容区让位（App 的 .app-content left 与空态 padding 读同一变量）；
// 变量挂 documentElement，HostsDrawer 是宽度唯一持有者，在此统一维护
watchEffect(() => {
  const w = props.open && hostsPinned.value ? `${width.value}px` : "0px"
  document.documentElement.style.setProperty("--ashell-hosts-width", w)
})

onBeforeUnmount(() => {
  document.documentElement.style.setProperty("--ashell-hosts-width", "0px")
})

function onClose() {
  emit("update:open", false)
}
</script>

<template>
  <Teleport to="body">
    <aside
      class="hosts-panel"
      :class="{ open: props.open, resizing: resizing, pinned: hostsPinned }"
      :style="panelStyle"
      :aria-hidden="!props.open"
    >
      <div class="hosts-body">
        <HostTree
          @close="onClose"
          @open-host="(n: HostNode, forceNew?: boolean) => emit('open-host', n, forceNew)"
          @create-host="onCreateHost"
          @edit-host="onEditHost"
        />
      </div>
      <div
        class="resize-handle"
        :title="t('hosts.drawer.dragToResize')"
        @pointerdown="onResizeStart"
      />
    </aside>
  </Teleport>

  <!-- 表单填写中误触蒙版不应关闭（丢输入）；关闭走取消按钮 / Esc -->
  <NModal v-model:show="formOpen" :mask-closable="false">
    <NCard
      style="width: 760px; max-width: 92vw"
      :title="formMode === 'create' ? t('hosts.drawer.newHost') : t('hosts.drawer.editHost')"
      size="small"
      :bordered="false"
      role="dialog"
      aria-modal="true"
    >
      <HostForm
        :mode="formMode"
        :initial="formInitial"
        :default-gid="formDefaultGid"
        @submit="onFormSubmit"
        @cancel="onFormCancel"
      />
    </NCard>
  </NModal>
</template>

<style scoped>
.hosts-panel {
  position: fixed;
  top: var(--ashell-header-h);
  left: 0;
  bottom: 0;
  background: var(--ashell-panel-bg);
  border-right: 1px solid var(--ashell-border);
  display: flex;
  flex-direction: column;
  z-index: 1000;
  user-select: text;
}

.hosts-panel.open {
  box-shadow: 8px 0 24px var(--ashell-shadow);
}

/* 固定（停靠）态：与主内容并排，不再悬浮 */
.hosts-panel.pinned.open {
  box-shadow: none;
}

.hosts-panel.resizing {
  user-select: none;
}

.hosts-body {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.resize-handle {
  position: absolute;
  top: 0;
  right: -3px;
  width: 6px;
  height: 100%;
  cursor: col-resize;
  z-index: 1;
  background: transparent;
  transition: background 0.15s ease;
}

.resize-handle:hover,
.hosts-panel.resizing .resize-handle {
  background: color-mix(in srgb, var(--ashell-primary) 45%, transparent);
}
</style>
