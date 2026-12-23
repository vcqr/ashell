<script setup lang="ts">
import { computed, onMounted, ref } from "vue"
import {
  NButton,
  NSpace,
  NTag,
  NModal,
  NCard,
  NInput,
  NSelect,
  NText,
  NProgress,
  useMessage,
  useDialog,
} from "naive-ui"
import { useI18n } from "vue-i18n"
import { ApiError } from "@/api/client"
import { useHostStore } from "@/stores/hosts"
import { getOpPasswordStatus } from "@/api/security"
import { isWeb, openExternal } from "@/utils/platform"
import { pickTransferDir, saveTextFile } from "@/utils/fileInterop"
import {
  listAgentTokens,
  listAgentAudit,
  clearAgentAudit,
  revealGlobalToken,
  checkCliInstalled,
  installCli,
  addCliToPath,
  checkSkillInstalled,
  installSkillGlobal,
  installSkillTo,
  revokeAgentToken,
  deleteAgentToken,
  type AgentAuditLog,
  type AgentToken,
} from "@/api/agentTokens"
import { copyText } from "@/utils/clipboard"
import AgentTokenForm from "./AgentTokenForm.vue"
import OpPasswordModal from "@/components/OpPasswordModal.vue"

const { t } = useI18n()
const message = useMessage()
const dialog = useDialog()
const hostStore = useHostStore()

const tokens = ref<AgentToken[]>([])
const loading = ref(false)

// 令牌表单改为内联面板：true 时隐藏整个分区内容，提交 / 返回后切回列表
const showForm = ref(false)
const formMode = ref<"create" | "edit">("create")
const editing = ref<AgentToken | null>(null)

// 创建成功后的一次性明文
const secretShow = ref(false)
const secret = ref("")

// 撤销：二次确认 → 操作密码校验
const pendingRevoke = ref<AgentToken | null>(null)
/** 清空审计：同样走「确认 → 操作密码」两道门 */
const pendingClear = ref(false)
/** 全局令牌查看：操作密码门禁 → 一次性展示弹窗（令牌 + 服务地址） */
const pendingReveal = ref(false)
const opSet = ref(false)
const revealShow = ref(false)
const revealToken = ref("")
const revealServer = ref("")
const revealLoading = ref(false)
const verifyShow = ref(false)

const audit = ref<AgentAuditLog[]>([])
const auditLoading = ref(false)
const auditTokenId = ref<number | null>(null)
const auditHostId = ref<number | null>(null)
/** 导出中（拉全量 + 写文件） */
const auditExporting = ref(false)
/** 审计每页条数；返回不足一页 = 已到最早记录，隐藏「加载更多」 */
const AUDIT_PAGE_SIZE = 50
/** 导出时单页拉取条数（后端上限 1000），全量 1 万条 ≤10 页 */
const AUDIT_EXPORT_PAGE_SIZE = 1000
const auditExhausted = ref(false)

const verifyDesc = computed(() =>
  pendingReveal.value
    ? t("settings.agentTokens.revealVerifyDesc")
    : pendingClear.value
      ? t("settings.agentTokens.clearVerifyDesc")
      : undefined,
)

// CLI 一键安装：仅桌面形态显示（Web / server 形态没有本地文件系统）
const isDesktop = !isWeb
const isWin = navigator.userAgent.includes("Windows")
const cliPath = ref<string | null>(null)
const cliInstalling = ref(false)
/** 已加入 PATH（仅前端记忆；后端幂等，重复点击也不会重复添加） */
const cliPathAdded = ref(false)
/** 下载进度百分比（Content-Length 缺失时为 null，进度条只转圈） */
const cliProgress = ref<number | null>(null)
let cliUnlisten: (() => void) | null = null
/** 与本应用同版本的 Release 页：GitHub 直连失败时从这里手动下载 */
const cliReleaseUrl = ref("https://github.com/vcqr/ashell/releases")
/** 技能文档落盘路径（null = 未安装） */
const skillGlobal = ref<string | null>(null)
const skillInstalling = ref<"global" | "pick" | null>(null)

