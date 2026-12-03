<script setup lang="ts">
import {
  RiCloudLine,
  RiDeleteBinLine,
  RiDownloadLine,
  RiFolderOpenLine,
  RiRefreshLine,
  RiSaveLine,
  RiUploadCloudLine,
} from "@remixicon/vue";
import { ref, reactive, onMounted, watch, computed } from "vue";
import {
  NForm,
  NInput,
  NButton,
  NIcon,
  NSpin,
  NEmpty,
  NPopconfirm,
  NTabs,
  NTabPane,
  NSelect,
  NModal,
  NCard,
  useMessage,
} from "naive-ui";

import { useI18n } from "vue-i18n";
import { openTextFile, saveTextFile } from "@/utils/fileInterop";
import { listHosts } from "@/api/hosts";
import type { Host } from "@/types";
import {
  collectFrontendPrefs,
  applyFrontendPrefs,
} from "@/utils/backupPrefs";
import {
  getBackupConfig,
  saveBackupConfig,
  testBackupConnection,
  createBackup,
  exportBackup,
  importBackup,
  deleteBackup,
  listBackups,
  restoreBackup,
  type BackupConfig,
  type BackupItem,
  type BackupBackend,
  type RestoredBackup,
  type SaveConfigInput,
  type WebDavConfig,
  type SftpConfig,
} from "@/api/backup";

const { t } = useI18n();
const message = useMessage();

const config = ref<BackupConfig>({
  endpoint: "",
  bucket: "",
  region: "",
  access_key: "",
  secret_key: "",
  path_prefix: "ashell/",
});

const webdavConfig = ref<WebDavConfig>({
  url: "",
  username: "",
  password: "",
  path_prefix: "ashell/",
});

const sftpConfig = ref<SftpConfig>({
  host_id: null,
  path_prefix: "ashell/",
});

// ── SFTP target hosts ──

const sftpHosts = ref<Host[]>([]);

const sftpHostOptions = computed(() =>
  sftpHosts.value.map((h) => ({
    label: `${h.name} (${h.username}@${h.addr})`,
    value: h.id,
  })),
);

// ── Backend tabs ──

const BACKEND_STORAGE_KEY = "ashell:backup-backend";

function loadSavedBackend(): BackupBackend {
  try {
    const v = localStorage.getItem(BACKEND_STORAGE_KEY);
    if (v === "s3" || v === "webdav") return v;
  } catch {
    // ignore
  }
  return "s3";
}

/** 当前选中的远端存储：S3 / WebDAV，同时决定备份操作与历史列表的目标 */
const activeBackend = ref<BackupBackend>(loadSavedBackend());

watch(activeBackend, (backend) => {
  try {
    localStorage.setItem(BACKEND_STORAGE_KEY, backend);
  } catch {
    // ignore
  }
  loadBackups();
});

const loading = ref(false);
const saving = ref(false);
const testing = ref(false);
const backing = ref(false);
const exporting = ref(false);
const importing = ref(false);
const restoring = ref(false);
const deleting = ref(false);
const backups = ref<BackupItem[]>([]);

// ── Password dialog ──

const pwdDialog = reactive({
  show: false,
  title: "",
  hint: "",
  input: "",
  resolve: null as ((pwd: string) => void) | null,
  reject: null as (() => void) | null,
});

function requestPassword(title: string, hint?: string): Promise<string> {
  return new Promise((resolve, reject) => {
    pwdDialog.title = title;
    pwdDialog.hint = hint ?? "";
    pwdDialog.input = "";
    pwdDialog.show = true;
    pwdDialog.resolve = resolve;
    pwdDialog.reject = reject;
  });
}

function confirmPassword() {
  if (!pwdDialog.input.trim()) return;
  pwdDialog.show = false;
  pwdDialog.resolve?.(pwdDialog.input);
  pwdDialog.resolve = null;
  pwdDialog.reject = null;
}

function cancelPassword() {
  pwdDialog.show = false;
  pwdDialog.reject?.();
  pwdDialog.resolve = null;
  pwdDialog.reject = null;
}

// ── Lifecycle ──

onMounted(async () => {
  await loadConfig();
  loadBackups();
  listHosts()
    .then((hosts) => {
      sftpHosts.value = hosts.filter((h) => h.protocol === "ssh");
    })
    .catch(() => {
      // 主机列表加载失败不阻塞备份页，选择时下拉为空
    });
});

