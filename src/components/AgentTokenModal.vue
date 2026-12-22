<script setup lang="ts">
import { computed, reactive, ref, watch } from "vue"
import {
  NModal,
  NCard,
  NForm,
  NFormItem,
  NInput,
  NButton,
  NSpace,
  NText,
  NSelect,
  NSwitch,
  NTreeSelect,
  useMessage,
} from "naive-ui"
import type { TreeSelectOption } from "naive-ui"
import { useI18n } from "vue-i18n"
import { useHostStore } from "@/stores/hosts"
import { ApiError } from "@/api/client"
import {
  createAgentToken,
  updateAgentToken,
  type AgentToken,
} from "@/api/agentTokens"

type Mode = "create" | "edit"

const props = defineProps<{
  show: boolean
  mode: Mode
  /** edit 模式下的目标令牌 */
  token?: AgentToken | null
}>()

const emit = defineEmits<{
  "update:show": [value: boolean]
  /** 创建成功：把一次性明文交给父组件展示 */
  created: [plain: string]
  /** 创建 / 修改完成后触发，父组件刷新列表 */
  done: []
}>()

const { t } = useI18n()
const message = useMessage()
const store = useHostStore()

const form = reactive({
  name: "",
  groupIds: [] as number[],
  hostIds: [] as number[],
  allowDangerous: false,
  allowTerminal: false,
  allowHostWrite: false,
  allowHostDelete: false,
  allowSftp: false,
  /** keep 仅用于编辑：保持原过期时间不变 */
  expiry: "never" as "keep" | "never" | "7" | "30" | "90",
  opPassword: "",
})
const loading = ref(false)
const treeLoading = ref(false)

const title = computed(() =>
  props.mode === "create"
    ? t("settings.agentTokens.modalCreateTitle")
    : t("settings.agentTokens.modalEditTitle"),
)

const expiryOptions = computed(() => {
  const opts = [
    { label: t("settings.agentTokens.expiryNever"), value: "never" },
    { label: t("settings.agentTokens.expiry7"), value: "7" },
    { label: t("settings.agentTokens.expiry30"), value: "30" },
    { label: t("settings.agentTokens.expiry90"), value: "90" },
  ]
  if (props.mode === "edit") {
    opts.unshift({ label: t("settings.agentTokens.expiryKeep"), value: "keep" })
  }
  return opts
})

/** 只含目录的树形选项（勾选目录 = 授权整棵子树） */
const folderOptions = computed<TreeSelectOption[]>(() => {
  function build(list: typeof store.tree): TreeSelectOption[] {
    const out: TreeSelectOption[] = []
    for (const n of list) {
      if (n.type !== "folder") continue
      const children = n.children ? build(n.children) : []
      const opt: TreeSelectOption = { key: n.id, label: n.label }
      if (children.length > 0) opt.children = children
      out.push(opt)
    }
    return out
  }
  return build(store.tree)
})

/** 全部主机（单台白名单；根目录主机只能在这里勾） */
const hostOptions = computed(() =>
  store.hosts.map((h) => ({
    label: `${h.name} (${h.addr}${h.port && h.port !== "22" ? `:${h.port}` : ""})`,
    value: h.id,
  })),
)

function errMsg(e: unknown): string {
  if (e instanceof ApiError) return e.message
  return String(e)
}

async function ensureTree() {
  if (store.tree.length > 0 || store.hosts.length > 0) return
  treeLoading.value = true
  try {
    await store.refresh()
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    treeLoading.value = false
  }
}

watch(
  () => props.show,
  (v) => {
    if (!v) return
    form.name = ""
    form.groupIds = []
    form.hostIds = []
    form.allowDangerous = false
    form.allowTerminal = false
    form.allowHostWrite = false
    form.allowHostDelete = false
    form.allowSftp = false
    form.expiry = props.mode === "edit" ? "keep" : "never"
    form.opPassword = ""

    if (props.mode === "edit" && props.token) {
      form.name = props.token.name
      try {
        const scopes = JSON.parse(props.token.scopes) as {
          groups?: number[]
          hosts?: number[]
          caps?: string[]
          allow_dangerous?: boolean
          allow_terminal?: boolean
        }
        form.groupIds = scopes.groups ?? []
        form.hostIds = scopes.hosts ?? []
        form.allowDangerous = scopes.allow_dangerous === true
        form.allowTerminal = scopes.allow_terminal === true
        // caps 必须回填：保存时整份重写，不回填等于把已开启的能力位清掉
        const caps = scopes.caps ?? []
        form.allowHostWrite = caps.includes("host_write")
        form.allowHostDelete = caps.includes("host_delete")
        form.allowSftp = caps.includes("sftp")
      } catch {
        // scopes 解析失败：保持空选择，由用户重新勾选
      }
    }
    void ensureTree()
  },
)

/** undefined = 不修改；null = 永不过期；字符串 = 指定过期时间（UTC，SQLite datetime 格式） */
function computeExpiresAt(): string | null | undefined {
  if (form.expiry === "keep") return undefined
  if (form.expiry === "never") return null
  const days = Number(form.expiry)
  return new Date(Date.now() + days * 86_400_000)
    .toISOString()
    .slice(0, 19)
    .replace("T", " ")
}

function cancel() {
  emit("update:show", false)
}

