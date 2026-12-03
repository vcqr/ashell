<script setup lang="ts">
import {
  RiBox3Line,
  RiDownloadCloudLine,
  RiGitBranchLine,
  RiGithubLine,
  RiLoopLeftLine,
} from "@remixicon/vue";
import { ref, computed, onMounted } from "vue";
import {
  NDescriptions,
  NDescriptionsItem,
  NButton,
  NIcon,
  NText,
  NProgress,
  useMessage,
} from "naive-ui";
import { useI18n } from "vue-i18n";

import { marked } from "marked";
import DOMPurify from "dompurify";
import { openExternal, isTauri } from "@/utils/platform";
import { useUpdater } from "@/composables/useUpdater";

const { t } = useI18n();
const message = useMessage();

const GITHUB_URL = "https://github.com/vcqr/ashell";
const GITEE_URL = "https://gitee.com/vcqr/ashell";
const DOCKER_URL = "https://github.com/vcqr/ashell/pkgs/container/ashell-server";

const version = ref<string>("");

const {
  updateState,
  newVersion,
  releaseBody,
  downloadProgress,
  checkForUpdates,
  downloadAndInstall,
} = useUpdater();

const renderedReleaseNotes = computed(() => {
  if (!releaseBody.value) return "";
  try {
    const raw = marked.parse(releaseBody.value) as string;
    return DOMPurify.sanitize(raw);
  } catch {
    return "";
  }
});

onMounted(async () => {
  try {
    if (isTauri) {
      const { getVersion } = await import("@tauri-apps/api/app");
      version.value = await getVersion();
    } else {
      // Web 版从后端 /health 拿版本号
      const resp = await fetch("/health");
      const health = (await resp.json()) as { version?: string };
      version.value = health?.version ?? t("common.unknown");
    }
  } catch {
    version.value = t("common.unknown");
  }
});

function open(url: string) {
  try {
    openExternal(url);
  } catch (err) {
    console.error(t("common.openLinkFailed"), err);
  }
}

async function handleCheck() {
  try {
    const found = await checkForUpdates();
    if (!found) {
      message.success(t("settings.about.upToDate"));
    }
  } catch (e) {
    message.error(t("settings.about.checkFailed", { error: String(e) }));
  }
}

async function handleDownload() {
  try {
    await downloadAndInstall(() =>
      message.success(t("settings.about.updateInstalled")),
    );
  } catch (e) {
    message.error(t("settings.about.downloadFailed", { error: String(e) }));
  }
}

function handleReleaseNotesClick(e: MouseEvent) {
  const anchor = (e.target as HTMLElement)?.closest("a");
  if (anchor?.href) {
    e.preventDefault();
    open(anchor.href);
  }
}
</script>