// ── Config ──

async function loadConfig() {
  loading.value = true;
  try {
    config.value = await getBackupConfig();
    if (config.value.webdav) {
      webdavConfig.value = { ...webdavConfig.value, ...config.value.webdav };
    }
    if (config.value.sftp) {
      sftpConfig.value = { ...sftpConfig.value, ...config.value.sftp };
      // 后端以 0 表示未选择，归一为 null 才能显示占位提示
      if (!sftpConfig.value.host_id) sftpConfig.value.host_id = null;
    }
  } catch {
    // use defaults
  } finally {
    loading.value = false;
  }
}

/** 保存载荷：三套配置一起提交（表单各持有自己的状态） */
function buildPayload(): SaveConfigInput {
  return {
    endpoint: config.value.endpoint.trim(),
    bucket: config.value.bucket.trim(),
    region: config.value.region.trim(),
    access_key: config.value.access_key.trim(),
    secret_key: config.value.secret_key.trim(),
    path_prefix: config.value.path_prefix.trim(),
    webdav: {
      url: webdavConfig.value.url.trim(),
      username: webdavConfig.value.username.trim(),
      password: webdavConfig.value.password,
      path_prefix: webdavConfig.value.path_prefix.trim() || "ashell/",
    },
    sftp: {
      host_id: sftpConfig.value.host_id ?? 0,
      path_prefix: sftpConfig.value.path_prefix.trim() || "ashell/",
    },
  };
}

async function handleSave() {
  if (activeBackend.value === "webdav" && !webdavConfig.value.url.trim()) {
    message.warning(t("settings.backup.webdavUrlRequired"));
    return;
  }
  if (activeBackend.value === "sftp" && !sftpConfig.value.host_id) {
    message.warning(t("settings.backup.sftpHostRequired"));
    return;
  }
  saving.value = true;
  try {
    await saveBackupConfig(buildPayload());
    message.success(t("settings.backup.saveSuccess"));
  } catch (e) {
    message.error(t("settings.backup.saveFailed", { error: String(e) }));
  } finally {
    saving.value = false;
  }
}

async function handleTest() {
  testing.value = true;
  try {
    await testBackupConnection({
      ...buildPayload(),
      backend: activeBackend.value,
    });
    message.success(t("settings.backup.testSuccess"));
  } catch (e) {
    message.error(t("settings.backup.testFailed", { error: String(e) }));
  } finally {
    testing.value = false;
  }
}

/** 清空当前后端的配置并立即保存（回到未配置状态，跳过保存校验） */
async function handleClear() {
  if (activeBackend.value === "s3") {
    config.value = {
      endpoint: "",
      bucket: "",
      region: "",
      access_key: "",
      secret_key: "",
      path_prefix: "ashell/",
    };
  } else if (activeBackend.value === "webdav") {
    webdavConfig.value = {
      url: "",
      username: "",
      password: "",
      path_prefix: "ashell/",
    };
  } else {
    sftpConfig.value = { host_id: null, path_prefix: "ashell/" };
  }
  saving.value = true;
  try {
    await saveBackupConfig(buildPayload());
    message.success(t("settings.backup.clearSuccess"));
  } catch (e) {
    message.error(t("settings.backup.saveFailed", { error: String(e) }));
  } finally {
    saving.value = false;
  }
}

// ── Backup operations ──

function getCommandHistory(): string[] {
  try {
    const raw = localStorage.getItem("ashell-command-history");
    if (!raw) return [];
    const arr = JSON.parse(raw);
    if (Array.isArray(arr)) {
      return arr.filter((s): s is string => typeof s === "string");
    }
  } catch {
    // ignore
  }
  return [];
}

/** 把恢复结果写回本地：命令历史 + 前端偏好快照（刷新后由各 store 重新加载） */
function applyRestored(result: RestoredBackup) {
  try {
    localStorage.setItem(
      "ashell-command-history",
      JSON.stringify(result.command_history),
    );
  } catch {
    // ignore
  }
  applyFrontendPrefs(result.frontend_prefs);
}

async function handleBackup() {
  try {
    const password = await requestPassword(
      t("settings.backup.pwdBackupTitle"),
      t("settings.backup.pwdBackupHint"),
    );
    backing.value = true;
    const commandHistory = getCommandHistory();
    await createBackup(commandHistory, collectFrontendPrefs(), password, activeBackend.value);
    message.success(t("settings.backup.backupSuccess"));
    await loadBackups();
  } catch (e) {
    if (e !== undefined) message.error(t("settings.backup.backupFailed", { error: String(e) }));
  } finally {
    backing.value = false;
  }
}