async function refreshCli() {
  if (!isDesktop) return
  try {
    cliPath.value = await checkCliInstalled()
  } catch {
    cliPath.value = null
  }
  try {
    skillGlobal.value = await checkSkillInstalled()
  } catch {
    /* 检测失败按未安装处理 */
  }
  try {
    const { getVersion } = await import("@tauri-apps/api/app")
    cliReleaseUrl.value = `https://github.com/vcqr/ashell/releases/tag/v${await getVersion()}`
  } catch {
    cliReleaseUrl.value = "https://github.com/vcqr/ashell/releases"
  }
}

function onManualDownload() {
  openExternal(cliReleaseUrl.value)
}

async function onInstallSkillGlobal() {
  skillInstalling.value = "global"
  try {
    skillGlobal.value = await installSkillGlobal()
    message.success(t("settings.agentTokens.skillInstalled", { path: skillGlobal.value }))
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    skillInstalling.value = null
  }
}

async function onInstallSkillPick() {
  const dir = await pickTransferDir()
  if (!dir) return
  skillInstalling.value = "pick"
  try {
    const path = await installSkillTo(dir)
    message.success(t("settings.agentTokens.skillInstalled", { path }))
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    skillInstalling.value = null
  }
}

async function onAddToPath() {
  try {
    message.success(await addCliToPath())
    cliPathAdded.value = true
  } catch (e) {
    message.error(errMsg(e))
  }
}

async function onInstallCli() {
  cliInstalling.value = true
  cliProgress.value = 0
  try {
    const { listen } = await import("@tauri-apps/api/event")
    cliUnlisten = await listen<{ received: number; total: number | null }>(
      "cli-install-progress",
      (ev) => {
        const { received, total } = ev.payload
        cliProgress.value = total
          ? Math.min(100, Math.round((received / total) * 100))
          : null
      },
    )
    cliPath.value = await installCli()
    message.success(t("settings.agentTokens.cliInstalled"))
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    cliUnlisten?.()
    cliUnlisten = null
    cliInstalling.value = false
    cliProgress.value = null
  }
}

const tokenOptions = computed(() => [
  { label: t("settings.agentTokens.auditAllTokens"), value: 0 },
  ...tokens.value.map((tk) => ({ label: tk.name, value: tk.id })),
])

// 与 AgentTokenForm 的范围选择器一致：label 带地址，按名称或 IP 都能搜到
const hostOptions = computed(() => [
  { label: t("settings.agentTokens.auditAllHosts"), value: 0 },
  ...hostStore.hosts.map((h) => ({
    label: `${h.name} (${h.addr}${h.port && h.port !== "22" ? `:${h.port}` : ""})`,
    value: h.id,
  })),
])

function errMsg(e: unknown): string {
  if (e instanceof ApiError) return e.message
  return String(e)
}

async function refresh() {
  loading.value = true
  try {
    tokens.value = await listAgentTokens()
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    loading.value = false
  }
}

async function refreshAudit() {
  auditLoading.value = true
  try {
    const rows = await listAgentAudit({
      token_id: auditTokenId.value || undefined,
      host_id: auditHostId.value || undefined,
      limit: AUDIT_PAGE_SIZE,
    })
    audit.value = rows
    auditExhausted.value = rows.length < AUDIT_PAGE_SIZE
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    auditLoading.value = false
  }
}

/** keyset 加载更早一页：before_id 取当前列表最小 id，追加到尾部 */
async function loadMoreAudit() {
  const last = audit.value[audit.value.length - 1]
  if (auditExhausted.value || !last) return
  auditLoading.value = true
  try {
    const rows = await listAgentAudit({
      token_id: auditTokenId.value || undefined,
      host_id: auditHostId.value || undefined,
      before_id: last.id,
      limit: AUDIT_PAGE_SIZE,
    })
    audit.value = [...audit.value, ...rows]
    auditExhausted.value = rows.length < AUDIT_PAGE_SIZE
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    auditLoading.value = false
  }
}

