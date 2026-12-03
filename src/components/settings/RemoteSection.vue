<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  NAlert,
  NButton,
  NForm,
  NFormItem,
  NInput,
  NSpin,
  NSwitch,
  NTag,
  useMessage,
} from "naive-ui";
import { useI18n } from "vue-i18n";
import QRCode from "qrcode";
import { copyText } from "@/utils/clipboard";
import {
  cancelWeixinLogin,
  getWeixinStatus,
  pollWeixinLogin,
  saveWeixinConfig,
  startWeixinLogin,
  submitWeixinVerifyCode,
  testWeixinPush,
  weixinLogout,
  type WeixinLoginView,
  type WeixinStatus,
} from "@/api/weixin";

const { t } = useI18n();
const message = useMessage();

const loading = ref(false);
const status = ref<WeixinStatus | null>(null);

// 登录流程状态
const loggingIn = ref(false);
const login = ref<WeixinLoginView | null>(null);
const qrDataUrl = ref("");
const verifyCode = ref("");
const startingLogin = ref(false);
let loginPollTimer: ReturnType<typeof setInterval> | null = null;

const testing = ref(false);
const savingNotify = ref(false);

const loggedIn = computed(() => Boolean(status.value?.logged_in));
// 登录后尚未在微信里发消息完成配对：测试按钮置灰，等配对成功自动解锁
const unpaired = computed(() => loggedIn.value && !status.value?.peers?.length);
let pairPollTimer: ReturnType<typeof setInterval> | null = null;

function formatTime(ms: number): string {
  if (!ms) return "-";
  return new Date(ms).toLocaleString();
}

async function loadStatus(silent = false) {
  if (!silent) loading.value = true;
  try {
    status.value = await getWeixinStatus();
  } catch (e) {
    if (!silent) message.error(t("settings.remote.loadFailed", { error: String(e) }));
  } finally {
    if (!silent) loading.value = false;
  }
}

// 未配对期间每 5s 静默刷新状态：用户在微信里发出首条消息后按钮自动解锁
watch(
  unpaired,
  (v) => {
    if (v && !pairPollTimer) {
      pairPollTimer = setInterval(() => {
        void loadStatus(true);
      }, 5000);
    } else if (!v && pairPollTimer) {
      clearInterval(pairPollTimer);
      pairPollTimer = null;
    }
  },
  { immediate: true },
);

async function renderQr(url: string) {
  try {
    qrDataUrl.value = await QRCode.toDataURL(url, { margin: 1, width: 220 });
  } catch {
    qrDataUrl.value = "";
  }
}

function stopLoginPoll() {
  if (loginPollTimer) {
    clearInterval(loginPollTimer);
    loginPollTimer = null;
  }
}

async function handleLoginState(view: WeixinLoginView) {
  login.value = view;
  if (view.qr_url) {
    await renderQr(view.qr_url);
  }
  if (view.status === "confirmed" || view.status === "failed" || view.status === "binded") {
    stopLoginPoll();
    if (view.status === "confirmed") {
      message.success(t("settings.remote.loginSuccess"));
    }
    loggingIn.value = false;
    await loadStatus();
  }
}

async function handleStartLogin() {
  startingLogin.value = true;
  verifyCode.value = "";
  try {
    const view = await startWeixinLogin();
    loggingIn.value = true;
    await handleLoginState(view);
    stopLoginPoll();
    loginPollTimer = setInterval(async () => {
      try {
        await handleLoginState(await pollWeixinLogin());
      } catch {
        // 网络抖动忽略，下一轮重试
      }
    }, 1500);
  } catch (e) {
    message.error(t("settings.remote.loginStartFailed", { error: String(e) }));
  } finally {
    startingLogin.value = false;
  }
}

async function handleCopyLink() {
  const url = login.value?.qr_url;
  if (!url) return;
  try {
    await copyText(url);
    message.success(t("common.copySuccess"));
  } catch {
    message.error(t("common.copyFailed"));
  }
}

async function handleCancelLogin() {
  stopLoginPoll();
  loggingIn.value = false;
  login.value = null;
  qrDataUrl.value = "";
  try {
    await cancelWeixinLogin();
  } catch {
    // ignore
  }
}

async function handleSubmitCode() {
  const code = verifyCode.value.trim();
  if (!code) return;
  try {
    await submitWeixinVerifyCode(code);
    if (login.value) {
      login.value = { ...login.value, status: "scanned", message: "" };
    }
  } catch (e) {
    message.error(String(e));
  }
}