<template>
  <section class="settings-section">
    <div class="settings-section-title">{{ t("settings.about.title") }}</div>

    <div class="settings-block about-info-card">
      <div class="about-header">
        <img src="/icon.png" alt="AShell" class="about-icon" />
        <p class="intro">
          {{ t("settings.about.intro") }}
        </p>
      </div>
      <NDescriptions :column="1" size="small" label-placement="left">
        <NDescriptionsItem :label="t('settings.about.appName')">AShell</NDescriptionsItem>
        <NDescriptionsItem :label="t('settings.about.version')">{{
          version || t("settings.about.loadingVersion")
        }}</NDescriptionsItem>
        <NDescriptionsItem :label="t('settings.about.github')">
          <NButton text type="primary" @click="open(GITHUB_URL)">
            <template #icon>
              <NIcon><RiGithubLine /></NIcon>
            </template>
            {{ GITHUB_URL }}
          </NButton>
        </NDescriptionsItem>
        <NDescriptionsItem :label="t('settings.about.gitee')">
          <NButton text type="primary" @click="open(GITEE_URL)">
            <template #icon>
              <NIcon><RiGitBranchLine /></NIcon>
            </template>
            {{ GITEE_URL }}
          </NButton>
        </NDescriptionsItem>
        <NDescriptionsItem :label="t('settings.about.docker')">
          <NButton text type="primary" @click="open(DOCKER_URL)">
            <template #icon>
              <NIcon><RiBox3Line /></NIcon>
            </template>
            {{ DOCKER_URL }}
          </NButton>
        </NDescriptionsItem>
      </NDescriptions>
    </div>

    <div class="settings-block update-card">
      <div class="update-area">
        <NButton
          size="small"
          :loading="updateState === 'checking'"
          :disabled="updateState === 'downloading'"
          @click="handleCheck"
        >
          <template #icon>
            <NIcon><RiLoopLeftLine /></NIcon>
          </template>
          {{
            updateState === "checking"
              ? t("settings.about.checking")
              : t("settings.about.checkUpdate")
          }}
        </NButton>

        <template
          v-if="updateState === 'available' || updateState === 'downloading'"
        >
          <NText depth="2" class="update-version">
            {{ t("settings.about.newVersionAvailable", { version: newVersion }) }}
          </NText>
          <NButton
            v-if="updateState === 'available'"
            type="primary"
            size="small"
            @click="handleDownload"
          >
            <template #icon>
              <NIcon><RiDownloadCloudLine /></NIcon>
            </template>
            {{ t("settings.about.downloadInstall") }}
          </NButton>
        </template>

        <NProgress
          v-if="updateState === 'downloading'"
          type="line"
          :percentage="downloadProgress"
          :height="6"
          :show-indicator="false"
          class="update-progress"
        />
      </div>

      <div
        v-if="
          (updateState === 'available' || updateState === 'downloading') &&
          renderedReleaseNotes
        "
        class="release-notes"
      >
        <div class="release-notes-title">
          {{ t("settings.about.releaseNotes") }}
        </div>
        <!-- eslint-disable-next-line vue/no-v-html -- DOMPurify 已对 marked 输出做消毒 -->
        <div class="release-notes-body" @click="handleReleaseNotesClick" v-html="renderedReleaseNotes"></div>
      </div>
    </div>
  </section>
</template>

<style scoped>
/* 分组标题、页面骨架样式已抽到 src/assets/main.css 统一维护 */

/* 信息卡：Logo、简介与版本/链接描述列表整体入卡，内部布局保持原样 */
.about-info-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 12px;
  padding-bottom: 12px;
}

/* 更新卡：检查/下载安装操作与更新日志 */
.update-card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-top: 10px;
  padding-bottom: 10px;
}

.intro {
  margin: 0;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  line-height: 1.7;
  color: var(--ashell-text);
}

.about-header {
  display: flex;
  align-items: flex-start;
  gap: 14px;
}

.about-icon {
  width: 64px;
  height: 64px;
  border-radius: 14px;
  flex-shrink: 0;
  object-fit: contain;
}

.settings-section :deep(.n-descriptions),
.settings-section :deep(.n-descriptions .n-descriptions-table-header),
.settings-section :deep(.n-descriptions .n-descriptions-table-content) {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
}

.settings-section :deep(.n-descriptions .n-button) {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
}

.update-area {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

.update-version {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
}

.update-progress {
  width: 100%;
}

.release-notes {
  max-height: 240px;
  overflow-y: auto;
  border: 1px solid var(--ashell-border-soft);
  border-radius: 8px;
  padding: 10px 14px;
}

.release-notes-title {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-muted);
  margin-bottom: 8px;
}

.release-notes-body {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  line-height: 1.6;
  color: var(--ashell-text);
}

.release-notes-body :deep(h1),
.release-notes-body :deep(h2),
.release-notes-body :deep(h3) {
  font-size: calc(14px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  margin: 10px 0 6px;
}

.release-notes-body :deep(ul),
.release-notes-body :deep(ol) {
  padding-left: 20px;
  margin: 4px 0;
}

.release-notes-body :deep(li) {
  margin: 2px 0;
}

.release-notes-body :deep(code) {
  font-family: var(--ashell-mono-font, monospace);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  background: var(--ashell-hover);
  padding: 1px 4px;
  border-radius: 3px;
}

.release-notes-body :deep(pre) {
  background: var(--ashell-hover);
  padding: 8px 10px;
  border-radius: 6px;
  overflow-x: auto;
  margin: 6px 0;
}

.release-notes-body :deep(pre code) {
  background: none;
  padding: 0;
}

.release-notes-body :deep(a) {
  color: var(--n-color-primary, #18a058);
}

.release-notes-body :deep(p) {
  margin: 4px 0;
}
</style>