async function loadBackups() {
  try {
    backups.value = await listBackups(activeBackend.value);
  } catch (e) {
    message.error(t("settings.backup.loadFailed", { error: String(e) }));
  }
}

async function handleExport() {
  try {
    const password = await requestPassword(
      t("settings.backup.pwdExportTitle"),
      t("settings.backup.pwdExportHint"),
    );
    exporting.value = true;
    const commandHistory = getCommandHistory();
    const result = await exportBackup(commandHistory, collectFrontendPrefs(), password);
    const now = new Date();
    const ts = now.toISOString().replace(/[:.]/g, "").slice(0, -1);
    const savedPath = await saveTextFile(`ashell-backup-${ts}.json`, result.content);
    if (savedPath) {
      message.success(t("settings.backup.exportSuccess"));
    }
  } catch (e) {
    if (e !== undefined) message.error(t("settings.backup.exportFailed", { error: String(e) }));
  } finally {
    exporting.value = false;
  }
}

async function handleImport() {
  try {
    const content = await openTextFile();
    if (!content) return;
    const password = await requestPassword(
      t("settings.backup.pwdImportTitle"),
      t("settings.backup.pwdImportHint"),
    );
    importing.value = true;
    const result = await importBackup(content, password);
    applyRestored(result);
    message.success(t("settings.backup.restoreSuccess"));
    setTimeout(() => window.location.reload(), 1500);
  } catch (e) {
    if (e !== undefined) message.error(t("settings.backup.restoreFailed", { error: String(e) }));
  } finally {
    importing.value = false;
  }
}

async function handleRestore(key: string) {
  try {
    const password = await requestPassword(
      t("settings.backup.pwdRestoreTitle"),
      t("settings.backup.pwdRestoreHint"),
    );
    restoring.value = true;
    const result = await restoreBackup(key, password, activeBackend.value);
    applyRestored(result);
    message.success(t("settings.backup.restoreSuccess"));
    setTimeout(() => window.location.reload(), 1500);
  } catch (e) {
    if (e !== undefined) message.error(t("settings.backup.restoreFailed", { error: String(e) }));
  } finally {
    restoring.value = false;
  }
}

async function handleDelete(key: string) {
  deleting.value = true;
  try {
    await deleteBackup(key, activeBackend.value);
    message.success(t("settings.backup.deleteSuccess"));
    await loadBackups();
  } catch (e) {
    message.error(t("settings.backup.deleteFailed", { error: String(e) }));
  } finally {
    deleting.value = false;
  }
}

// ── Utils ──

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatTime(timestamp: string): string {
  const date = new Date(timestamp.replace(/(\d{4})-(\d{2})-(\d{2})T(\d{2})(\d{2})(\d{2})Z/, "$1-$2-$3T$4:$5:$6Z"))
  if (isNaN(date.getTime())) return timestamp
  return date.toLocaleString()
}
</script>