async function submit() {
  if (!form.name.trim()) {
    message.warning(t("common.nameRequired"))
    return
  }
  if (form.groupIds.length === 0 && form.hostIds.length === 0) {
    message.warning(t("settings.agentTokens.scopeEmpty"))
    return
  }
  if (!form.opPassword) {
    message.warning(t("settings.agentTokens.opPasswordRequired"))
    return
  }

  const scopes = {
    groups: form.groupIds,
    hosts: form.hostIds,
    caps: [
      "exec",
      ...(form.allowHostWrite ? ["host_write"] : []),
      ...(form.allowHostDelete ? ["host_delete"] : []),
      ...(form.allowSftp ? ["sftp"] : []),
    ],
    allow_dangerous: form.allowDangerous,
    allow_terminal: form.allowTerminal,
  }
  const expiresAt = computeExpiresAt()

  loading.value = true
  try {
    if (props.mode === "create") {
      const r = await createAgentToken({
        name: form.name.trim(),
        scopes,
        expires_at: expiresAt ?? null,
        op_password: form.opPassword,
      })
      message.success(t("settings.agentTokens.created"))
      emit("created", r.plain)
    } else if (props.token) {
      await updateAgentToken(props.token.id, {
        name: form.name.trim(),
        scopes,
        expires_at: expiresAt,
        op_password: form.opPassword,
      })
      message.success(t("settings.agentTokens.updated"))
    }
    emit("done")
    emit("update:show", false)
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <NModal
    :show="show"
    :mask-closable="false"
    @update:show="(v: boolean) => emit('update:show', v)"
  >
    <NCard
      style="width: 520px; max-width: 92vw"
      :title="title"
      size="small"
      :bordered="false"
      role="dialog"
      aria-modal="true"
    >
      <NForm label-placement="top" @submit.prevent="submit">
        <NText
          depth="3"
          style="display: block; margin-bottom: 12px; font-size: calc(13px * var(--ashell-ui-font-scale, 1))"
        >
          {{ t("settings.agentTokens.modalHint") }}
        </NText>

        <NFormItem :label="t('settings.agentTokens.name')">
          <NInput
            v-model:value="form.name"
            :placeholder="t('settings.agentTokens.namePlaceholder')"
          />
        </NFormItem>

        <NFormItem :label="t('settings.agentTokens.scopeGroups')">
          <NTreeSelect
            v-model:value="form.groupIds"
            multiple
            clearable
            :options="folderOptions"
            key-field="key"
            label-field="label"
            children-field="children"
            default-expand-all
            :consistent-menu-width="false"
            :loading="treeLoading"
            :placeholder="t('settings.agentTokens.scopeGroupsPlaceholder')"
          />
        </NFormItem>

        <NFormItem :label="t('settings.agentTokens.scopeHosts')">
          <NSelect
            v-model:value="form.hostIds"
            multiple
            clearable
            filterable
            :options="hostOptions"
            :loading="treeLoading"
            :placeholder="t('settings.agentTokens.scopeHostsPlaceholder')"
          />
        </NFormItem>

        <NFormItem :label="t('settings.agentTokens.allowDangerous')">
          <NSwitch v-model:value="form.allowDangerous" />
          <NText
            depth="3"
            style="margin-left: 10px; font-size: calc(12px * var(--ashell-ui-font-scale, 1))"
          >
            {{ t("settings.agentTokens.allowDangerousHint") }}
          </NText>
        </NFormItem>

        <NFormItem :label="t('settings.agentTokens.allowTerminal')">
          <NSwitch v-model:value="form.allowTerminal" />
          <NText
            depth="3"
            style="margin-left: 10px; font-size: calc(12px * var(--ashell-ui-font-scale, 1))"
          >
            {{ t("settings.agentTokens.allowTerminalHint") }}
          </NText>
        </NFormItem>

        <NFormItem :label="t('settings.agentTokens.allowHostWrite')">
          <NSwitch v-model:value="form.allowHostWrite" />
          <NText
            depth="3"
            style="margin-left: 10px; font-size: calc(12px * var(--ashell-ui-font-scale, 1))"
          >
            {{ t("settings.agentTokens.allowHostWriteHint") }}
          </NText>
        </NFormItem>

        <NFormItem :label="t('settings.agentTokens.allowHostDelete')">
          <NSwitch v-model:value="form.allowHostDelete" />
          <NText
            depth="3"
            style="margin-left: 10px; font-size: calc(12px * var(--ashell-ui-font-scale, 1))"
          >
            {{ t("settings.agentTokens.allowHostDeleteHint") }}
          </NText>
        </NFormItem>

        <NFormItem :label="t('settings.agentTokens.allowSftp')">
          <NSwitch v-model:value="form.allowSftp" />
          <NText
            depth="3"
            style="margin-left: 10px; font-size: calc(12px * var(--ashell-ui-font-scale, 1))"
          >
            {{ t("settings.agentTokens.allowSftpHint") }}
          </NText>
        </NFormItem>

        <NFormItem :label="t('settings.agentTokens.expiry')">
          <NSelect v-model:value="form.expiry" :options="expiryOptions" />
        </NFormItem>

        <NFormItem :label="t('settings.agentTokens.opPassword')">
          <NInput
            v-model:value="form.opPassword"
            type="password"
            show-password-on="click"
            :placeholder="t('settings.agentTokens.opPasswordPlaceholder')"
            @keyup.enter="submit"
          />
        </NFormItem>

        <NSpace justify="end">
          <NButton :disabled="loading" @click="cancel">
            {{ t("common.cancel") }}
          </NButton>
          <NButton type="primary" :loading="loading" @click="submit">
            {{ t("common.confirm") }}
          </NButton>
        </NSpace>
      </NForm>
    </NCard>
  </NModal>
</template>