// ── 审计导出：按当前令牌/主机筛选拉全量 → CSV → saveTextFile（桌面存盘 / Web 下载） ──

/** CSV 列头（kind: exec = 远程执行，session = 本地会话事件） */
const AUDIT_CSV_HEADERS = [
  "created_at",
  "kind",
  "outcome",
  "token",
  "host",
  "host_addr",
  "command",
  "detail",
  "exit_status",
  "sid",
]

/** CSV 标准转义：全字段引号包裹、内部引号翻倍，命令里的换行/逗号/引号都安全 */
function csvField(v: string): string {
  return `"${v.replace(/"/g, '""')}"`
}

function buildAuditCsv(rows: AgentAuditLog[]): string {
  const lines = [AUDIT_CSV_HEADERS.join(",")]
  for (const r of rows) {
    lines.push(
      [
        r.created_at ?? "",
        r.command ? "exec" : "session",
        r.outcome,
        r.token_name ?? "",
        r.host_name ?? "",
        r.host_addr ?? "",
        r.command,
        r.detail ?? "",
        r.exit_status === null ? "" : String(r.exit_status),
        r.sid ?? "",
      ]
        .map(csvField)
        .join(","),
    )
  }
  // BOM：Excel 打开 UTF-8 中文不乱码
  return `\uFEFF${lines.join("\n")}\n`
}

/** 导出符合当前筛选的全部记录（不限于已加载的页） */
async function exportAudit() {
  auditExporting.value = true
  try {
    const all: AgentAuditLog[] = []
    let beforeId: number | undefined
    // 1 万条上限下 ≤10 页；20 轮保险丝防异常死循环
    for (let i = 0; i < 20; i++) {
      const rows = await listAgentAudit({
        token_id: auditTokenId.value || undefined,
        host_id: auditHostId.value || undefined,
        before_id: beforeId,
        limit: AUDIT_EXPORT_PAGE_SIZE,
      })
      all.push(...rows)
      if (rows.length < AUDIT_EXPORT_PAGE_SIZE) break
      beforeId = all[all.length - 1]?.id
    }
    if (all.length === 0) {
      message.warning(t("settings.agentTokens.auditEmpty"))
      return
    }
    const ts = new Date().toISOString().replace(/[:.]/g, "").slice(0, -1)
    const saved = await saveTextFile(`ashell-audit-${ts}.csv`, buildAuditCsv(all), ["csv"])
    if (saved) {
      message.success(
        t("settings.agentTokens.auditExported", { count: all.length, path: saved }),
      )
    }
  } catch (e) {
    message.error(errMsg(e))
  } finally {
    auditExporting.value = false
  }
}

onMounted(() => {
  void refresh()
  void refreshAudit()
  void refreshCli()
  // 全局令牌「查看」的前置检查用：未设置操作密码时直接提示，不弹验证框
  void getOpPasswordStatus()
    .then((r) => (opSet.value = r.set))
    .catch(() => {})
  // 覆盖主机数按当前分组/主机树计算，确保树已加载
  void hostStore.refresh().catch(() => {
    // 加载失败不影响列表展示，仅覆盖数按 0 处理
  })
})

function onCreate() {
  formMode.value = "create"
  editing.value = null
  showForm.value = true
}

function onEdit(tok: AgentToken) {
  formMode.value = "edit"
  editing.value = tok
  showForm.value = true
}

function onFormCreated(plain: string) {
  showForm.value = false
  onCreated(plain)
}

function onFormDone() {
  showForm.value = false
  void refresh()
}

function onFormCancel() {
  showForm.value = false
}

function onCreated(plain: string) {
  secret.value = plain
  secretShow.value = true
}

async function copySecret() {
  try {
    await copyText(secret.value)
    message.success(t("common.copySuccess"))
  } catch {
    message.error(t("common.copyFailed"))
  }
}

function onRevoke(tok: AgentToken) {
  dialog.warning({
    title: t("settings.agentTokens.revokeTitle"),
    content: t("settings.agentTokens.revokeConfirm", { name: tok.name }),
    positiveText: t("settings.agentTokens.revokeBtn"),
    negativeText: t("common.cancel"),
    onPositiveClick: () => {
      pendingRevoke.value = tok
      verifyShow.value = true
    },
  })
}