<template>
  <section class="settings-section">
    <div class="settings-section-title">{{ t("settings.backup.title") }}</div>

    <NSpin :show="loading" size="small">
      <NTabs v-model:value="activeBackend" type="line" size="small">
        <NTabPane name="s3" :tab="t('settings.backup.providerS3')">
          <NForm size="small" :show-feedback="false">
            <div class="settings-block">
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.endpoint") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput v-model:value="config.endpoint" placeholder="https://s3.amazonaws.com" />
                </div>
              </div>
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.bucket") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput v-model:value="config.bucket" placeholder="my-backup-bucket" />
                </div>
              </div>
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.region") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput v-model:value="config.region" placeholder="us-east-1" />
                </div>
              </div>
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.pathPrefix") }}</div>
                  <div class="setting-row-desc">{{ t("settings.backup.pathPrefixHint") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput v-model:value="config.path_prefix" placeholder="ashell/" />
                </div>
              </div>
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.accessKey") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput v-model:value="config.access_key" placeholder="AKIAIOSFODNN7EXAMPLE" />
                </div>
              </div>
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.secretKey") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput
                    v-model:value="config.secret_key"
                    type="password"
                    show-password-on="click"
                    placeholder="••••••••••••••••"
                  />
                </div>
              </div>
            </div>
          </NForm>
          <div class="form-row" style="margin-top: 12px">
            <NButton size="small" :loading="saving" @click="handleSave">
              <template #icon><NIcon><RiSaveLine /></NIcon></template>
              {{ t("settings.backup.saveConfig") }}
            </NButton>
            <NButton size="small" :loading="testing" @click="handleTest">
              <template #icon><NIcon><RiCloudLine /></NIcon></template>
              {{ t("settings.backup.testConnection") }}
            </NButton>
            <NPopconfirm @positive-click="handleClear">
              <template #trigger>
                <NButton size="small" type="error" ghost :loading="saving">
                  <template #icon><NIcon><RiDeleteBinLine /></NIcon></template>
                  {{ t("settings.backup.clearConfig") }}
                </NButton>
              </template>
              {{ t("settings.backup.clearConfirm") }}
            </NPopconfirm>
          </div>
        </NTabPane>

        <NTabPane name="webdav" :tab="t('settings.backup.providerWebDav')">
          <NForm size="small" :show-feedback="false">
            <div class="settings-block">
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.webdavUrl") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput v-model:value="webdavConfig.url" placeholder="https://dav.jianguoyun.com/dav/" />
                </div>
              </div>
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.webdavUsername") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput v-model:value="webdavConfig.username" placeholder="user@example.com" />
                </div>
              </div>
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.webdavPassword") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput
                    v-model:value="webdavConfig.password"
                    type="password"
                    show-password-on="click"
                    placeholder="••••••••••••••••"
                  />
                </div>
              </div>
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.pathPrefix") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput v-model:value="webdavConfig.path_prefix" placeholder="ashell/" />
                </div>
              </div>
            </div>
          </NForm>
          <p class="settings-hint">{{ t("settings.backup.webdavHint") }}</p>
          <div class="form-row" style="margin-top: 12px">
            <NButton size="small" :loading="saving" @click="handleSave">
              <template #icon><NIcon><RiSaveLine /></NIcon></template>
              {{ t("settings.backup.saveConfig") }}
            </NButton>
            <NButton size="small" :loading="testing" @click="handleTest">
              <template #icon><NIcon><RiCloudLine /></NIcon></template>
              {{ t("settings.backup.testConnection") }}
            </NButton>
            <NPopconfirm @positive-click="handleClear">
              <template #trigger>
                <NButton size="small" type="error" ghost :loading="saving">
                  <template #icon><NIcon><RiDeleteBinLine /></NIcon></template>
                  {{ t("settings.backup.clearConfig") }}
                </NButton>
              </template>
              {{ t("settings.backup.clearConfirm") }}
            </NPopconfirm>
          </div>
        </NTabPane>

        <NTabPane name="sftp" :tab="t('settings.backup.providerSftp')">
          <NForm size="small" :show-feedback="false">
            <div class="settings-block">
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.sftpHost") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NSelect
                    v-model:value="sftpConfig.host_id"
                    :options="sftpHostOptions"
                    :placeholder="t('settings.backup.sftpHostPlaceholder')"
                    clearable
                  />
                </div>
              </div>
              <div class="setting-row">
                <div class="setting-row-main">
                  <div class="setting-row-label">{{ t("settings.backup.pathPrefix") }}</div>
                </div>
                <div class="setting-row-control w-field">
                  <NInput v-model:value="sftpConfig.path_prefix" placeholder="ashell/" />
                </div>
              </div>
            </div>
          </NForm>
          <p class="settings-hint">{{ t("settings.backup.sftpHint") }}</p>
          <div class="form-row" style="margin-top: 12px">
            <NButton size="small" :loading="saving" @click="handleSave">
              <template #icon><NIcon><RiSaveLine /></NIcon></template>
              {{ t("settings.backup.saveConfig") }}
            </NButton>
            <NButton size="small" :loading="testing" @click="handleTest">
              <template #icon><NIcon><RiCloudLine /></NIcon></template>
              {{ t("settings.backup.testConnection") }}
            </NButton>
            <NPopconfirm @positive-click="handleClear">
              <template #trigger>
                <NButton size="small" type="error" ghost :loading="saving">
                  <template #icon><NIcon><RiDeleteBinLine /></NIcon></template>
                  {{ t("settings.backup.clearConfig") }}
                </NButton>
              </template>
              {{ t("settings.backup.clearConfirm") }}
            </NPopconfirm>
          </div>
        </NTabPane>
      </NTabs>

      <div class="settings-subgroup" style="margin-top: 16px">{{ t("settings.backup.operationTitle") }}</div>
      <div class="settings-block">
        <div class="form-row op-actions">
          <NButton type="primary" size="small" :loading="backing" @click="handleBackup">
            <template #icon><NIcon><RiUploadCloudLine /></NIcon></template>
            {{ t("settings.backup.createBackup") }}
          </NButton>
          <NButton size="small" :loading="exporting" @click="handleExport">
            <template #icon><NIcon><RiDownloadLine /></NIcon></template>
            {{ t("settings.backup.exportLocal") }}
          </NButton>
          <NButton size="small" :loading="importing" @click="handleImport">
            <template #icon><NIcon><RiFolderOpenLine /></NIcon></template>
            {{ t("settings.backup.importLocal") }}
          </NButton>
        </div>
      </div>
      <p class="settings-hint">{{ t("settings.backup.scopeHint") }}</p>
      <p class="settings-hint">{{ t("settings.backup.credentialHint") }}</p>

      <div class="history-head">
        <div class="settings-subgroup" style="margin-top: 16px">{{ t("settings.backup.historyTitle") }}</div>
        <NButton quaternary size="tiny" :loading="loading" @click="loadBackups">
          <template #icon><NIcon><RiRefreshLine /></NIcon></template>
          {{ t("settings.backup.refresh") }}
        </NButton>
      </div>
      <NEmpty
        v-if="backups.length === 0 && !loading"
        :description="t('settings.backup.noBackups')"
        size="small"
        style="margin-top: 8px"
      />
      <div v-else class="settings-block">
        <div v-for="item in backups" :key="item.key" class="setting-row">
          <div class="setting-row-main">
            <div class="setting-row-label">{{ formatTime(item.timestamp) }}</div>
            <div class="setting-row-desc">{{ formatSize(item.size) }}</div>
          </div>
          <div class="setting-row-control">
            <NPopconfirm @positive-click="handleRestore(item.key)">
              <template #trigger>
                <NButton size="tiny" type="warning">
                  {{ t("settings.backup.restore") }}
                </NButton>
              </template>
              {{ t("settings.backup.restoreConfirm") }}
            </NPopconfirm>
            <NPopconfirm @positive-click="handleDelete(item.key)">
              <template #trigger>
                <NButton size="tiny" type="error">
                  {{ t("settings.backup.delete") }}
                </NButton>
              </template>
              {{ t("settings.backup.deleteConfirm") }}
            </NPopconfirm>
          </div>
        </div>
      </div>
    </NSpin>

    <!-- Password Dialog -->
    <NModal :show="pwdDialog.show" :mask-closable="false" @update:show="(v: boolean) => !v && cancelPassword()">
      <NCard
        :title="pwdDialog.title"
        size="small"
        style="width: 360px"
        :bordered="false"
        role="dialog"
        aria-modal="true"
      >
        <p v-if="pwdDialog.hint" class="pwd-hint">{{ pwdDialog.hint }}</p>
        <NInput
          v-model:value="pwdDialog.input"
          type="password"
          show-password-on="click"
          :placeholder="t('settings.backup.pwdPlaceholder')"
          @keydown.enter="confirmPassword"
        />
        <template #footer>
          <div class="pwd-actions">
            <NButton size="small" @click="cancelPassword">{{ t("settings.backup.pwdCancel") }}</NButton>
            <NButton size="small" type="primary" @click="confirmPassword">{{ t("settings.backup.pwdConfirm") }}</NButton>
          </div>
        </template>
      </NCard>
    </NModal>
  </section>
</template>

<style scoped>
/* 分组标题、页面骨架样式已抽到 src/assets/main.css 统一维护 */

/* 卡片内输入框 / 下拉限宽 */
.w-field {
  width: 320px;
}

.form-row {
  display: flex;
  gap: 16px;
  align-items: center;
}

/* 卡片内的按钮组：补纵向留白（全局只给 .setting-row 行加了 padding） */
.op-actions {
  padding: 10px 0;
}

/* 备份历史：分组标题与刷新按钮同行 */
.history-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.pwd-hint {
  margin: 0 0 12px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
  line-height: 1.5;
}

.pwd-actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