async function handleLogout() {
  try {
    await weixinLogout();
    message.success(t("settings.remote.logoutSuccess"));
    await loadStatus();
  } catch (e) {
    message.error(t("settings.remote.logoutFailed", { error: String(e) }));
  }
}

async function handleNotifyToggle(enabled: boolean) {
  if (!status.value) return;
  savingNotify.value = true;
  try {
    await saveWeixinConfig(enabled);
    status.value.notify_enabled = enabled;
    message.success(t("settings.remote.saveSuccess"));
  } catch (e) {
    status.value.notify_enabled = !enabled;
    message.error(t("settings.remote.saveFailed", { error: String(e) }));
  } finally {
    savingNotify.value = false;
  }
}

async function handleTest() {
  testing.value = true;
  try {
    await testWeixinPush();
    message.success(t("settings.remote.testSuccess"));
  } catch (e) {
    message.error(t("settings.remote.testFailed", { error: String(e) }));
  } finally {
    testing.value = false;
  }
}

onMounted(loadStatus);
onBeforeUnmount(() => {
  stopLoginPoll();
  if (pairPollTimer) {
    clearInterval(pairPollTimer);
    pairPollTimer = null;
  }
  if (loggingIn.value) {
    void cancelWeixinLogin().catch(() => {});
  }
});
</script>

<template>
  <section class="settings-section">
    <div class="settings-section-title">{{ t("settings.remote.title") }}</div>
    <p class="settings-hint">{{ t("settings.remote.description") }}</p>

    <NSpin :show="loading">
      <!-- 未登录：引导扫码 -->
      <template v-if="!loggedIn && !loggingIn">
        <div class="settings-block guide-card">
          <NAlert type="info" :show-icon="false" class="hint-block">
            {{ t("settings.remote.notLoggedIn") }}
          </NAlert>
          <div>
            <NButton
              type="primary"
              size="small"
              :loading="startingLogin"
              @click="handleStartLogin"
            >
              {{ t("settings.remote.startLogin") }}
            </NButton>
          </div>
        </div>
      </template>

      <!-- 登录中：二维码 + 状态 + 登录链接 -->
      <template v-if="loggingIn">
        <div class="settings-block login-card">
          <div class="login-panel">
            <div v-if="qrDataUrl" class="qr-wrap">
              <img :src="qrDataUrl" :alt="t('settings.remote.qrAlt')" class="qr-img" />
            </div>
            <div class="login-status">
              <template v-if="login?.status === 'need_verifycode'">
                <p class="settings-hint">{{ t("settings.remote.verifyPrompt") }}</p>
                <NForm inline :show-feedback="false">
                  <NFormItem>
                    <NInput
                      v-model:value="verifyCode"
                      :placeholder="t('settings.remote.verifyPlaceholder')"
                      style="max-width: 140px"
                      @keyup.enter="handleSubmitCode"
                    />
                  </NFormItem>
                  <NFormItem>
                    <NButton size="small" type="primary" @click="handleSubmitCode">
                      {{ t("settings.remote.verifySubmit") }}
                    </NButton>
                  </NFormItem>
                </NForm>
              </template>
              <template v-else>
                <p class="settings-hint">
                  {{
                    login?.message || t(`settings.remote.loginStatus_${login?.status || "waiting"}`)
                  }}
                </p>
              </template>
              <div v-if="login?.qr_url" class="login-link-row">
                <span class="login-link-label">{{ t("settings.remote.loginLink") }}</span>
                <span class="login-link">{{ login.qr_url }}</span>
                <NButton size="tiny" quaternary type="primary" @click="handleCopyLink">
                  {{ t("common.copy") }}
                </NButton>
              </div>
              <NButton size="small" quaternary @click="handleCancelLogin">
                {{ t("settings.remote.cancelLogin") }}
              </NButton>
            </div>
          </div>
        </div>
      </template>

      <!-- 已登录：状态 + 操作 -->
      <template v-if="loggedIn">
        <div class="settings-block status-card">
          <div class="status-grid">
            <div class="status-item">
              <span class="status-label">{{ t("settings.remote.accountLabel") }}</span>
              <NTag :type="status?.polling ? 'success' : 'warning'" size="small" :bordered="false">
                {{ status?.polling ? t("settings.remote.stateOnline") : t("settings.remote.stateIdle") }}
              </NTag>
            </div>
            <div class="status-item">
              <span class="status-label">{{ t("settings.remote.botLabel") }}</span>
              <span class="status-value">{{ status?.bot_id || "-" }}</span>
            </div>
            <div class="status-item">
              <span class="status-label">{{ t("settings.remote.loginTimeLabel") }}</span>
              <span class="status-value">{{ formatTime(status?.saved_at || 0) }}</span>
            </div>
            <div class="status-item">
              <span class="status-label">{{ t("settings.remote.peersLabel") }}</span>
              <span class="status-value">{{ status?.peers?.length || 0 }}</span>
            </div>
          </div>

          <NAlert
            v-if="status?.paused_remaining_ms"
            type="warning"
            :show-icon="false"
            class="hint-block"
          >
            {{ t("settings.remote.pausedHint", { minutes: Math.ceil((status.paused_remaining_ms || 0) / 60000) }) }}
          </NAlert>
          <NAlert v-else-if="!status?.peers?.length" type="info" :show-icon="false" class="hint-block">
            {{ t("settings.remote.pairHint") }}
          </NAlert>
          <NAlert v-else-if="!status?.notify_enabled" type="info" :show-icon="false" class="hint-block">
            {{ t("settings.remote.pushOffHint") }}
          </NAlert>
        </div>

        <div class="settings-block">
          <div class="setting-row">
            <div class="setting-row-main">
              <div class="setting-row-label">{{ t("settings.remote.notifyEnabled") }}</div>
              <div class="setting-row-desc">{{ t("settings.remote.notifyHint") }}</div>
            </div>
            <div class="setting-row-control">
              <NSwitch
                :value="status?.notify_enabled"
                :loading="savingNotify"
                @update:value="handleNotifyToggle"
              />
            </div>
          </div>
          <div class="setting-row">
            <div class="setting-row-main">
              <div class="form-actions">
                <NButton
                  size="small"
                  type="primary"
                  :loading="testing"
                  :disabled="unpaired"
                  @click="handleTest"
                >
                  {{ t("settings.remote.testPush") }}
                </NButton>
                <NButton size="small" quaternary type="error" @click="handleLogout">
                  {{ t("settings.remote.logout") }}
                </NButton>
              </div>
            </div>
          </div>
        </div>
      </template>
    </NSpin>
  </section>