/** 永久删除已撤销的令牌：清理操作，不需要操作密码（审计快照仍在） */
function onDelete(tok: AgentToken) {
  dialog.warning({
    title: t("settings.agentTokens.deleteTitle"),
    content: t("settings.agentTokens.deleteConfirm", { name: tok.name }),
    positiveText: t("common.delete"),
    negativeText: t("common.cancel"),
    onPositiveClick: async () => {
      try {
        await deleteAgentToken(tok.id)
        message.success(t("settings.agentTokens.deleted"))
        await refresh()
      } catch (e) {
        message.error(errMsg(e))
      }
    },
  })
}

function onClearAudit() {
  if (audit.value.length === 0) return
  dialog.warning({
    title: t("settings.agentTokens.auditClearTitle"),
    content: t("settings.agentTokens.auditClearConfirm"),
    positiveText: t("settings.agentTokens.auditClearBtn"),
    negativeText: t("common.cancel"),
    onPositiveClick: () => {
      pendingClear.value = true
      verifyShow.value = true
    },
  })
}

function onReveal() {
  if (!opSet.value) {
    message.warning(t("settings.agentTokens.revealNeedOpPassword"))
    return
  }
  pendingReveal.value = true
  verifyShow.value = true
}

async function copyReveal(text = revealToken.value) {
  try {
    await copyText(text)
    message.success(t("common.copySuccess"))
  } catch {
    message.error(t("common.copyFailed"))
  }
}

async function onVerified(password: string) {
  if (pendingReveal.value) {
    pendingReveal.value = false
    revealLoading.value = true
    try {
      const r = await revealGlobalToken(password)
      revealToken.value = r.token
      revealServer.value = r.server
      revealShow.value = true
    } catch (e) {
      message.error(errMsg(e))
    } finally {
      revealLoading.value = false
    }
    return
  }
  if (pendingClear.value) {
    pendingClear.value = false
    try {
      const r = await clearAgentAudit(password)
      message.success(t("settings.agentTokens.auditCleared", { count: r.cleared }))
      await refreshAudit()
    } catch (e) {
      message.error(errMsg(e))
    }
    return
  }
  const tok = pendingRevoke.value
  pendingRevoke.value = null
  if (!tok) return
  try {
    await revokeAgentToken(tok.id, password)
    message.success(t("settings.agentTokens.revoked"))
    await refresh()
    await refreshAudit()
  } catch (e) {
    message.error(errMsg(e))
  }
}

/**
 * 计算令牌范围内实际可访问的主机数（授权目录含整棵子树 + 单台白名单）。
 *
 * 与后端 `service::agent_token::host_in_scope` 同一套语义：目录 g 覆盖自身
 * 与全部后代——主机所在目录的 path 以 "{g.path}{g.id}/" 开头即被覆盖；
 * `gid = 0`（根目录）的主机只能走单台白名单。
 */
function coveredHostCount(groups: number[], hosts: number[]): number {
  const groupById = new Map(hostStore.groups.map((g) => [g.id, g]))
  const authorized = new Set(groups)
  return hostStore.hosts.filter((h) => {
    if (hosts.includes(h.id)) return true
    const g = groupById.get(h.gid)
    if (!g) return false
    if (authorized.has(g.id)) return true
    for (const gid of authorized) {
      const a = groupById.get(gid)
      if (a && g.path.startsWith(`${a.path}${a.id}/`)) return true
    }
    return false
  }).length
}

