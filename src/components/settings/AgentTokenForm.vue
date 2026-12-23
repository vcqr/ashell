<script setup lang="ts">
// Agent 令牌表单面板（内联替换「Agent 集成」分区内容，不再用弹窗）：
// 字段太多，弹窗里滚动拥挤；改成列表 ↔ 表单的页面切换，提交 / 返回后回到列表。
// 组件由父级 v-if 挂载，每次进入都是全新实例，直接在 setup 里按 props 初始化。
import { computed, reactive, ref } from "vue"
import {
  NForm,
  NInput,
  NButton,
  NSelect,
  NSwitch,
  NTreeSelect,
  useMessage,
} from "naive-ui"
import { RiArrowLeftLine } from "@remixicon/vue"
import { useI18n } from "vue-i18n"
import type { TreeSelectOption } from "naive-ui"
import { useHostStore } from "@/stores/hosts"
import { ApiError } from "@/api/client"
import { createAgentToken, updateAgentToken, type AgentToken } from "@/api/agentTokens"

type Mode = "create" | "edit"

const props = defineProps<{
  mode: Mode
  /** edit 模式下的目标令牌 */
  token?: AgentToken | null
}>()

const emit = defineEmits<{
  /** 创建成功：把一次性明文交给父组件展示 */
  created: [plain: string]
  /** 创建 / 修改成功后触发，父组件刷新列表并切回 */
  done: []
  /** 取消 / 返回列表 */
  cancel: []
}>()

const { t } = useI18n()
const message = useMessage()
const store = useHostStore()

/** 编辑态回填：scopes 是 JSON 文本，解析失败保持空选择 */
function scopesOf(token?: AgentToken | null) {
  try {
    const s = JSON.parse(token?.scopes ?? "{}") as {
      groups?: number[]
      hosts?: number[]
      caps?: string[]
      allow_dangerous?: boolean
      allow_terminal?: boolean
    }
    const caps = s.caps ?? []
    return {
      groups: s.groups ?? [],
      hosts: s.hosts ?? [],
      dangerous: s.allow_dangerous === true,
      terminal: s.allow_terminal === true,
      hostWrite: caps.includes("host_write"),
      hostDelete: caps.includes("host_delete"),
      sftp: caps.includes("sftp"),
    }
  } catch {
    // scopes 解析失败：保持空选择，由用户重新勾选
    return null
  }
}

const scopes = scopesOf(props.token)