</template>

<style scoped>
/* 分组标题、页面骨架与行式设置项样式已抽到 src/assets/main.css 统一维护 */

/* 未登录引导卡：非行式内容整体入卡，自行控制上下留白 */
.guide-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 10px;
  padding-bottom: 10px;
}

/* 登录中：二维码面板整体入卡，仅补充卡片上下留白 */
.login-card {
  padding-top: 8px;
  padding-bottom: 8px;
}

/* 已登录状态卡：状态栅格与提示整体入卡 */
.status-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 10px;
  padding-bottom: 10px;
}

/* 面板内提示文字处于 flex gap 容器中，抵消全局 .settings-hint 的顶部外边距 */
.login-status .settings-hint {
  margin: 0;
}

.hint-block {
  /* naive-ui 的 NAlert 自带 width:100%，改为适应内容宽度 */
  width: fit-content;
  max-width: 100%;
  margin-right: auto;
}

.login-panel {
  display: flex;
  gap: 24px;
  align-items: flex-start;
  padding: 6px 0 2px;
}

.qr-wrap {
  padding: 8px;
  background: #fff;
  border-radius: 8px;
  line-height: 0;
  flex-shrink: 0;
}

.qr-img {
  width: 200px;
  height: 200px;
}

.login-status {
  display: flex;
  flex-direction: column;
  gap: 14px;
  align-items: flex-start;
  min-width: 0;
  flex: 1;
  padding-top: 8px;
}

.login-link-row {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  max-width: 100%;
  padding: 8px 10px;
  border: 1px solid var(--ashell-border, rgba(128, 128, 128, 0.25));
  border-radius: 6px;
  background: var(--ashell-bg-muted, rgba(128, 128, 128, 0.06));
}

.login-link-label {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
  flex-shrink: 0;
  line-height: 20px;
}

.login-link {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted, #98a2b3);
  word-break: break-all;
  line-height: 20px;
  min-width: 0;
}

.login-link-row :deep(.n-button) {
  flex-shrink: 0;
  margin-left: auto;
}

.status-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px 24px;
}

.status-item {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
}

.status-label {
  color: var(--ashell-text-muted, #98a2b3);
  flex-shrink: 0;
}

.status-value {
  color: var(--ashell-text-strong);
  word-break: break-all;
}

.form-actions {
  display: flex;
  gap: 8px;
}
</style>