/** 范围摘要：目录数（含子树）+ 覆盖主机数 + 是否放行危险命令 */
function scopeText(tok: AgentToken): string {
  try {
    const s = JSON.parse(tok.scopes) as {
      groups?: number[]
      hosts?: number[]
      caps?: string[]
      allow_dangerous?: boolean
      allow_terminal?: boolean
    }
    const parts = [
      t("settings.agentTokens.scopeGroupsCount", { count: s.groups?.length ?? 0 }),
      t("settings.agentTokens.scopeCoveredHosts", {
        count: coveredHostCount(s.groups ?? [], s.hosts ?? []),
      }),
    ]
    if (s.allow_dangerous) parts.push(t("settings.agentTokens.allowDangerousTag"))
    if (s.allow_terminal) parts.push(t("settings.agentTokens.allowTerminalTag"))
    // 写主机库的两个能力位默认不给，列出来才能一眼看出令牌能不能改主机
    const caps = s.caps ?? []
    if (caps.includes("host_write")) parts.push(t("settings.agentTokens.allowHostWriteTag"))
    if (caps.includes("host_delete")) parts.push(t("settings.agentTokens.allowHostDeleteTag"))
    if (caps.includes("sftp")) parts.push(t("settings.agentTokens.allowSftpTag"))
    return parts.join(" · ")
  } catch {
    return t("common.unknown")
  }
}

function statusOf(tok: AgentToken): "revoked" | "expired" | "active" {
  if (tok.revoked_at) return "revoked"
  if (tok.expires_at) {
    // 后端存 UTC `YYYY-MM-DD HH:MM:SS`，补成 ISO 再比较
    const ts = Date.parse(tok.expires_at.replace(" ", "T") + "Z")
    if (Number.isFinite(ts) && ts <= Date.now()) return "expired"
  }
  return "active"
}

function outcomeType(outcome: string): "success" | "error" | "warning" | "default" {
  if (outcome === "ok") return "success"
  if (outcome === "denied") return "error"
  if (outcome === "timeout") return "warning"
  return "default"
}

/** command 为空即非执行类事件（建连/断开/回收/丢弃）：发生在本地会话层，没有远程命令 */
function kindLabel(row: AgentAuditLog): string {
  return row.command
    ? t("settings.agentTokens.auditExec")
    : t("settings.agentTokens.auditSession")
}
</script>

<template>
  <!-- 字段太多，弹窗里滚动拥挤：令牌表单改为「列表 ↔ 表单」的内联面板切换 -->
  <AgentTokenForm
    v-if="showForm"
    :mode="formMode"
    :token="editing"
    @created="onFormCreated"
    @done="onFormDone"
    @cancel="onFormCancel"
  />

  <section v-else class="settings-section">
    <div class="settings-section-title">{{ t("settings.agentTokens.title") }}</div>

    <div v-if="isDesktop" class="settings-subgroup">{{ t("settings.agentTokens.cli") }}</div>
    <div v-if="isDesktop" class="settings-block">
      <div class="setting-row">
        <div class="setting-row-main">
          <div class="setting-row-label">ashell-cli</div>
          <div class="cli-status">{{ cliPath ?? t("settings.agentTokens.cliNotInstalled") }}</div>
        </div>
        <div class="setting-row-control">
          <NSpace size="small">
            <NButton
              size="small"
              secondary
              :title="cliReleaseUrl"
              @click="onManualDownload"
            >
              {{ t("settings.agentTokens.cliManualDownload") }}
            </NButton>
            <NButton
              size="small"
              type="primary"
              :loading="cliInstalling"
              @click="onInstallCli"
            >
              {{
                cliPath
                  ? t("settings.agentTokens.cliReinstall")
                  : t("settings.agentTokens.cliInstall")
              }}
            </NButton>
          </NSpace>
        </div>
      </div>
      <!-- 下载进度：后端按流式读取广播 cli-install-progress 事件 -->
      <NProgress
        v-if="cliInstalling"
        type="line"
        :percentage="cliProgress ?? 0"
        :height="8"
        :border-radius="4"
        style="max-width: 480px"
      />
      <p v-if="cliPath && !cliPathAdded" class="settings-hint">
        {{ isWin ? t("settings.agentTokens.cliPathHintWin") : t("settings.agentTokens.cliPathHintUnix") }}
        <NButton size="tiny" quaternary type="primary" @click="onAddToPath">
          {{ t("settings.agentTokens.addToPath") }}
        </NButton>
      </p>
      <p v-if="cliPath && cliPathAdded" class="settings-hint">
        {{ t("settings.agentTokens.cliPathAdded") }}
      </p>

      <div class="setting-row">
        <div class="setting-row-main">
          <div class="setting-row-label">SKILL.md</div>
          <div class="cli-status">{{ skillGlobal ?? t("settings.agentTokens.cliNotInstalled") }}</div>
        </div>
        <div class="setting-row-control">
          <NSpace size="small">
            <NButton
              size="small"
              quaternary
              :loading="skillInstalling === 'global'"
              :disabled="cliPath === null"
              @click="onInstallSkillGlobal"
            >
              {{ t("settings.agentTokens.skillInstallGlobal") }}
            </NButton>
            <NButton
              size="small"
              quaternary
              :loading="skillInstalling === 'pick'"
              :disabled="cliPath === null"
              @click="onInstallSkillPick"
            >
              {{ t("settings.agentTokens.skillInstallPick") }}
            </NButton>
          </NSpace>
        </div>
      </div>
      <p class="settings-hint">{{ t("settings.agentTokens.skillHint") }}</p>
    </div>

        <div class="settings-subgroup">{{ t("settings.agentTokens.global") }}</div>
    <div class="settings-block">
      <div class="setting-row">
        <div class="setting-row-main">
          <div class="setting-row-label">{{ t("settings.agentTokens.global") }}</div>
        </div>
        <div class="setting-row-control">
          <NButton size="small" :loading="revealLoading" @click="onReveal">
            {{ t("settings.agentTokens.revealBtn") }}
          </NButton>
        </div>
      </div>
    </div>
    <p class="settings-hint">{{ t("settings.agentTokens.globalHint") }}</p>