const form = reactive({
  name: props.mode === "edit" ? (props.token?.name ?? "") : "",
  groupIds: scopes?.groups ?? [],
  hostIds: scopes?.hosts ?? [],
  allowDangerous: scopes?.dangerous ?? false,
  allowTerminal: scopes?.terminal ?? false,
  allowHostWrite: scopes?.hostWrite ?? false,
  allowHostDelete: scopes?.hostDelete ?? false,
  allowSftp: scopes?.sftp ?? false,
  expiry: (props.mode === "edit" ? "keep" : "never") as "keep" | "never" | "7" | "30" | "90",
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

void ensureTree()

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
  emit("cancel")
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

  // caps 必须整份重写：编辑态已按当前值回填，未开启的能力位不会丢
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
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <section class="settings-section">
    <!-- 字段太多，弹窗里滚动拥挤：令牌表单改为「列表 ↔ 表单」的内联面板切换 -->
    <div class="agent-token-form-head">
      <NButton size="small" quaternary @click="cancel">
        <template #icon>
          <RiArrowLeftLine />
        </template>
        {{ t("settings.agentTokens.backToList") }}
      </NButton>
      <div class="settings-section-title">{{ title }}</div>
    </div>
    <p class="settings-hint">{{ t("settings.agentTokens.modalHint") }}</p>

    <NForm size="small" :show-feedback="false">
      <!-- 基本信息 -->
      <div class="settings-subgroup">{{ t("settings.agentTokens.formBasic") }}</div>
      <div class="settings-block">
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.name") }}</div>
          </div>
          <div class="setting-row-control w-field">
            <NInput
              v-model:value="form.name"
              :placeholder="t('settings.agentTokens.namePlaceholder')"
            />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.expiry") }}</div>
          </div>
          <div class="setting-row-control w-field">
            <NSelect v-model:value="form.expiry" :options="expiryOptions" />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.opPassword") }}</div>
            <div class="setting-row-desc">
              {{ t("settings.agentTokens.opPasswordHint") }}
            </div>
          </div>
          <div class="setting-row-control w-field">
            <NInput
              v-model:value="form.opPassword"
              type="password"
              show-password-on="click"
              :placeholder="t('settings.agentTokens.opPasswordPlaceholder')"
              @keyup.enter="submit"
            />
          </div>
        </div>
      </div>

      <!-- 授权范围 -->
      <div class="settings-subgroup">{{ t("settings.agentTokens.formScope") }}</div>
      <div class="settings-block">
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.scopeGroups") }}</div>
            <div class="setting-row-desc">{{ t("settings.agentTokens.scopeGroupsHint") }}</div>
          </div>
          <div class="setting-row-control w-field-wide">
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
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.scopeHosts") }}</div>
            <div class="setting-row-desc">{{ t("settings.agentTokens.scopeHostsHint") }}</div>
          </div>
          <div class="setting-row-control w-field-wide">
            <NSelect
              v-model:value="form.hostIds"
              multiple
              clearable
              filterable
              :options="hostOptions"
              :loading="treeLoading"
              :placeholder="t('settings.agentTokens.scopeHostsPlaceholder')"
            />
          </div>
        </div>
      </div>

      <!-- 能力开关 -->
      <div class="settings-subgroup">{{ t("settings.agentTokens.formCaps") }}</div>
      <div class="settings-block">
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.allowDangerous") }}</div>
            <div class="setting-row-desc">{{ t("settings.agentTokens.allowDangerousHint") }}</div>
          </div>
          <div class="setting-row-control">
            <NSwitch v-model:value="form.allowDangerous" />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.allowTerminal") }}</div>
            <div class="setting-row-desc">{{ t("settings.agentTokens.allowTerminalHint") }}</div>
          </div>
          <div class="setting-row-control">
            <NSwitch v-model:value="form.allowTerminal" />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.allowHostWrite") }}</div>
            <div class="setting-row-desc">{{ t("settings.agentTokens.allowHostWriteHint") }}</div>
          </div>
          <div class="setting-row-control">
            <NSwitch v-model:value="form.allowHostWrite" />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.allowHostDelete") }}</div>
            <div class="setting-row-desc">{{ t("settings.agentTokens.allowHostDeleteHint") }}</div>
          </div>
          <div class="setting-row-control">
            <NSwitch v-model:value="form.allowHostDelete" />
          </div>
        </div>
        <div class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ t("settings.agentTokens.allowSftp") }}</div>
            <div class="setting-row-desc">{{ t("settings.agentTokens.allowSftpHint") }}</div>
          </div>
          <div class="setting-row-control">
            <NSwitch v-model:value="form.allowSftp" />
          </div>
        </div>
      </div>
    </NForm>

    <div class="agent-token-form-actions">
      <NButton :disabled="loading" @click="cancel">
        {{ t("common.cancel") }}
      </NButton>
      <NButton type="primary" :loading="loading" @click="submit">
        {{ t("common.confirm") }}
      </NButton>
    </div>
  </section>
</template>

<style scoped>
/* 卡片 / 行 / 标题样式已抽到 src/assets/main.css 统一维护；这里只补表单面板特有布局 */
.agent-token-form-head {
  display: flex;
  align-items: center;
  gap: 10px;
}

/* 标题与返回按钮同行时抵消 main.css 里 .settings-section-title + * 的间距假设 */
.agent-token-form-head + .settings-hint {
  margin: 6px 0 0;
}

/* 卡片内的输入框 / 下拉限宽（同 BackupSection 的 .w-field） */
.w-field {
  width: 320px;
}

/* 多选树 / 多选主机标签较宽，放宽一档 */
.w-field-wide {
  width: 420px;
}

/* 卡片外的底部按钮组：右对齐，补纵向留白 */
.agent-token-form-actions {
  display: flex;
  justify-content: flex-end;
  gap: 12px;
  margin-top: 16px;
}
</style>