<div class="settings-subgroup">{{ t("settings.agentTokens.tokens") }}</div>
    <div class="settings-block">
      <div class="agent-tokens-body">
        <div class="agent-tokens-toolbar">
          <NButton size="small" type="primary" @click="onCreate">
            {{ t("settings.agentTokens.createBtn") }}
          </NButton>
          <NButton size="small" quaternary :loading="loading" @click="refresh">
            {{ t("common.refresh") }}
          </NButton>
        </div>

        <div v-if="tokens.length === 0" class="agent-tokens-empty">
          {{ t("settings.agentTokens.empty") }}
        </div>
        <div v-else class="agent-tokens-list">
          <div v-for="tok in tokens" :key="tok.id" class="agent-token-row">
            <div class="agent-token-main">
              <div class="agent-token-head">
                <span class="agent-token-name">{{ tok.name }}</span>
                <NTag size="tiny" :bordered="true">{{ tok.prefix }}…</NTag>
                <NTag
                  size="tiny"
                  round
                  :type="
                    statusOf(tok) === 'active'
                      ? 'success'
                      : statusOf(tok) === 'expired'
                        ? 'warning'
                        : 'default'
                  "
                >
                  {{
                    statusOf(tok) === "active"
                      ? t("settings.agentTokens.statusActive")
                      : statusOf(tok) === "expired"
                        ? t("settings.agentTokens.statusExpired")
                        : t("settings.agentTokens.statusRevoked")
                  }}
                </NTag>
              </div>
              <div class="agent-token-meta">
                <span>{{ scopeText(tok) }}</span>
                <span>{{
                  t("settings.agentTokens.lastUsed", {
                    at: tok.last_used_at ?? t("settings.agentTokens.neverUsed"),
                  })
                }}</span>
                <span v-if="tok.expires_at">{{
                  t("settings.agentTokens.expiresAt", { at: tok.expires_at })
                }}</span>
              </div>
            </div>
            <NSpace :size="4">
              <template v-if="!tok.revoked_at">
                <NButton size="tiny" quaternary @click="onEdit(tok)">
                  {{ t("common.edit") }}
                </NButton>
                <NButton size="tiny" quaternary type="error" @click="onRevoke(tok)">
                  {{ t("settings.agentTokens.revokeBtn") }}
                </NButton>
              </template>
              <!-- 已撤销：仅剩清理入口 -->
              <NButton v-else size="tiny" quaternary type="error" @click="onDelete(tok)">
                {{ t("common.delete") }}
              </NButton>
            </NSpace>
          </div>
        </div>
      </div>
    </div>
    <p class="settings-hint">{{ t("settings.agentTokens.hint") }}</p>

    <div class="settings-subgroup">{{ t("settings.agentTokens.audit") }}</div>
    <div class="settings-block">
      <div class="agent-tokens-body">
        <div class="agent-tokens-toolbar">
          <NSelect
            v-model:value="auditTokenId"
            :options="tokenOptions"
            filterable
            style="width: 200px"
            @update:value="refreshAudit"
          />
          <NSelect
            v-model:value="auditHostId"
            :options="hostOptions"
            filterable
            style="width: 240px"
            @update:value="refreshAudit"
          />
          <NButton size="small" :loading="auditExporting" @click="exportAudit">
            {{ t("settings.agentTokens.auditExport") }}
          </NButton>
          <NButton size="small" quaternary :loading="auditLoading" @click="refreshAudit">
            {{ t("common.refresh") }}
          </NButton>
          <NButton
            size="small"
            quaternary
            type="error"
            :disabled="audit.length === 0"
            @click="onClearAudit"
          >
            {{ t("settings.agentTokens.auditClear") }}
          </NButton>
        </div>

        <div v-if="audit.length === 0" class="agent-tokens-empty">
          {{ t("settings.agentTokens.auditEmpty") }}
        </div>
        <div v-else class="agent-audit-list">
          <div v-for="row in audit" :key="row.id" class="agent-audit-row">
            <span class="agent-audit-time">{{ row.created_at }}</span>
            <NTag size="tiny" :bordered="false">{{ kindLabel(row) }}</NTag>
            <NTag size="tiny" :type="outcomeType(row.outcome)">{{ row.outcome }}</NTag>
            <span class="agent-audit-token">{{ row.token_name ?? "-" }}</span>
            <span class="agent-audit-host">{{ row.host_name ?? "-" }}</span>
            <span
              v-if="row.host_addr"
              class="agent-audit-addr"
              :title="row.host_addr"
            >{{ row.host_addr }}</span>
            <code
              class="agent-audit-cmd"
              :class="{ 'agent-audit-event': !row.command }"
              :title="row.command || row.detail || ''"
            >{{ row.command || row.detail || "" }}</code>
            <span class="agent-audit-exit">
              {{ row.exit_status === null ? "" : `exit ${row.exit_status}` }}
            </span>
          </div>
        </div>
        <!-- 返回不足一页即已翻到最早记录，隐藏入口 -->
        <div v-if="audit.length > 0 && !auditExhausted" class="agent-audit-more">
          <NButton size="small" quaternary :loading="auditLoading" @click="loadMoreAudit">
            {{ t("settings.agentTokens.auditLoadMore") }}
          </NButton>
        </div>
      </div>
    </div>
    <p class="settings-hint">{{ t("settings.agentTokens.auditHint") }}</p>

    <OpPasswordModal
      v-model:show="verifyShow"
      mode="verify"
      :verify-description="verifyDesc"
      @verified="onVerified"
    />

    <!-- 全局令牌：操作密码验证通过后一次性展示（令牌 + 服务地址） -->
    <NModal
      :show="revealShow"
      :mask-closable="false"
      @update:show="(v: boolean) => (revealShow = v)"
    >
      <NCard
        style="width: 520px; max-width: 92vw"
        :title="t('settings.agentTokens.revealTitle')"
        size="small"
        :bordered="false"
        role="dialog"
        aria-modal="true"
      >
        <NText
          depth="3"
          style="display: block; margin-bottom: 12px; font-size: calc(13px * var(--ashell-ui-font-scale, 1))"
        >
          {{ t("settings.agentTokens.revealHint") }}
        </NText>
        <div v-if="revealServer" class="reveal-field">
          <span class="reveal-field-label">{{ t("settings.agentTokens.revealServer") }}</span>
          <NInput :value="revealServer" readonly size="small" />
          <NButton size="small" quaternary @click="copyReveal(revealServer)">
            {{ t("common.copy") }}
          </NButton>
        </div>
        <div class="reveal-field reveal-field-lines">
          <span class="reveal-field-label">{{ t("settings.agentTokens.tokens") }}</span>
          <NInput
            :value="revealToken"
            type="textarea"
            readonly
            :autosize="{ minRows: 2, maxRows: 4 }"
          />
          <NButton size="small" quaternary @click="copyReveal()">
            {{ t("common.copy") }}
          </NButton>
        </div>
        <NSpace justify="end" style="margin-top: 14px">
          <NButton type="primary" @click="revealShow = false">{{ t("common.close") }}</NButton>
        </NSpace>
      </NCard>
    </NModal>

    <!-- 一次性明文：关闭后无法再次查看 -->
    <NModal :show="secretShow" :mask-closable="false" @update:show="(v: boolean) => (secretShow = v)">
      <NCard
        style="width: 520px; max-width: 92vw"
        :title="t('settings.agentTokens.secretTitle')"
        size="small"
        :bordered="false"
        role="dialog"
        aria-modal="true"
      >
        <NText
          depth="3"
          style="display: block; margin-bottom: 12px; font-size: calc(13px * var(--ashell-ui-font-scale, 1))"
        >
          {{ t("settings.agentTokens.secretHint") }}
        </NText>
        <NInput :value="secret" type="textarea" readonly :autosize="{ minRows: 2, maxRows: 4 }" />
        <NSpace justify="end" style="margin-top: 14px">
          <NButton @click="copySecret">{{ t("common.copy") }}</NButton>
          <NButton type="primary" @click="secretShow = false">{{ t("common.close") }}</NButton>
        </NSpace>
      </NCard>
    </NModal>
  </section>
</template>

<style scoped>
/* 分组标题、页面骨架样式已抽到 src/assets/main.css 统一维护 */

.agent-tokens-body {
  padding: 12px 0;
}

.agent-tokens-toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 8px;
}

.agent-tokens-empty {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
  padding: 4px 0;
}

.agent-tokens-list,
.agent-audit-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  max-height: 280px;
  overflow-y: auto;
}

.agent-audit-more {
  display: flex;
  justify-content: center;
  padding-top: 4px;
}

.agent-token-row {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 8px;
  border-radius: 6px;
}

.agent-token-row:hover,
.agent-audit-row:hover {
  background: var(--ashell-hover);
}

.agent-token-main {
  flex: 1;
  min-width: 0;
}

.agent-token-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.agent-token-name {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.agent-token-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  margin-top: 2px;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
}

.agent-audit-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 8px;
  border-radius: 6px;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
}

.agent-audit-time {
  flex: 0 0 auto;
  font-family: var(--ashell-mono, monospace);
}

.agent-audit-token,
.agent-audit-host {
  flex: 0 0 auto;
  max-width: 120px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.agent-audit-addr {
  flex: 0 0 auto;
  max-width: 110px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--ashell-mono, monospace);
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
}

.cli-status {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
  font-family: var(--ashell-mono, monospace);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.reveal-field {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 12px;
}

/* 多行控件（令牌 textarea）与标签、复制按钮顶部对齐 */
.reveal-field-lines {
  align-items: flex-start;
}

.reveal-field-label {
  /* 固定标签列宽：两行（服务地址 / 令牌）的输入框与复制按钮纵向对齐 */
  flex: 0 0 72px;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
}

.agent-audit-cmd {
  flex: 1;
  min-width: 0;
  font-family: var(--ashell-mono, monospace);
  color: var(--ashell-text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 本地会话事件行：命令位显示 detail 说明文字，弱化为普通文本 */
.agent-audit-event {
  font-family: inherit;
  font-style: italic;
  color: var(--ashell-text-muted, #98a2b3);
}

.agent-audit-exit {
  flex: 0 0 auto;
  font-family: var(--ashell-mono, monospace);
}
</style>
