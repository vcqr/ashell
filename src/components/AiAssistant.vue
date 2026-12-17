<script setup lang="ts">
import {
  RiArrowDownLine,
  RiArrowDownSLine,
  RiAddLine,
  RiBookmarkLine,
  RiCheckboxCircleLine,
  RiCheckLine,
  RiCloseCircleLine,
  RiCloseLine,
  RiArrowGoForwardLine,
  RiDeleteBinLine,
  RiDownloadLine,
  RiErrorWarningLine,
  RiExternalLinkLine,
  RiFileCopyLine,
  RiFileTextLine,
  RiHistoryLine,
  RiKeyboardLine,
  RiBrainLine,
  RiChatNewLine,
  RiPushpinFill,
  RiPushpinLine,
  RiQuestionLine,
  RiSendPlaneLine,
  RiSettingsLine,
  RiShieldKeyholeLine,
  RiSparklingLine,
  RiStarFill,
  RiStarLine,
  RiStopCircleLine,
  RiToolsLine,
} from "@remixicon/vue";
import { ref, computed, onMounted, onBeforeUnmount, nextTick, watch, watchEffect } from "vue";
import { storeToRefs } from "pinia";
import type { UnlistenFn } from "@/utils/eventBus";
import { busListen } from "@/utils/eventBus";
import { request } from "@/api/client";
import { openExternal, isTauri } from "@/utils/platform";
import { saveTextFile, openTextFile, readPasteboardSessionFile, writeImportHistory, saveAiSession, listAiSessions, readAiSession, deleteAiSession } from "@/utils/fileInterop";
import { marked, type Token, type Tokens } from "marked";
// hljs 用 lib/core + 按需注册：全量入口打包约 190 种语言体积过大，
// 只注册 AI 对话常见语言；未注册语言由调用方回退 plaintext
import hljs from "highlight.js/lib/core";
import bashLang from "highlight.js/lib/languages/bash";
import shellLang from "highlight.js/lib/languages/shell";
import cLang from "highlight.js/lib/languages/c";
import cppLang from "highlight.js/lib/languages/cpp";
import cssLang from "highlight.js/lib/languages/css";
import diffLang from "highlight.js/lib/languages/diff";
import dockerfileLang from "highlight.js/lib/languages/dockerfile";
import goLang from "highlight.js/lib/languages/go";
import iniLang from "highlight.js/lib/languages/ini";
import javaLang from "highlight.js/lib/languages/java";
import javascriptLang from "highlight.js/lib/languages/javascript";
import jsonLang from "highlight.js/lib/languages/json";
import kotlinLang from "highlight.js/lib/languages/kotlin";
import makefileLang from "highlight.js/lib/languages/makefile";
import markdownLang from "highlight.js/lib/languages/markdown";
import phpLang from "highlight.js/lib/languages/php";
import plaintextLang from "highlight.js/lib/languages/plaintext";
import pythonLang from "highlight.js/lib/languages/python";
import rustLang from "highlight.js/lib/languages/rust";
import sqlLang from "highlight.js/lib/languages/sql";
// v11 无独立 toml 模块，toml 是 ini 的别名，注册 ini 即覆盖
import typescriptLang from "highlight.js/lib/languages/typescript";
import xmlLang from "highlight.js/lib/languages/xml";
import yamlLang from "highlight.js/lib/languages/yaml";
import AiStreamText from "@/components/AiStreamText.vue";

hljs.registerLanguage("bash", bashLang);
hljs.registerLanguage("shell", shellLang);
hljs.registerLanguage("c", cLang);
hljs.registerLanguage("cpp", cppLang);
hljs.registerLanguage("css", cssLang);
hljs.registerLanguage("diff", diffLang);
hljs.registerLanguage("dockerfile", dockerfileLang);
hljs.registerLanguage("go", goLang);
hljs.registerLanguage("ini", iniLang);
hljs.registerLanguage("java", javaLang);
hljs.registerLanguage("javascript", javascriptLang);
hljs.registerLanguage("json", jsonLang);
hljs.registerLanguage("kotlin", kotlinLang);
hljs.registerLanguage("makefile", makefileLang);
hljs.registerLanguage("markdown", markdownLang);
hljs.registerLanguage("php", phpLang);
hljs.registerLanguage("plaintext", plaintextLang);
hljs.registerLanguage("python", pythonLang);
hljs.registerLanguage("rust", rustLang);
hljs.registerLanguage("sql", sqlLang);
hljs.registerLanguage("typescript", typescriptLang);
hljs.registerLanguage("xml", xmlLang);
hljs.registerLanguage("yaml", yamlLang);
import DOMPurify from "dompurify";
import {
  NInput,
  NButton,
  NIcon,
  NScrollbar,
  NSpace,
  NCheckbox,
  NDrawer,
  NDrawerContent,
  NDropdown,
  NModal,
  NCard,
  NPopover,
  NSelect,
  useMessage,
} from "naive-ui";


import { copyText as copyToClipboard } from "@/utils/clipboard";
import { useSemanticColors } from "@/composables/useSemanticColors";
import { useI18n } from "vue-i18n";
import type {
  AiCompactInfo,
  AiUsageStats,
  AiSessionMeta,
  ChatMessage,
  MessageApproval,
  MessageAskUser,
  ProcessStep,
} from "@/types";
import { useApiStore } from "@/stores/api";
import { useAiStore } from "@/stores/ai";
import { useAiConfigStore } from "@/stores/aiConfig";
import { usePhraseStore } from "@/stores/phrases";
import { getApiInfo } from "@/api/client";
import { openAiInNewWindow } from "@/utils/newWindow";
import { enabledModelIds } from "@/composables/useAiConfig";
import { useAiPin } from "@/composables/useAiPin";
import { usePanelSwitchClosed } from "@/composables/usePanels";
import { useDrawerWidth } from "@/composables/useDrawerWidth";
import { useStickToBottom } from "@/composables/useStickToBottom";

const props = defineProps<{
  open: boolean;
  /** 当前激活终端 tab 的 SSH session id（无激活终端时为空） */
  sid?: string | null;
  /** 独立窗口模式：铺满窗口，关闭=关窗口，不渲染拖宽手柄与弹出按钮 */
  standalone?: boolean;
  /** 所属终端 tab 标题（独立窗口标题栏显示用） */
  hostName?: string | null;
}>();

const emit = defineEmits<{
  "update:open": [value: boolean];
  /** 引导卡片请求打开"模型供应商管理"弹窗（宿主窗口挂载该弹窗并接线） */
  openProviders: [];
}>();

const apiStore = useApiStore();
const aiStore = useAiStore();
const aiConfig = useAiConfigStore();
const phraseStore = usePhraseStore();
const message = useMessage();
const { t } = useI18n();
// 上下文状态位随占用率取语义色（跟随主题 token，明暗各自过 AA）
const semantic = useSemanticColors();

/** 复制文本：Tauri 插件优先（免 WKWebView 授权提示），失败降级浏览器 API */
async function copyText(text: string) {
  if (!text) return;
  try {
    await copyToClipboard(text);
    message.success(t("common.copySuccess"));
    return;
  } catch {
    // ignore
  }
  try {
    await navigator.clipboard?.writeText(text);
    message.success(t("common.copySuccess"));
  } catch {
    message.error(t("common.copyFailed"));
  }
}

// ── Model config ──
//
// 供应商与引擎配置存于共享 store（useAiConfigStore），设置面板与本面板共用同一份状态。
// 后端在切换时物化到 ~/.ashell/ai/.env，sidecar 新会话启动时读取。

const { providers, activeEngine, activeSidecarType, activeEngineLabel } =
  storeToRefs(aiConfig);
const switching = computed(() => aiConfig.busy);

/** pill 文案：供应商名 / 模型名，分两段渲染 */
const pickerParts = computed(() => {
  const provider = providers.value.find((p) => p.id === activeEngine.value?.provider_id);
  return {
    provider: provider?.name ?? "",
    model: activeEngine.value?.active_model_id || "",
  };
});

/** 模型选择器选项：两级级联--供应商为顶级（hover 展开子菜单），模型为叶子。
 * 只列启用的候选模型：全部禁用的供应商从选择器隐藏 */
const modelPickerOptions = computed(() =>
  providers.value
    .map((p) => ({ provider: p, models: enabledModelIds(p) }))
    .filter(({ models }) => models.length > 0)
    .map(({ provider, models }) => ({
      label: provider.name,
      key: provider.id,
      children: models.map((mid) => ({
        label: mid,
        key: `${provider.id}::${mid}`,
      })),
    })),
);

function onPickModel(key: string | number) {
  const val = String(key);
  const idx = val.indexOf("::");
  if (idx < 0) return;
  try {
    aiConfig.patchEngine({
      provider_id: val.slice(0, idx),
      active_model_id: val.slice(idx + 2),
    });
  } catch (e) {
    console.error("[AI] onPickModel failed:", e);
  }
}

// ── 引擎配置预检 ──
//
// 引擎未绑定供应商（pi 还需已选模型）时，sidecar 起不来（create 直接抛错、
// 打开面板一片空白）或起来后首轮对话报英文认证错误。这里在发送前拦截，
// 聊天区渲染引导卡片就地补齐配置；enginesState 未加载完成时放行（fail-open），
// 避免配置读取失败把助手整个堵死。

const configIssues = computed<string[]>(() => {
  const engine = aiConfig.activeEngine;
  if (!engine) return [];
  const issues: string[] = [];
  if (!engine.provider_id) issues.push("provider");
  if (engine.provider_id && engine.engine === "pi" && !engine.active_model_id) {
    issues.push("model");
  }
  return issues;
});

const providerOptions = computed(() =>
  providers.value.map((p) => ({ label: p.name, value: p.id })),
);

const setupModelOptions = computed(() =>
  enabledModelIds(aiConfig.activeProvider).map((id) => ({
    label: id,
    value: id,
  })),
);

async function onSetupPickProvider(id: string) {
  try {
    // 后端在 provider 变更时会自动解析第一个模型，pi 的"未选模型"随之一并解决
    await aiConfig.patchEngine({ provider_id: id });
  } catch (e) {
    console.error("[AI] setup pick provider failed:", e);
    message.error(t("settings.ai.saveFailed", { error: String(e) }));
  }
}

async function onSetupPickModel(id: string) {
  try {
    await aiConfig.patchEngine({ active_model_id: id });
  } catch (e) {
    console.error("[AI] setup pick model failed:", e);
    message.error(t("settings.ai.saveFailed", { error: String(e) }));
  }
}

/** 发送被预检拦截时：滚回顶部并高亮引导卡片 */
const setupPulse = ref(false);
let setupPulseTimer: ReturnType<typeof setTimeout> | null = null;

function attentionSetup() {
  void nextTick(() => scrollEl()?.scrollTo({ top: 0, behavior: "auto" }));
  setupPulse.value = true;
  if (setupPulseTimer) clearTimeout(setupPulseTimer);
  setupPulseTimer = setTimeout(() => (setupPulse.value = false), 1500);
}

// 抽屉宽度拖拽：记忆/拖动/上限接线统一在 useDrawerWidth（右缘锚定）
const { width, resizing, onResizeStart } = useDrawerWidth({
  storageKey: "ashell:ai-width",
  minWidth: 320,
  defaultWidth: 420,
});

/** 固定（停靠）态：主内容区让位并排显示，切 tab / 开其他面板不自动收起 */
const aiPinned = useAiPin();
// 被互斥切换关闭：跳过离场滑动动画，避免旧面板滑出与新面板滑入交叠出重影
const switchClosed = usePanelSwitchClosed("ai");

// 固定时内容区让位（App 的 .app-content right 读同一变量）；独立窗口无停靠。
// 锚点叠加本地文件停靠宽度：两个面板同时停靠时 AI 排在本地文件左侧
watchEffect(() => {
  const docked = props.open && aiPinned.value && !props.standalone;
  document.documentElement.style.setProperty(
    "--ashell-ai-w",
    docked ? `${width.value}px` : "0px",
  );
});

onBeforeUnmount(() => {
  document.documentElement.style.setProperty("--ashell-ai-w", "0px");
});

const panelStyle = computed(() => {
  // 独立窗口模式：铺满窗口，由 .standalone 类接管布局
  if (props.standalone) return {}
  return {
    width: `${width.value}px`,
    // 固定（停靠）态不做滑入动画：内容区让位变量已就位，
    // 滑入期间会看到面板盖在已让位的空白上（与 LocalFilesDrawer 同理）
    transition:
      resizing.value || aiPinned.value || switchClosed.value
        ? "none"
        : "transform 0.25s ease, box-shadow 0.15s ease",
    // 关闭态平移与锚点同参：固定态锚定 right = 活动栏 + 本地文件停靠宽，
    // 浮动态锚定 right = 活动栏（见 .ai-panel / .ai-panel.pinned），
    // 平移需叠加对应偏移才能完全移出屏外
    transform: props.open
      ? "translateX(0)"
      : aiPinned.value
        ? "translateX(calc(100% + var(--ashell-activity-w, 0px) + var(--ashell-local-files-w, 0px)))"
        : "translateX(calc(100% + var(--ashell-activity-w, 0px)))",
  }
});

// ── Markdown ──

const DOMPURIFY_CONFIG = {
  ALLOWED_TAGS: [
    "p", "br", "hr", "pre", "blockquote", "code", "kbd", "samp", "var",
    "h1", "h2", "h3", "h4", "h5", "h6",
    "strong", "b", "em", "i", "u", "s", "strike", "del", "ins", "mark",
    "small", "sub", "sup",
    "ul", "ol", "li", "dl", "dt", "dd",
    "a", "img", "figure", "figcaption",
    "table", "thead", "tbody", "tfoot", "tr", "th", "td", "caption",
    "div", "span", "section", "article", "aside", "header", "footer", "nav", "main",
    "details", "summary",
    "abbr", "address", "cite", "q", "time", "data", "wbr",
    "input",
  ],
  ALLOWED_ATTR: [
    "href", "src", "alt", "title", "class", "id", "name", "target", "rel",
    "width", "height", "colspan", "rowspan", "type", "aria-*", "data-*",
    "checked",
  ],
  FORBID_TAGS: ["script", "style", "iframe", "form", "button", "svg", "math"],
  FORBID_ATTR: ["onerror", "onload", "onmouseover", "onfocus", "onblur", "onclick"],
  ADD_TAGS: ["custom-tag"],
  ADD_ATTR: ["data-custom"],
};

marked.setOptions({ breaks: true, gfm: true });

// 流式增量渲染降级开关：isStreaming 气泡解析期间置位，code 渲染器跳过 hljs
// 高亮（增量帧 ~20/s 高频到达，全文校准帧到达后会以非流式完整重渲并进缓存）
let streamingRender = false;

const codeHighlightExtension = {
  name: "code",
  // marked 类型里 renderer 接收通用 Token；名为 "code" 的扩展运行时只会收到 Tokens.Code
  renderer(token: Token) {
    const codeToken = token as Tokens.Code;
    const text = codeToken.text || "";
    const lang = codeToken.lang || "";
    const language = lang && hljs.getLanguage(lang) ? lang : "plaintext";
    if (streamingRender) {
      const langLabel =
        language !== "plaintext" ? `<div class="code-lang">${language}</div>` : "";
      const copyBtn = `<span class="code-copy-btn" data-copy-code title="${t("common.copy")}">⧉</span>`;
      return `<div class="code-block">${langLabel}${copyBtn}<pre><code class="hljs language-${language}">${escapeHtml(text)}</code></pre></div>`;
    }
    const highlighted = hljs.highlight(text, { language }).value;
    const langLabel =
      language !== "plaintext"
        ? `<div class="code-lang">${language}</div>`
        : "";
    // 复制按钮用 span（DOMPurify FORBID_TAGS 含 button/svg），点击经 .chat-list
    // 事件委托读取同块 code 的 textContent。⧉ = U+29C9。
    const copyBtn = `<span class="code-copy-btn" data-copy-code title="${t("common.copy")}">⧉</span>`;
    return `<div class="code-block">${langLabel}${copyBtn}<pre><code class="hljs language-${language}">${highlighted}</code></pre></div>`;
  },
};

marked.use({ extensions: [codeHighlightExtension] });

function escapeHtml(text: string): string {
  if (!text) return "";
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#039;");
}

// 内容寻址缓存：模板里多处 v-html 直调 parseMarkdown，任一消息流式更新都会
// 重渲染整个消息列表，未缓存时已渲染的历史消息会被全量重解析（marked+hljs+DOMPurify）。
// 流式场景热点集中在最新一条消息，历史内容命中缓存后每次 tick 只解析增量那条。
const markdownCache = new Map<string, string>();
const MARKDOWN_CACHE_MAX = 500;

function parseMarkdown(content: string, streaming = false): string {
  const cached = markdownCache.get(content);
  if (cached !== undefined) return cached;
  // 流式中间态不入缓存：内容串逐帧变化不可复用，且未高亮结果会顶掉历史条目
  if (streaming) {
    streamingRender = true;
    try {
      return DOMPurify.sanitize(
        marked.parse(content) as string,
        DOMPURIFY_CONFIG,
      );
    } finally {
      streamingRender = false;
    }
  }
  const html = DOMPurify.sanitize(
    marked.parse(content) as string,
    DOMPURIFY_CONFIG,
  );
  // 超上限整表清空：缓存的是纯函数结果，清空只影响性能不影响正确性
  if (markdownCache.size >= MARKDOWN_CACHE_MAX) markdownCache.clear();
  markdownCache.set(content, html);
  return html;
}

// ── Chat state ──
//
// 状态分两类：
// - 全局 UI 状态（input、showConfirmDialog 等）保留在组件局部
// - 每个 ssid 的会话状态（messages/seq/isTyping/...）从 useAiStore 取
//
// 当 props.sid 为空（无激活终端）时，组件展示 empty state，不允许 spawn 也不允许 send。

const ASSISTANT_NAME = computed(() => t("ai.name"));

const input = ref("");
const showConfirmDialog = ref(false);
const showPopupConfirmDialog = ref(false);
/** 滚动区包装元素：贴底 composable 经它取 NScrollbar 内部滚动容器 */
const scrollAreaEl = ref<HTMLElement | null>(null);

/** 当前激活的 ssid（空字符串表示无终端） */
const currentSsid = computed(() => props.sid ?? "");

/** 当前 ssid 的会话；ssid 为空时返回 undefined */
const currentSession = computed(() =>
  currentSsid.value ? aiStore.sessions[currentSsid.value] : undefined,
);

const messages = computed<ChatMessage[]>(
  () => currentSession.value?.messages ?? [],
);
const isTyping = computed(() => currentSession.value?.isTyping ?? false);
const isApprovalActive = computed(
  () => currentSession.value?.isApprovalActive ?? false,
);
/** 会话级上下文占用（输入框工具栏状态位） */
const contextUsage = computed(() => currentSession.value?.contextUsage ?? null);
/** 占用百分比收敛值：null 表示未知（刚压缩完等），chip 隐藏 */
const ctxPercent = computed(() => contextUsage.value?.contextPercent);

const canSend = computed(
  () =>
    input.value.trim().length > 0 &&
    !isTyping.value &&
    !isApprovalActive.value &&
    currentSsid.value !== "",
);

function nowStr() {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** token 数紧凑格式：1234 → 1.2k，1234567 → 1.2M */
function formatTokenCount(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 10_000) return `${Math.round(n / 1000)}k`;
  if (n >= 1000) return `${(n / 1000).toFixed(1)}k`;
  return String(n);
}

/** 单条消息下方用量小字：↑in ↓out · cache xx% · ctx xx% · $cost */
function formatUsage(u: AiUsageStats): string {
  const parts = [
    `↑${formatTokenCount(u.input)}`,
    `↓${formatTokenCount(u.output)}`,
  ];
  const cacheTotal = u.cacheRead + u.cacheWrite;
  const requestTotal = u.input + cacheTotal;
  if (requestTotal > 0) {
    parts.push(
      t("ai.cacheRatio", {
        percent: Math.round((u.cacheRead / requestTotal) * 100),
      }),
    );
  }
  if (u.contextPercent != null) {
    parts.push(t("ai.ctxRatio", { percent: u.contextPercent }));
  }
  if (u.cost != null && u.cost > 0) {
    parts.push(`$${u.cost < 0.01 ? u.cost.toFixed(4) : u.cost.toFixed(2)}`);
  }
  return parts.join(" · ");
}

/** 用量悬浮提示：缓存明细 + 上下文明细 */
function usageTooltip(u: AiUsageStats): string {
  const lines: string[] = [];
  if (u.contextTokens != null && u.contextWindow != null) {
    lines.push(
      t("ai.ctxDetail", {
        tokens: formatTokenCount(u.contextTokens),
        window: formatTokenCount(u.contextWindow),
      }),
    );
  }
  if (u.cacheRead > 0 || u.cacheWrite > 0) {
    lines.push(
      t("ai.cacheDetail", {
        read: formatTokenCount(u.cacheRead),
        write: formatTokenCount(u.cacheWrite),
      }),
    );
  }
  return lines.join("\n");
}

/** 输入区上下文状态位的悬浮提示：占用明细 + 压缩行为说明 */
function ctxTooltip(): string {
  const lines: string[] = [];
  const cu = contextUsage.value;
  if (cu?.contextTokens != null && cu?.contextWindow != null) {
    lines.push(
      t("ai.ctxDetail", {
        tokens: formatTokenCount(cu.contextTokens),
        window: formatTokenCount(cu.contextWindow),
      }),
    );
  }
  lines.push(t("ai.ctxHint"));
  return lines.join("\n");
}

// ── ZCode 式消息分段：思考/工具过程聚合为可折叠活动组，正文无气泡呈现 ──

type ChatSegment =
  | { kind: "user"; msg: ChatMessage }
  | { kind: "activity"; id: number; msgs: ChatMessage[] }
  | { kind: "plain"; msg: ChatMessage };

// 每秒节拍由 store 的 nowTick 驱动（动画循环实测在跑），组件不再自建定时器

const chatSegments = computed<ChatSegment[]>(() => {
  const segs: ChatSegment[] = [];
  let activity: ChatMessage[] | null = null;
  const flush = () => {
    if (!activity || activity.length === 0) {
      activity = null;
      return;
    }
    segs.push({ kind: "activity", id: activity[0]!.id, msgs: activity });
    activity = null;
  };
  for (const m of messages.value) {
    // 审批答复（裸 y/n）：卡片状态已回写为已允许/已拒绝，不再渲染为独立气泡
    if (m.role === "user" && isBareApprovalAnswer(m.content)) continue;
    if (m.thinking || m.isProcess) {
      if (!activity) activity = [];
      activity.push(m);
      continue;
    }
    flush();
    segs.push({ kind: m.role === "user" ? "user" : "plain", msg: m });
  }
  flush();
  return segs;
});

/** 裸 y/n：协议约定的审批答复，不是用户真实发言 */
function isBareApprovalAnswer(content: string): boolean {
  const c = content.trim();
  return c === "y" || c === "n";
}

/** 活动组是否仍在流式进行：本轮回答尚未出现的工作阶段（含工具执行）。
 *  交错流（正文气泡已创建但思考段仍在打字）时本组仍活跃；
 *  工具执行等工作阶段（组后无 assistant 正文）也保持活跃+计时 */
function segLive(seg: Extract<ChatSegment, { kind: "activity" }>): boolean {
  if (!isTyping.value) return false;
  const thinkMsgId =
    aiStore.sessions[currentSsid.value]?.streamSegs.thinking?.msgId ?? null;
  if (thinkMsgId !== null && seg.msgs.some((m) => m.id === thinkMsgId)) return true;
  const lastMsg = seg.msgs[seg.msgs.length - 1]!;
  const idx = messages.value.findIndex((m) => m.id === lastMsg.id);
  const after = messages.value.slice(idx + 1);
  // 组后出现 assistant 正文且已有可见输出 → 回答阶段开始；审批卡属于工作阶段不算。
  // 正文"开段但还没打字"的空流式泡（TEXT_START 已到、增量未到）仍属工作阶段：
  // 思考结束到首字输出之间的空窗里组保持活跃+计时，避免看起来像卡住
  return !after.some(
    (m) =>
      m.role === "assistant" &&
      !m.approval &&
      // 读 liveTextMsgId（派生 computed，值不变不触发重算）而非 liveText
      // 本体：这里只关心打字段属于哪条消息，不应跟随每拍文本更新
      (!m.isStreaming || !!m.content || aiStore.liveTextMsgId === m.id),
  );
}

// 组展开状态：用户显式点按 > 默认（live 展开 / 完成折叠）
const groupOpen = ref(new Map<number, boolean>());
function toggleGroup(id: number) {
  const next = new Map(groupOpen.value);
  // 以生效状态（覆盖值 ?? live 默认）为基准取反：轮次结束后 segLive 恒为
  // false，若用它当基准，第二次点击仍会算出「展开」导致再也折不回去
  const seg = chatSegments.value.find(
    (s): s is Extract<ChatSegment, { kind: "activity" }> => s.kind === "activity" && s.id === id,
  );
  const currently = seg ? groupExpanded(seg) : (groupOpen.value.get(id) ?? false);
  next.set(id, !currently);
  groupOpen.value = next;
}
function groupExpanded(seg: Extract<ChatSegment, { kind: "activity" }>): boolean {
  return groupOpen.value.get(seg.id) ?? segLive(seg);
}

// 行展开状态（思考内容/过程步骤详情）：key = `t${msgId}` 或 `${msgId}:${stepIdx}`
const rowOpenSet = ref(new Set<string>());
function toggleRow(key: string) {
  const next = new Set(rowOpenSet.value);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  rowOpenSet.value = next;
}
function rowOpen(key: string): boolean {
  return rowOpenSet.value.has(key);
}

/** 活动组头部耗时：首行 ts → 组后第一条消息 ts（单思考轮时≈思考结束时刻；
 *  live 组以当前时刻为终点） */
function activityElapsed(seg: Extract<ChatSegment, { kind: "activity" }>): string {
  const first = seg.msgs[0]?.ts;
  if (!first) return "";
  const last = segEndTs(seg);
  const sec = Math.max(1, Math.round((last - first) / 1000));
  return t("ai.workingFor", { sec });
}

/** 活动组的结束时刻：组后第一条消息的 ts（≈思考/工具全部结束）；
 *  live 组用当前时刻；无后继消息时回退到末行 ts */
function segEndTs(seg: Extract<ChatSegment, { kind: "activity" }>): number {
  const lastMsg = seg.msgs[seg.msgs.length - 1]!;
  const idx = messages.value.findIndex((m) => m.id === lastMsg.id);
  const next = messages.value[idx + 1];
  if (segLive(seg)) return aiStore.nowTick;
  return next?.ts ?? lastMsg.ts ?? 0;
}

/** 行耗时：到下一条活动消息（末行则到组后第一条消息）的秒数 */
function rowDuration(
  seg: Extract<ChatSegment, { kind: "activity" }>,
  m: ChatMessage,
): string {
  if (!m.ts) return "";
  const idx = seg.msgs.findIndex((x) => x.id === m.id);
  const nextMsg =
    seg.msgs[idx + 1] ?? messages.value[messages.value.findIndex((x) => x.id === m.id) + 1];
  const end = nextMsg?.ts ?? (segLive(seg) ? aiStore.nowTick : m.ts);
  const sec = Math.max(1, Math.round((end - m.ts) / 1000));
  return t("ai.rowDuration", { sec });
}

/** 过程步骤行标签：工具调用取命令首行，结果显示输出预览 */
function stepLabel(step: ProcessStep): string {
  if (step.type === "tool_call") {
    const cmd = step.command?.split("\n")[0]?.trim();
    if (cmd) return `${step.toolName} · ${cmd.slice(0, 72)}`;
    if (step.argsJson) {
      return `${step.toolName} · ${step.argsJson.replace(/\s+/g, " ").slice(0, 64)}`;
    }
    return step.toolName || t("ai.process.empty");
  }
  const src = step.output ?? step.content;
  const plain = src
    .replace(/[#*`>]/g, "")
    .replace(/\\n/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  const head = step.isError ? t("ai.retFailed") : t("ai.retOk");
  return plain ? `${head} · ${plain.slice(0, 72)}` : head;
}

// 已返回结果工具的 toolCallId 集合：与调用行按协议 id 配对
const answeredToolCallIds = computed(() => {
  const ids = new Set<string>();
  for (const m of messages.value) {
    if (!m.processSteps) continue;
    for (const s of m.processSteps) {
      if (s.type === "tool_ret" && s.toolCallId) ids.add(s.toolCallId);
    }
  }
  return ids;
});

/** 调用行是否仍在执行：轮次进行中且对应结果行尚未到达。
 *  无 id 的旧帧（历史会话）不渲染运行态；轮次结束后一律视为完成 */
function stepRunning(step: ProcessStep): boolean {
  return (
    step.type === "tool_call" &&
    !!step.toolCallId &&
    isTyping.value &&
    !answeredToolCallIds.value.has(step.toolCallId)
  );
}

// 贴底跟随：stick 状态机、瞬时滚动与内容增长 watcher 在 useStickToBottom
const { stickBottom, onScroll: onChatScroll, scrollToBottom, scrollEl } =
  useStickToBottom({
    getEl: () =>
      scrollAreaEl.value?.querySelector<HTMLElement>(".n-scrollbar-container") ??
      null,
    sources: () => [
      messages.value,
      isTyping.value,
      aiStore.liveText?.text?.length ?? 0,
    ],
  });

// 切换终端 tab / 重新打开面板：定位到新会话的最新消息并恢复跟随
watch(
  currentSsid,
  () => {
    scrollToBottom();
  },
  { flush: "post" },
);

watch(
  () => props.open,
  (open) => {
    if (!open) return;
    scrollToBottom();
  },
  { flush: "post" },
);

function close() {
  // 独立窗口模式下"关闭"语义是关掉整个窗口
  if (props.standalone) {
    if (isTauri) {
      void import("@tauri-apps/api/window").then(({ getCurrentWindow }) =>
        getCurrentWindow().close(),
      )
    } else {
      window.close()
    }
    return
  }
  emit("update:open", false)
}

/** 弹出到独立窗口（复用当前 ssid 的 sidecar 进程）。
 *  "移动"语义：弹出后收起本面板；历史经 localStorage 移交，此后两个窗口
 *  都监听同一 sidecar 事件流，后续输出双端同步。
 *  流式输出/等待确认时先弹确认框：移交是快照，附着前产生的输出行不会进新窗口。 */
function openInStandaloneWindow() {
  if (!currentSsid.value) return;
  if (isTyping.value || isApprovalActive.value) {
    showPopupConfirmDialog.value = true;
    return;
  }
  doPopout();
}

function doPopout() {
  if (!currentSsid.value) return;
  void openAiInNewWindow({
    ssid: currentSsid.value,
    title: props.hostName ?? undefined,
    history: messages.value,
  });
  emit("update:open", false);
}

function confirmPopout() {
  showPopupConfirmDialog.value = false;
  doPopout();
}

function cancelPopout() {
  showPopupConfirmDialog.value = false;
}

// ── Sidecar ──

let unlistenApiMessage: UnlistenFn | null = null;

/** 取裸 token（不含 "Bearer " 前缀）；apiStore 未就绪时主动 fetch 一次 */
async function getToken(): Promise<string> {
  if (apiStore.info?.token) return apiStore.info.token;
  try {
    const info = await getApiInfo();
    return info.token;
  } catch {
    return "";
  }
}

/** 取本机 axum API 监听地址（形如 127.0.0.1:53421）；apiStore 未就绪时主动 fetch 一次 */
async function getApiAddr(): Promise<string> {
  if (apiStore.info?.addr) return apiStore.info.addr;
  try {
    const info = await getApiInfo();
    return info.addr;
  } catch {
    return "";
  }
}

/**
 * 确保指定 ssid 的 sidecar 已启动并准备好接收消息（懒启动）。
 * - 已存在且 PID 有效 → 直接返回（保持现有会话历史）
 * - 不存在 → spawn 新进程并 push 欢迎消息
 *
 * 只在真正要发消息 / 新对话时调用，切 tab、打开面板都不再预启进程，
 * 避免浏览过多个终端后每个 tab 都常驻一个 sidecar 实例。
 */
async function ensureSidecarFor(ssid: string) {
  if (!ssid) return;

  const existing = aiStore.sessions[ssid];
  if (existing && existing.sidecarPid !== null) {
    return;
  }

  // 占位 session，避免并发 spawn
  aiStore.ensure(ssid);

  // 已有同 ssid 的 sidecar 在跑（如弹出的独立窗口）：只附着监听，不重启进程，
  // 否则 spawn_sidecar 会 kill 掉别的窗口正在使用的进程
  const attachedPid = await aiStore.attachFor(ssid, (line) =>
    handleSidecarOutput(ssid, line),
  );
  if (attachedPid !== null) return;

  const workspace = isTauri
    ? await (async () => {
        const { invoke } = await import("@tauri-apps/api/core");
        return invoke<string>("get_ai_dir");
      })()
    : (await request<{ path: string }>("/api/ai/dir"))?.path ?? "";
  const token = await getToken();
  const addr = await getApiAddr();

  const pid = await aiStore.spawnFor(
    ssid,
    { workspace, token, addr, sidecarType: activeSidecarType.value },
    (line) => handleSidecarOutput(ssid, line),
  );

  if (pid !== null) {
    aiStore.pushMessage(ssid, {
      role: "assistant",
      content: t("ai.welcome", { name: ASSISTANT_NAME.value }),
      time: nowStr(),
    });
    scrollToBottom();
  }
}

/**
 * 独立窗口启动时取回弹出方移交的对话历史（读后即删）。
 * 必须在 ensureSidecarFor 之前执行，保证历史先于新输出渲染。
 */
function restoreHandoverHistory() {
  if (!props.standalone || !currentSsid.value) return;
  const key = `ashell:ai-handover:${currentSsid.value}`;
  let raw: string | null = null;
  try {
    raw = localStorage.getItem(key);
    if (raw) localStorage.removeItem(key);
  } catch {
    return;
  }
  if (!raw) return;
  try {
    const parsed = JSON.parse(raw) as { messages?: ChatMessage[] };
    if (Array.isArray(parsed.messages) && parsed.messages.length > 0) {
      aiStore.hydrate(currentSsid.value, parsed.messages);
      scrollToBottom();
    }
  } catch {
    // 历史损坏时降级为空白会话
  }
}

function handleSidecarOutput(ssid: string, line: string) {
  if (line.startsWith("[END_OF_RESPONSE]")) {
    // 流式气泡的收尾由 endStreamingTurn 统一处理（打字机未追平时延迟关闭）
    aiStore.endStreamingTurn(ssid);
    aiStore.finalizeProcess(ssid);
    aiStore.patch(ssid, { isTyping: false, isApprovalActive: false });
    return;
  }

  if (line.startsWith("[SESSION_STOP]")) {
    const aiMsg = line.substring("[SESSION_STOP]".length).trim();
    aiStore.endStreamingTurn(ssid);
    aiStore.finalizeProcess(ssid);
    aiStore.patch(ssid, {
      isTyping: false,
      isSessionActive: false,
      isApprovalActive: false,
    });
    if (aiMsg) {
      aiStore.pushMessage(ssid, {
        role: "assistant",
        content: aiMsg,
        time: nowStr(),
      });
    }
    return;
  }

  if (line.startsWith("[STOPPED]")) {
    aiStore.endStreamingTurn(ssid);
    aiStore.finalizeProcess(ssid);
    aiStore.patch(ssid, { isTyping: false, isApprovalActive: false });
    pushAssistantMessage(ssid, t("ai.stopped"));
    return;
  }

  if (line.startsWith("[SYSTEM_API_RETRY]")) {
    const msg = parseFrame(line.substring("[SYSTEM_API_RETRY]".length));
    if (!msg) return;
    const content = `**[error]** ${escapeHtml(String(msg.payload ?? ""))}`;
    aiStore.finalizeProcess(ssid);
    pushAssistantMessage(ssid, content);
    return;
  }

  if (line.startsWith("[AI_USAGE]")) {
    const msg = parseFrame<{ type: string; payload: AiUsageStats }>(
      line.substring("[AI_USAGE]".length),
    );
    if (!msg) return;
    aiStore.attachUsage(ssid, msg.payload);
    return;
  }

  if (line.startsWith("[AI_COMPACT]")) {
    const msg = parseFrame(line.substring("[AI_COMPACT]".length));
    if (!msg) return;
    const { trigger, tokensBefore, tokensAfter, summary } = msg.payload as AiCompactInfo;
    // 压缩后旧占用值失效，清空待下轮 [AI_USAGE] 刷新
    aiStore.patch(ssid, { contextUsage: null });
    const detail =
      tokensAfter != null
        ? ` ${formatTokenCount(tokensBefore)} → ${formatTokenCount(tokensAfter)}`
        : ` ${formatTokenCount(tokensBefore)}`;
    // 摘要正文以引用块并入消息正文：聊天可折叠查看，归档/导出也随之完整
    const summaryText = summary?.trim()
      ? `\n\n> **${t("ai.compactSummaryTitle")}**\n>\n> ${summary.trim().replaceAll("\n", "\n> ")}`
      : "";
    pushAssistantMessage(
      ssid,
      `${t("ai.compacted", { trigger: trigger === "auto" ? t("ai.compactAuto") : t("ai.compactManual") })}${detail}${summaryText}`,
    );
    return;
  }

  if (line.startsWith("[AI_USER_MSG]")) {
    // 微信远程答复注入（[AI_USER_MSG] 由 Rust 侧 weixin 模块合成）：渲染为带来源标记的用户气泡
    try {
      const msg = JSON.parse(line.substring("[AI_USER_MSG]".length));
      aiStore.pushMessage(ssid, {
        role: "user",
        content: String(msg.payload?.text ?? ""),
        time: nowStr(),
        source: msg.payload?.source ? String(msg.payload.source) : undefined,
      });
      scrollToBottom();
    } catch {
      // 格式异常的合成事件忽略
    }
    return;
  }

  if (line.startsWith("[AI_TEXT_START]")) {
    // 流式分段开始：关旧泡、开新空泡（后续 DELTA 进打字机缓冲）
    aiStore.finalizeProcess(ssid);
    aiStore.startStreamingBubble(ssid, "text", nowStr());
    return;
  }

  if (line.startsWith("[AI_THINKING_START]")) {
    aiStore.finalizeProcess(ssid);
    aiStore.startStreamingBubble(ssid, "thinking", nowStr());
    return;
  }

  if (line.startsWith("[AIMSG_DELTA]")) {
    // 流式增量：累积到当前 text 流式气泡（无气泡时隐式新建）
    const msg = parseFrame<{ type: string; payload?: { text?: unknown } }>(
      line.substring("[AIMSG_DELTA]".length),
    );
    if (!msg) return;
    aiStore.finalizeProcess(ssid);
    aiStore.appendStreamingMessage(ssid, "text", String(msg.payload?.text ?? ""), nowStr());
    return;
  }

  if (line.startsWith("[AI_THINKING_DELTA]")) {
    const msg = parseFrame<{ type: string; payload?: { text?: unknown } }>(
      line.substring("[AI_THINKING_DELTA]".length),
    );
    if (!msg) return;
    aiStore.finalizeProcess(ssid);
    aiStore.appendStreamingMessage(ssid, "thinking", String(msg.payload?.text ?? ""), nowStr());
    return;
  }

  if (line.startsWith("[AIMSG]")) {
    const msg = parseFrame(line.substring("[AIMSG]".length));
    if (!msg) return;
    aiStore.finalizeProcess(ssid);
    // 分段 FINAL（块结束的权威全文）：路由到 text 段续写/修复后收尾；
    // 无对应段（block 模式）按普通消息入列
    if (aiStore.finalizeStreamingSegment(ssid, "text", String(msg.payload ?? "")) === "push") {
      pushAssistantMessage(ssid, String(msg.payload ?? ""));
    }
    return;
  }

  if (line.startsWith("[AI_THINKING]")) {
    const msg = parseFrame(line.substring("[AI_THINKING]".length));
    if (!msg) return;
    aiStore.finalizeProcess(ssid);
    if (aiStore.finalizeStreamingSegment(ssid, "thinking", String(msg.payload ?? "")) === "push") {
      pushAssistantMessage(ssid, String(msg.payload ?? ""), true);
    }
    return;
  }

  if (line.startsWith("[AITOOL]")) {
    const aiToolMsg = parseFrame<{
      type: string;
      payload: { name?: unknown; command?: unknown; description?: unknown };
      toolCallId?: unknown;
    }>(line.substring("[AITOOL]".length));
    if (!aiToolMsg) return;
    const tool = aiToolMsg.payload;
    const command = tool.command !== undefined && tool.command !== null ? String(tool.command) : undefined;
    const argsJson = command ? undefined : tool.description ? String(tool.description) : undefined;

    // content 保留干净的结构化 markdown（导出/复制兼容）；新界面行标签与展开体
    // 使用 command/argsJson 结构化字段，不再把参数 JSON 混进展示文本
    let content = "";
    if (command) {
      content = `> Tool Call **[${tool.name}]**\n**Command:**\n\`\`\`\n${command}\n\`\`\`\n`;
    } else if (argsJson) {
      content = `> Tool Call **[${tool.name}]**\n\`\`\`json\n${argsJson}\n\`\`\`\n`;
    } else {
      content = `> Tool Call **[${tool.name}]**\n`;
    }

    const step: ProcessStep = {
      type: "tool_call",
      content,
      toolName: String(tool.name ?? ""),
      command,
      argsJson,
      toolCallId: aiToolMsg.toolCallId != null ? String(aiToolMsg.toolCallId) : undefined,
      time: nowStr(),
    };
    aiStore.appendProcessStep(ssid, step);
    return;
  }

  if (line.startsWith("[TOOL_RET]")) {
    const msg = parseFrame<{
      type: string;
      payload: unknown;
      toolCallId?: unknown;
      isError?: unknown;
    }>(line.substring("[TOOL_RET]".length));
    if (!msg) return;
    const payload = msg.payload;
    // 输出原文直接使用（字符串），不再 JSON.stringify 转义成单行垃圾
    let output = "";
    let content = "";
    for (const item of normalizeToolRetItems(payload)) {
      output += item.text + "\n";
      content += `**[${item.type}]**\n\`\`\`\n${item.text}\n\`\`\`\n\n`;
    }
    const step: ProcessStep = {
      type: "tool_ret",
      content,
      output: output.trimEnd(),
      toolCallId: msg.toolCallId != null ? String(msg.toolCallId) : undefined,
      isError: msg.isError === true,
      time: nowStr(),
    };
    aiStore.appendProcessStep(ssid, step);
    return;
  }

  if (line.startsWith("[TOOL_CONFIRM]")) {
    const msg = parseFrame<{
      type: string;
      payload: { question?: unknown; options?: Record<string, unknown> };
    }>(line.substring("[TOOL_CONFIRM]".length));
    if (!msg) return;
    const obj = msg.payload;
    const question = String(obj.question ?? "");

    // 结构化审批载荷：卡片渲染 + 回答后回写状态；content 保留原 markdown 兼容复制/导出
    const approval: MessageApproval = {
      question,
      status: "pending",
    };

    let content = "";
    if (obj.options) {
      content += `**Action:**\n\n`;
      for (const [key, value] of Object.entries(obj.options)) {
        if (key === "command") {
          approval.command = String(value);
          content += `\`\`\`\n${value}\n\`\`\`\n`;
        } else if (key === "risk_reason") {
          approval.riskReason = String(value);
          content += `> ⚠️ ${value}\n\n`;
        } else {
          content += `- **${key}:** ${value}\n`;
        }
      }
    }
    content += `\n**${question.trim()}**`;

    aiStore.finalizeProcess(ssid);
    aiStore.patch(ssid, { isApprovalActive: true });
    pushAssistantMessage(ssid, content, false, approval);
    return;
  }

  if (line.startsWith("[AI_ASKUSERQUESTION]")) {
    const msg = parseFrame<{
      type: string;
      payload: { title?: unknown; items?: unknown; tips?: unknown; multiSelect?: unknown };
    }>(line.substring("[AI_ASKUSERQUESTION]".length));
    if (!msg) return;
    const payload = msg.payload;

    const items = Array.isArray(payload.items) ? payload.items : [];
    const content = `**${String(payload.title ?? "")}**\n\n${items.join("\n")}\n\n${String(payload.tips ?? "")}`;
    aiStore.finalizeProcess(ssid);
    // 等待用户自由回答/点选：解除打字态让输入框可用
    aiStore.patch(ssid, { isTyping: false });
    pushAssistantMessage(ssid, content, false, undefined, {
      title: String(payload.title ?? ""),
      items: items.map(String),
      tips: payload.tips != null ? String(payload.tips) : undefined,
      multiSelect: payload.multiSelect === true,
    });
    return;
  }
}

/** 协议帧 JSON 解析：坏帧只丢弃当帧并告警，不让异常中断会话事件流 */
function parseFrame<T = { type: string; payload: unknown }>(raw: string): T | null {
  try {
    return JSON.parse(raw) as T;
  } catch {
    console.warn("[AI] bad protocol frame:", raw.slice(0, 120));
    return null;
  }
}

/** [TOOL_RET] 负载归一化为 [{type, text}]：
 *  - pi / 新 claude 二进制：[{type, content: string}]（content 即文本）
 *  - 旧 claude 二进制：原始 SDK tool_result 块 {type:"tool_result", content:[{type,text}]}
 *    （嵌套形态，直接渲染会走 JSON.stringify 兜底显示成 JSON） */
function normalizeToolRetItems(payload: unknown): Array<{ type: string; text: string }> {
  const out: Array<{ type: string; text: string }> = [];
  for (const item of (Array.isArray(payload) ? payload : []) as Array<Record<string, unknown>>) {
    if (item?.type === "tool_result" && Array.isArray(item.content)) {
      for (const c of item.content as Array<Record<string, unknown>>) {
        out.push({
          type: String(c?.type ?? "text"),
          text:
            typeof c?.text === "string"
              ? c.text
              : typeof c?.content === "string"
                ? c.content
                : "",
        });
      }
      continue;
    }
    out.push({
      type: String(item?.type ?? "text"),
      text:
        typeof item?.content === "string"
          ? item.content
          : typeof item?.text === "string"
            ? item.text
            : "",
    });
  }
  return out;
}

function pushAssistantMessage(
  ssid: string,
  content: string,
  thinking = false,
  approval?: MessageApproval,
  askUser?: MessageAskUser,
) {
  aiStore.pushMessage(ssid, {
    role: "assistant",
    content,
    time: nowStr(),
    thinking,
    approval,
    askUser,
  });
}

/** 取 store 里的实时消息：快速连点时模板闭包里的 m 可能是上一轮渲染的快照 */
function liveAskUser(m: ChatMessage): MessageAskUser | undefined {
  const session = aiStore.sessions[currentSsid.value];
  return session?.messages.find((x) => x.id === m.id)?.askUser;
}

/**
 * 选择题卡片公共应答：标记已答、恢复打字态、答案写入 stdin。
 * 单选为序号字符串，多选为逗号分隔序号（sidecar askUser 统一解析为 label 列表）。
 */
async function sendAskAnswer(m: ChatMessage, answer: string) {
  const ssid = currentSsid.value;
  if (!ssid) return;
  const session = aiStore.sessions[ssid];
  if (!session || session.sidecarPid === null) return;
  const ask = liveAskUser(m);
  if (isTyping.value || !ask || ask.answered != null) return;

  aiStore.updateMessage(ssid, m.id, {
    askUser: { ...ask, answered: answer, pending: undefined },
  });
  aiStore.patch(ssid, { isTyping: true });
  await aiStore.writeTo(ssid, answer + "\n");
  scrollToBottom();
}

/** 单选题：点击选项立即应答（防误触历史卡片：已答/流式中不生效） */
async function answerAskUser(m: ChatMessage, index: number) {
  const ask = liveAskUser(m);
  if (isTyping.value || !ask || ask.answered != null) return;
  if (index < 0 || index >= ask.items.length) return;
  await sendAskAnswer(m, String(index + 1));
}

/** 多选题：勾选/取消一项（暂存到消息上，随会话状态走）。
 *  以 store 实时状态为基准合并，快速连点不丢更新 */
function toggleAskMulti(m: ChatMessage, index: number) {
  const ask = liveAskUser(m);
  if (isTyping.value || !ask || ask.answered != null) return;
  if (index < 0 || index >= ask.items.length) return;
  const ssid = currentSsid.value;
  if (!ssid) return;
  const pending = ask.pending ?? [];
  const next = pending.includes(index + 1)
    ? pending.filter((n) => n !== index + 1)
    : [...pending, index + 1];
  aiStore.updateMessage(ssid, m.id, {
    askUser: { ...ask, pending: next },
  });
}

/** 多选题：按序号升序逗号连接提交 */
async function submitAskMulti(m: ChatMessage) {
  const ask = liveAskUser(m);
  if (isTyping.value || !ask || ask.answered != null) return;
  const pending = ask.pending ?? [];
  if (pending.length === 0) return;
  await sendAskAnswer(m, [...pending].sort((a, b) => a - b).join(","));
}

/** 选项是否呈勾选态：已提交按答复回显，未提交多选看暂存勾选 */
function isAskChosen(m: ChatMessage, index: number): boolean {
  const a = m.askUser;
  if (!a) return false;
  if (a.answered != null) {
    return a.answered.split(",").some((s) => parseInt(s.trim(), 10) === index + 1);
  }
  if (a.multiSelect) return (a.pending ?? []).includes(index + 1);
  return false;
}

function onAskOptionClick(m: ChatMessage, index: number) {
  if (m.askUser?.multiSelect) toggleAskMulti(m, index);
  else void answerAskUser(m, index);
}

/** 兼容旧的 defineExpose 接口：向当前 ssid 推送一条 assistant 消息 */
function callStreamingApi(content: string) {
  const ssid = currentSsid.value;
  if (!ssid) return;
  pushAssistantMessage(ssid, content);
}

/**
 * 外部调用：向当前 ssid 的 AI 会话发送一条用户消息。
 * 确保 sidecar 已启动，推送 user message 并写入 stdin。
 */
async function sendText(text: string) {
  const ssid = currentSsid.value;
  if (!ssid || !text.trim()) return;
  if (configIssues.value.length > 0) return;
  await ensureSidecarFor(ssid);
  const session = aiStore.sessions[ssid];
  if (!session || session.sidecarPid === null) return;
  if (session.isTyping) return;

  aiStore.pushMessage(ssid, {
    role: "user",
    content: text,
    time: nowStr(),
  });
  aiStore.patch(ssid, { isTyping: true });

  const formattedContent = JSON.stringify(text).trim().slice(1, -1);
  await aiStore.writeTo(ssid, formattedContent + "\n");
  scrollToBottom();
}

async function sendMessage() {
  const content = input.value.trim();
  const ssid = currentSsid.value;
  if (!content || isTyping.value || !ssid) return;
  // 审批等待中自由文本会污染 sidecar 的 y/n 答复流：只允许卡片按钮 / y·n 快捷键应答
  if (isApprovalActive.value) return;
  if (configIssues.value.length > 0) {
    attentionSetup();
    return;
  }

  // 先入列并展示打字动画：会话懒创建耗时（首建 ~百 ms 级）不再表现为无反馈卡顿
  aiStore.pushMessage(ssid, {
    role: "user",
    content,
    time: nowStr(),
  });
  aiStore.patch(ssid, { isTyping: true });
  scrollToBottom();

  // 懒兜底：面板打开时已预建会话（见下方 watch），这里通常直接命中；
  // 未预建（如外部路径首发）才真正等待创建
  await ensureSidecarFor(ssid);
  const session = aiStore.sessions[ssid];
  if (!session || session.sidecarPid === null) {
    aiStore.patch(ssid, { isTyping: false });
    pushAssistantMessage(ssid, t("ai.startFailed"));
    return;
  }

  input.value = "";
  const formattedContent = JSON.stringify(content).trim().slice(1, -1);
  await aiStore.writeTo(ssid, formattedContent + "\n");
  scrollToBottom();
}

/**
 * 发送快捷键偏好：enter（默认）/ ctrlEnter，localStorage 持久化。
 * ctrlEnter 模式下 Enter 换行，避免输入法选词误触发送。
 */
type SendKeyMode = "enter" | "ctrlEnter";
const SEND_KEY_KEY = "ashell:ai-send-key";
const sendKeyMode = ref<SendKeyMode>(
  localStorage.getItem(SEND_KEY_KEY) === "ctrlEnter" ? "ctrlEnter" : "enter",
);

function setSendKeyMode(mode: SendKeyMode) {
  sendKeyMode.value = mode;
  try {
    localStorage.setItem(SEND_KEY_KEY, mode);
  } catch {
    // ignore
  }
}

const inputPlaceholder = computed(() => {
  // 等待回复期间输入框保持可用（可预输入下一条），placeholder 提示状态
  if (isTyping.value) return t("ai.inputPlaceholderBusy");
  return sendKeyMode.value === "enter"
    ? t("ai.inputPlaceholder")
    : t("ai.inputPlaceholderCtrl");
});

function handleKeyPress(event: KeyboardEvent) {
  // 输入法组合中的回车（选词/确认候选）不触发发送，避免字没打完就误发
  if (event.isComposing || event.keyCode === 229) return;
  if (event.key !== "Enter") return;
  const send =
    sendKeyMode.value === "enter"
      ? !event.shiftKey && !event.ctrlKey && !event.metaKey
      : event.ctrlKey && !event.shiftKey;
  if (send) {
    event.preventDefault();
    sendMessage();
  }
}

async function handleStopSession() {
  const ssid = currentSsid.value;
  if (!ssid) return;
  const session = aiStore.sessions[ssid];
  if (!session || session.sidecarPid === null) return;

  await aiStore.writeTo(ssid, "__STOP__\n");
  // 手动中断立即定格为已收到的全文（sidecar 稍后补发的 [STOPPED] 会再走一次无害清理）
  aiStore.endStreamingTurn(ssid, true);
  aiStore.patch(ssid, { isTyping: false, isApprovalActive: false });
}

/**
 * 回答审批：把对应卡片置为已允许/已拒绝，并把 y/n 写入 sidecar stdin。
 * 只有会话处于审批等待且该卡片仍为 pending 时才生效（防误触历史卡片）。
 */
async function answerApproval(m: ChatMessage, yes: boolean) {
  const ssid = currentSsid.value;
  if (!ssid) return;
  const session = aiStore.sessions[ssid];
  if (!session || session.sidecarPid === null) return;
  if (!isApprovalActive.value || m.approval?.status !== "pending") return;

  const answer = yes ? "y" : "n";
  aiStore.pushMessage(ssid, {
    role: "user",
    content: answer,
    time: nowStr(),
  });
  aiStore.updateMessage(ssid, m.id, {
    approval: { ...m.approval, status: yes ? "allowed" : "denied" },
  });
  await aiStore.writeTo(ssid, answer + "\n");
  aiStore.patch(ssid, { isTyping: true, isApprovalActive: false });
  scrollToBottom();
}

function handleApprovalYes(m: ChatMessage) {
  void answerApproval(m, true);
}

function handleApprovalNo(m: ChatMessage) {
  void answerApproval(m, false);
}

/** 审批等待期间的 y/n 键盘快捷键（输入框聚焦时不劫持） */
function onApprovalKeydown(e: KeyboardEvent) {
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const target = e.target as HTMLElement | null;
  if (
    target &&
    (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.isContentEditable)
  ) {
    return;
  }
  const key = e.key.toLowerCase();
  if (key !== "y" && key !== "n") return;
  e.preventDefault();
  const pending = messages.value.find((m) => m.approval?.status === "pending");
  if (pending) void answerApproval(pending, key === "y");
}

watch(isApprovalActive, (active) => {
  if (active) {
    window.addEventListener("keydown", onApprovalKeydown);
  } else {
    window.removeEventListener("keydown", onApprovalKeydown);
  }
});

function handleNewChat() {
  if (messages.value.length === 0) return;
  showConfirmDialog.value = true;
}

// ── 重新生成 ──
//
// sidecar 协议（stdin 行 = 用户消息 + __STOP__/__QUIT__）没有"重试上一轮"或
// 历史注入能力，前端无法安全地截断重答（会与 sidecar 自持的上下文失同步）。
// 因此语义为：保留历史，把最后一条真实用户提问原样重发一遍，让模型重新作答。

/** 噪声消息：空内容或裸 y/n 审批答复，不算真实发言 */
function isNoiseMsg(m: ChatMessage) {
  const c = m.content.trim();
  return !c || c === "y" || c === "n";
}

function realMessages() {
  return messages.value.filter((m) => !m.isProcess && !isNoiseMsg(m));
}

const canRegenerate = computed(() => {
  if (isTyping.value || isApprovalActive.value) return false;
  if (currentSession.value?.sidecarPid === null || currentSession.value?.sidecarPid === undefined)
    return false;
  const msgs = realMessages();
  if (msgs.length < 2) return false;
  return msgs[msgs.length - 1]?.role === "assistant";
});

/** 重新生成的目标消息 id：末条 assistant 正文（仅 canRegenerate 时非空），用于把按钮挂在对应气泡上 */
const regenTargetId = computed(() => {
  if (!canRegenerate.value) return null;
  const msgs = realMessages();
  const last = msgs[msgs.length - 1];
  return last?.role === "assistant" ? last.id : null;
});

async function handleRegenerate() {
  if (!canRegenerate.value) return;
  const ssid = currentSsid.value;
  if (!ssid) return;
  const session = aiStore.sessions[ssid];
  if (!session || session.sidecarPid === null) return;
  const lastUser = [...session.messages]
    .reverse()
    .find((m) => {
      const c = m.content.trim();
      return m.role === "user" && c && c !== "y" && c !== "n";
    });
  if (!lastUser) return;
  aiStore.pushMessage(ssid, {
    role: "user",
    content: lastUser.content,
    time: nowStr(),
  });
  aiStore.patch(ssid, { isTyping: true });
  const formattedContent = JSON.stringify(lastUser.content).trim().slice(1, -1);
  await aiStore.writeTo(ssid, formattedContent + "\n");
  scrollToBottom();
}

// ── 会话导出/导入 ──

/** 会话导出文件的识别标记与版本（导入/粘贴时据此校验） */
const SESSION_EXPORT_APP = "ashell-ai-session";
const SESSION_EXPORT_VERSION = 1;

interface SessionExportFile {
  app: string;
  version: number;
  exportedAt: string;
  /** 归档时附带的主机名（历史会话列表展示用） */
  host?: string;
  /** 归档时附带的终端会话 ssid（历史会话列表展示用） */
  ssid?: string;
  messages: ChatMessage[];
}

function exportStem(): string {
  const ts = new Date().toISOString().replace(/[:.]/g, "").slice(0, -1);
  return `ashell-ai-session-${ts}`;
}

/** 导出为 Markdown：user/assistant 正文分节，思考/工具过程折叠为 details 块 */
function buildSessionMarkdown(msgs: ChatMessage[]): string {
  const parts: string[] = [];
  parts.push(`# ${t("ai.mdTitle")}`);
  parts.push("");
  parts.push(`- ${t("ai.mdExportedAt")}: ${new Date().toLocaleString()}`);
  parts.push(`- ${t("ai.mdCount")}: ${msgs.length}`);
  for (const m of msgs) {
    parts.push("", "---", "");
    if (m.isProcess && m.processSteps?.length) {
      parts.push("<details>");
      parts.push(`<summary>${t("ai.mdProcess")}</summary>`);
      parts.push("");
      for (const step of m.processSteps) {
        const head = step.command ?? step.argsJson ?? "";
        parts.push(`- **${step.toolName ?? ""}**${head ? ` \`${head}\`` : ""}`.trimEnd());
        if (step.output) parts.push("", "```", step.output, "```");
      }
      parts.push("", "</details>");
      continue;
    }
    if (m.thinking) {
      parts.push("<details>");
      parts.push(`<summary>${t("ai.thinking")}</summary>`);
      parts.push("", m.content || "", "", "</details>");
      continue;
    }
    const who = m.role === "user" ? t("ai.mdUser") : t("ai.mdAi");
    parts.push(`## ${who} · ${m.time}`);
    parts.push("");
    if (m.content) parts.push(m.content);
    else if (m.approval?.command) parts.push("```", m.approval.command, "```");
    else if (m.askUser?.title) parts.push(m.askUser.title);
  }
  parts.push("");
  return parts.join("\n");
}

function buildSessionJson(msgs: ChatMessage[], host?: string, ssid?: string): string {
  const payload: SessionExportFile = {
    app: SESSION_EXPORT_APP,
    version: SESSION_EXPORT_VERSION,
    exportedAt: new Date().toISOString(),
    ...(host ? { host } : {}),
    ...(ssid ? { ssid } : {}),
    messages: msgs,
  };
  return JSON.stringify(payload, null, 2);
}

/** 导出当前会话（头部按钮/独立窗口共用）。format: md=阅读分享 json=无损备份 */
async function exportSession(format: "md" | "json") {
  const ssid = currentSsid.value;
  if (!ssid) return;
  const msgs = messages.value;
  if (msgs.length === 0) {
    message.warning(t("ai.exportEmpty"));
    return;
  }
  const isMd = format === "md";
  const content = isMd ? buildSessionMarkdown(msgs) : buildSessionJson(msgs);
  const saved = await saveTextFile(
    `${exportStem()}.${isMd ? "md" : "json"}`,
    content,
    [isMd ? "md" : "json"],
  );
  if (saved) message.success(t("ai.exportSuccess", { path: saved }));
}

/** 解析会话导出内容，格式不符返回 null */
function parseSessionExport(text: string): ChatMessage[] | null {
  try {
    const obj = JSON.parse(text) as Partial<SessionExportFile>;
    if (obj?.app !== SESSION_EXPORT_APP || !Array.isArray(obj.messages)) return null;
    return obj.messages.filter(
      (m): m is ChatMessage =>
        !!m &&
        typeof m === "object" &&
        typeof m.content === "string" &&
        (m.role === "user" || m.role === "assistant"),
    );
  } catch {
    return null;
  }
}

const showImportConfirm = ref(false);
/** 导入确认框：是否同时把历史写入 sidecar 纳入模型上下文（伪用户消息灌注） */
const importWithContext = ref(false);
let pendingImport: ChatMessage[] | null = null;
const pendingImportCount = computed(() => pendingImport?.length ?? 0);

function requestImport(parsed: ChatMessage[]) {
  if (parsed.length === 0) return;
  pendingImport = parsed;
  importWithContext.value = false;
  showImportConfirm.value = true;
}

function cancelImport() {
  showImportConfirm.value = false;
  pendingImport = null;
}

function confirmImport() {
  const ssid = currentSsid.value;
  showImportConfirm.value = false;
  if (!ssid || !pendingImport) {
    pendingImport = null;
    return;
  }
  const msgs = pendingImport;
  const withContext = importWithContext.value;
  pendingImport = null;
  importWithContext.value = false;
  const count = aiStore.importMessages(ssid, msgs);
  message.success(t("ai.importSuccess", { count }));
  if (withContext) void pushHistoryFile(ssid, msgs);
  scrollToBottom();
}

/**
 * 勾选"纳入 AI 上下文"后的注入链路：历史落盘为文件（write_import_history）
 * → 发 [AI_IMPORT_HISTORY] 帧 → sidecar 读取注入引擎上下文（pi 静默入会话 /
 * claude 下轮由模型 Read）→ 前端仅显示一个文件 chip，不再产生超长伪消息。
 */
async function pushHistoryFile(ssid: string, msgs: ChatMessage[]) {
  const session = aiStore.get(ssid);
  if (!session || session.sidecarPid == null) {
    message.info(t("ai.importContextUnavailable"));
    return;
  }
  const payload = JSON.stringify({
    app: SESSION_EXPORT_APP,
    version: SESSION_EXPORT_VERSION,
    exportedAt: new Date().toISOString(),
    messages: msgs,
  });
  const path = await writeImportHistory(ssid, payload);
  if (!path) {
    // Web 端无落盘能力：仅回看
    message.info(t("ai.importContextUnavailable"));
    return;
  }
  const name = path.split(/[\\/]/).pop() ?? "import.json";
  aiStore.pushMessage(ssid, {
    role: "user",
    content: "",
    time: nowStr(),
    importFile: name,
  });
  await aiStore.writeTo(
    ssid,
    `[AI_IMPORT_HISTORY]${JSON.stringify({
      type: "import_history",
      payload: { path, name, count: msgs.length },
    })}\n`,
  );
  message.success(t("ai.importContextDone"));
  scrollToBottom();
}

/** 从文件选择对话框导入（composer + 号菜单） */
async function importFromPicker() {
  const content = await openTextFile();
  if (content == null) return;
  const parsed = parseSessionExport(content);
  if (!parsed) {
    message.error(t("ai.importInvalid"));
    return;
  }
  requestImport(parsed);
}

/**
 * 输入框粘贴会话文件：webview paste 携带文件（浏览器/部分平台）时直接解析导入；
 * macOS WKWebView 不把 Finder 复制的文件暴露给 paste 事件，转由 Rust 读 NSPasteboard 兜底。
 * 普通文本粘贴不受影响。
 */
function handleComposerPaste(e: ClipboardEvent) {
  const dt = e.clipboardData;
  if (dt && dt.files.length > 0) {
    // 粘贴的是文件：文件无法作为文本插入输入框，拦截后尝试按会话文件解析
    e.preventDefault();
    void dt.files[0]!.text().then((text) => {
      const parsed = parseSessionExport(text);
      if (parsed) requestImport(parsed);
    });
    return;
  }
  void checkPasteboardImport();
}

/** 桌面端兜底：读系统剪贴板文件，为会话文件时弹确认导入（并撤销 webview 可能插入的路径文本） */
async function checkPasteboardImport() {
  if (!isTauri) return;
  const before = input.value;
  const content = await readPasteboardSessionFile();
  if (content == null) return;
  const parsed = parseSessionExport(content);
  if (!parsed) return;
  // Finder 复制文件后 webview 默认粘贴可能把文件路径插进输入框，导入场景下撤销
  input.value = before;
  requestImport(parsed);
}

const exportMenuOptions = computed(() => [
  { label: t("ai.exportMd"), key: "md" },
  { label: t("ai.exportJson"), key: "json" },
]);
function onExportSelect(key: string) {
  void exportSession(key === "md" ? "md" : "json");
}

const importMenuOptions = computed(() => [{ label: t("ai.importSession"), key: "import" }]);
function onImportMenuSelect() {
  void importFromPicker();
}

async function confirmNewChat() {
  showConfirmDialog.value = false;
  const ssid = currentSsid.value;
  if (!ssid) return;

  // kill 旧进程并清空对话
  await aiStore.killFor(ssid);

  // 重新 spawn（ensureSidecarFor 会推送欢迎消息）
  await ensureSidecarFor(ssid);
  // 新化身重置归档文件名：避免覆盖写掉本 ssid 当天的上一段对话
  archiveFileName.value = null;
}

function cancelNewChat() {
  showConfirmDialog.value = false;
}

// ── 会话历史自动归档 ──

/** 当前会话化身的归档文件名（null = 本化身尚未归档；新对话/切换会话时重置） */
const archiveFileName = ref<string | null>(null);

watch(currentSsid, () => {
  archiveFileName.value = null;
});

/**
 * 轮末自动归档：消息快照覆盖写入 ~/.ashell/ai/sessions/。
 * 同一次会话化身（自新对话/切换 ssid 起）固定一个文件名，每轮覆盖为最新状态；
 * 失败静默，不影响对话主流程。
 */
async function persistSessionSnapshot(ssid: string) {
  try {
    const msgs = aiStore.get(ssid)?.messages ?? [];
    if (msgs.length === 0) return;
    // 全是噪声（空/裸 y/n）的会话没有归档价值
    if (!msgs.some((m) => m.role === "user" && !isNoiseMsg(m))) return;
    if (!archiveFileName.value) {
      const safe = ssid.replace(/[^A-Za-z0-9_-]/g, "_");
      const ts = new Date()
        .toISOString()
        .replace(/[-:T]/g, "")
        .replace(/\..+$/, "");
      archiveFileName.value = `ashell-ai-session-${ts}-${safe}.json`;
    }
    await saveAiSession(
      archiveFileName.value,
      buildSessionJson(msgs, props.hostName ?? undefined, ssid),
    );
  } catch {
    // 归档失败静默
  }
}

// 归档时机：一轮彻底落定（流式段全部收尾 + 打字态退出）后归档一次。
// 不能挂在 END_OF_RESPONSE 瞬间——那时打字机动画可能尚未把最后一段正文
// 提交进 messages（收尾是延迟的），快照会丢最后一条 AI 消息。
// 该迁移同时覆盖 [STOPPED]/[SESSION_STOP] 等所有轮末路径。
watch(
  () => {
    const ssid = currentSsid.value;
    const s = ssid ? aiStore.sessions[ssid] : undefined;
    if (!s) return null;
    if (s.streamSegs.text || s.streamSegs.thinking) return "streaming";
    return s.isTyping ? "typing" : "idle";
  },
  (state, prev) => {
    if (state === "idle" && prev && prev !== "idle") {
      const ssid = currentSsid.value;
      if (ssid) void persistSessionSnapshot(ssid);
    }
  },
);

// ── 历史会话列表 ──

const showHistory = ref(false);
const historyList = ref<AiSessionMeta[]>([]);
const historyLoading = ref(false);
/** 拖动宽度上限：窗口宽度的 80%（max-width 只接受 px 数字，打开时换算） */
const historyMaxWidth = ref(1200);
/** 主机过滤：__current__=当前终端主机（默认），__all__=全部，其余为主机名 */
const historyHostFilter = ref("__current__");

/** 筛选选项：当前主机 + 归档里出现过的其他主机 + 全部 */
const historyHostOptions = computed(() => {
  const hosts = [...new Set(historyList.value.map((h) => h.host).filter(Boolean))];
  const current = props.hostName || "";
  const currentLabel = current || t("ai.title");
  return [
    { label: t("ai.historyFilterCurrent", { host: currentLabel }), value: "__current__" },
    ...hosts.filter((h) => h !== current).map((h) => ({ label: h, value: h })),
    { label: t("ai.historyFilterAll"), value: "__all__" },
  ];
});

/** 按主机过滤后的列表 */
const filteredHistoryList = computed(() => {
  if (historyHostFilter.value === "__all__") return historyList.value;
  if (historyHostFilter.value === "__current__") {
    return historyList.value.filter((h) => h.host === (props.hostName || ""));
  }
  return historyList.value.filter((h) => h.host === historyHostFilter.value);
});

async function openHistory() {
  historyMaxWidth.value = Math.max(320, Math.floor(window.innerWidth * 0.8));
  historyHostFilter.value = "__current__";
  showHistory.value = true;
  historyLoading.value = true;
  try {
    const list = await listAiSessions();
    historyList.value = Array.isArray(list) ? (list as AiSessionMeta[]) : [];
  } catch {
    historyList.value = [];
  } finally {
    historyLoading.value = false;
  }
}

const showPreview = ref(false);
const previewMeta = ref<AiSessionMeta | null>(null);
const previewMessages = ref<ChatMessage[]>([]);

/** 点开一条历史会话：读取并预览（只读回放），导入动作在预览框里确认 */
async function openHistoryItem(item: AiSessionMeta) {
  const content = await readAiSession(item.path);
  if (content == null) return;
  const parsed = parseSessionExport(content);
  if (!parsed) {
    message.error(t("ai.importInvalid"));
    return;
  }
  previewMeta.value = item;
  previewMessages.value = parsed;
  showPreview.value = true;
}

/** 预览框里的"导入"：关闭预览，走既有导入确认框（追加 / 可勾选纳入上下文） */
function importPreview() {
  showPreview.value = false;
  const msgs = previewMessages.value;
  previewMessages.value = [];
  if (msgs.length === 0) return;
  requestImport(msgs);
}

/** 历史条目删除：两步确认（与常用语清除同款交互），3 秒未确认自动复位 */
const historyConfirmPath = ref<string | null>(null);
let historyConfirmTimer: ReturnType<typeof setTimeout> | null = null;

function onDeleteHistoryClick(item: AiSessionMeta) {
  if (historyConfirmPath.value !== item.path) {
    historyConfirmPath.value = item.path;
    if (historyConfirmTimer) clearTimeout(historyConfirmTimer);
    historyConfirmTimer = setTimeout(() => {
      historyConfirmPath.value = null;
    }, 3000);
    return;
  }
  if (historyConfirmTimer) {
    clearTimeout(historyConfirmTimer);
    historyConfirmTimer = null;
  }
  historyConfirmPath.value = null;
  void (async () => {
    const ok = await deleteAiSession(item.path);
    if (!ok) return;
    historyList.value = historyList.value.filter((h) => h.path !== item.path);
    message.success(t("ai.historyDeleted"));
  })();
}

// ── External link handler ──

function onLinkClick(e: MouseEvent) {
  const target = e.target as HTMLElement;
  // 代码块复制按钮（v-html 渲染，只能事件委托）
  const copyBtn = target.closest("[data-copy-code]");
  if (copyBtn) {
    const code = copyBtn.closest(".code-block")?.querySelector("code");
    if (code?.textContent) void copyText(code.textContent);
    return;
  }
  const link = target.closest("a");
  if (link && link.href) {
    const href = link.href;
    const isExternal = !href.startsWith(window.location.origin);
    if (isExternal) {
      e.preventDefault();
      try {
        openExternal(href);
      } catch (err) {
        console.error(t("common.openLinkFailed"), err);
      }
    }
  }
}

// ── Lifecycle ──

onMounted(async () => {
  // 启动时加载供应商与引擎配置（共享 store）
  await aiConfig.load();

  restoreHandoverHistory();

  // api-message 仅桌面 Tauri 形态产生；Web 端无对应事件源
  if (isTauri) {
    unlistenApiMessage = await busListen<string>("api-message", (event) => {
      const ssid = currentSsid.value;
      if (!ssid) return;
      const session = aiStore.sessions[ssid];
      if (!session || session.sidecarPid === null) return;
      const msg = t("ai.notification", { msg: event });
      pushAssistantMessage(ssid, msg);
    });
  }

  phraseStore.load();
});

// 面板打开（或面板开着时切换 tab）即预建会话：daemon 已常驻、引擎模块已预加载，
// 创建成本约百毫秒级且发生在用户打字期间，发送时零等待。
// 没打开过面板的 tab 仍然零成本——懒启动的内存收益保留，只是把触发时机
// 从「发首条消息」提前到「明确打开 AI 面板」这一意图信号。
watch(
  () => [props.open, props.sid] as const,
  async ([open, sid]) => {
    if (!open || !sid) return;
    // 引擎配置不完整时不起进程：pi 会 create 失败、claude 会带着空 env
    // 起一个注定认证失败的会话；先让引导卡片接管，配置补齐由下方 watch 预建
    if (configIssues.value.length > 0) return;
    await ensureSidecarFor(sid);
  },
);

// 预检从"缺配置"变为"就绪"时补建会话：在引导卡片里就地修复后无需重开面板
watch(
  () => configIssues.value.length,
  async (now, before) => {
    if (now === 0 && before > 0 && props.open && currentSsid.value) {
      await ensureSidecarFor(currentSsid.value);
    }
  },
);

onBeforeUnmount(() => {
  if (unlistenApiMessage) {
    unlistenApiMessage();
    unlistenApiMessage = null;
  }
  window.removeEventListener("keydown", onApprovalKeydown);
  // 注意：不在这里 kill 各 ssid 的 sidecar；
  // sidecar 生命周期跟随对应的 SSH 终端会话，由 App.vue::onStatusChange 在
  // status 变为 closed/error 时统一回收。
});

// ── Quick phrases ──

async function toggleFavorite(content: string) {
  if (phraseStore.isFavorited(content)) {
    await phraseStore.removeByContent(content);
  } else {
    await phraseStore.add(content);
  }
}

function insertPhrase(content: string) {
  input.value = content;
}

const clearConfirming = ref(false);
let clearConfirmTimer: ReturnType<typeof setTimeout> | null = null;

async function handleClearAll() {
  if (!clearConfirming.value) {
    clearConfirming.value = true;
    clearConfirmTimer = setTimeout(() => {
      clearConfirming.value = false;
    }, 3000);
    return;
  }
  if (clearConfirmTimer) {
    clearTimeout(clearConfirmTimer);
    clearConfirmTimer = null;
  }
  clearConfirming.value = false;
  await phraseStore.clearAll();
}

defineExpose({
  callStreamingApi,
  sendText,
  /** 独立窗口标题栏的"重新开始"按钮经此触发确认框（面板头隐藏后入口在 chrome） */
  openRestartConfirm: handleNewChat,
  /** 独立窗口标题栏的导出按钮：md/json 两格式 */
  exportSessionMarkdown: () => exportSession("md"),
  exportSessionJson: () => exportSession("json"),
  /** 独立窗口标题栏的历史会话按钮 */
  openHistory,
  /** 测试钩子（dev harness 用）：向当前 ssid 注入一行 sidecar stdout 协议输出 */
  feedSidecarLine: (line: string) => {
    const ssid = currentSsid.value;
    if (ssid) handleSidecarOutput(ssid, line);
  },
});
</script>

<template>
  <!-- eslint-disable vue/no-v-html -- 本模板所有 v-html 均渲染经 DOMPurify 消毒的 Markdown -->
  <Teleport to="body">
    <aside
      class="ai-panel"
      :class="{ open: props.open, resizing: resizing, standalone: props.standalone, pinned: aiPinned }"
      :style="panelStyle"
      :aria-hidden="!props.open"
    >
      <div
        v-if="!props.standalone"
        class="resize-handle"
        title="Drag to resize"
        @pointerdown="onResizeStart"
      />

      <!-- 独立窗口模式下不渲染面板头：标题与重启按钮由 AiWindow 标题栏承担，
           关闭走系统窗口控制，避免双标题 -->
      <header v-if="!props.standalone" class="panel-header">
        <NSpace align="center" :size="10">
          <div class="ai-avatar">
            <NIcon :size="16"><RiSparklingLine /></NIcon>
          </div>
          <div>
            <div class="title">{{ t("ai.title") }}</div>
            <div class="subtitle">{{ activeEngineLabel }}</div>
          </div>
        </NSpace>
        <NSpace :size="4">
          <NButton
            quaternary
            circle
            size="small"
            :type="aiPinned ? 'primary' : 'default'"
            :title="aiPinned ? t('ai.unpin') : t('ai.pin')"
            @click="aiPinned = !aiPinned"
          >
            <template #icon>
              <NIcon>
                <component :is="aiPinned ? RiPushpinFill : RiPushpinLine" />
              </NIcon>
            </template>
          </NButton>
          <NButton
            quaternary
            circle
            size="small"
            :title="t('ai.restart')"
            @click="handleNewChat"
          >
            <template #icon>
              <NIcon><RiChatNewLine /></NIcon>
            </template>
          </NButton>
          <NDropdown
            trigger="click"
            placement="bottom-end"
            :options="exportMenuOptions"
            @select="onExportSelect"
          >
            <NButton
              quaternary
              circle
              size="small"
              :disabled="!currentSsid"
              :title="t('ai.exportSession')"
            >
              <template #icon>
                <NIcon><RiDownloadLine /></NIcon>
              </template>
            </NButton>
          </NDropdown>
          <NButton
            quaternary
            circle
            size="small"
            :disabled="!currentSsid"
            :title="t('ai.history')"
            @click="openHistory"
          >
            <template #icon>
              <NIcon><RiHistoryLine /></NIcon>
            </template>
          </NButton>
          <NButton
            v-if="!props.standalone"
            quaternary
            circle
            size="small"
            :disabled="!currentSsid"
            :title="t('ai.openInNewWindow')"
            @click="openInStandaloneWindow"
          >
            <template #icon>
              <NIcon><RiExternalLinkLine /></NIcon>
            </template>
          </NButton>
          <NButton quaternary circle size="small" :title="t('ai.close')" @click="close">
            <template #icon>
              <NIcon><RiCloseLine /></NIcon>
            </template>
          </NButton>
        </NSpace>
      </header>

      <div class="chat-wrap">
        <div ref="scrollAreaEl" class="chat-scroll-area">
          <NScrollbar class="chat-scroll" @scroll="onChatScroll">
            <div class="chat-list" @click="onLinkClick">
              <div
                v-if="!currentSsid"
                class="empty"
              >
                {{ t("ai.needSession") }}
              </div>
              <div
                v-else-if="configIssues.length > 0"
                class="setup-card"
                :class="{ pulse: setupPulse }"
              >
                <div class="setup-head">
                  <NIcon :size="14"><RiSettingsLine /></NIcon>
                  <span>{{ t("ai.setup.title") }}</span>
                </div>
                <p class="setup-desc">{{ t("ai.setup.desc") }}</p>
                <div v-if="configIssues.includes('provider')" class="setup-item">
                  <div class="setup-item-label">{{ t("ai.setup.providerMissing") }}</div>
                  <NSelect
                    v-if="providers.length > 0"
                    size="small"
                    :value="null"
                    :options="providerOptions"
                    :placeholder="t('ai.setup.selectProvider')"
                    @update:value="(v: string | null) => v && onSetupPickProvider(v)"
                  />
                  <template v-else>
                    <div class="setup-item-hint">{{ t("ai.setup.noProviders") }}</div>
                    <NButton size="small" type="primary" secondary @click="emit('openProviders')">
                      {{ t("ai.setup.addProvider") }}
                    </NButton>
                  </template>
                </div>
                <div v-if="configIssues.includes('model')" class="setup-item">
                  <div class="setup-item-label">{{ t("ai.setup.modelMissing") }}</div>
                  <NSelect
                    v-if="setupModelOptions.length > 0"
                    size="small"
                    :value="null"
                    :options="setupModelOptions"
                    :placeholder="t('ai.setup.selectModel')"
                    @update:value="(v: string | null) => v && onSetupPickModel(v)"
                  />
                  <template v-else>
                    <div class="setup-item-hint">{{ t("ai.setup.noModels") }}</div>
                    <NButton size="small" secondary @click="emit('openProviders')">
                      {{ t("ai.setup.manageProvider") }}
                    </NButton>
                  </template>
                </div>
              </div>
              <div
                v-else-if="messages.length === 0"
                class="empty"
              >
                {{ t("ai.placeholder") }}
              </div>
              <template v-for="seg in chatSegments" :key="seg.kind === 'activity' ? `act-${seg.id}` : `m-${seg.msg.id}`">
                <!-- 用户消息：右侧气泡 -->
                <div v-if="seg.kind === 'user'" class="msg user">
                  <!-- 导入历史文件 chip：勾选"纳入 AI 上下文"后产生的标记消息 -->
                  <div v-if="seg.msg.importFile" class="import-file-chip">
                    <NIcon :size="16" class="chip-icon"><RiFileTextLine /></NIcon>
                    <span class="chip-texts">
                      <span class="chip-name">{{ seg.msg.importFile }}</span>
                      <span class="chip-sub">{{ t("ai.importFileContext") }}</span>
                    </span>
                  </div>
                  <div v-else class="bubble" :class="{ streaming: seg.msg.isStreaming }">
                    <span v-if="seg.msg.source === 'weixin'" class="bubble-source">{{ t("ai.fromWeixin") }}</span>
                    <div class="bubble-content">{{ seg.msg.content }}</div>
                    <div class="bubble-footer">
                      <span class="bubble-time">{{ seg.msg.time }}</span>
                      <button
                        v-if="seg.msg.content"
                        class="fav-btn"
                        :class="{ active: phraseStore.isFavorited(seg.msg.content) }"
                        :title="phraseStore.isFavorited(seg.msg.content) ? t('ai.quickPhrases.remove') : t('ai.quickPhrases.add')"
                        @click="toggleFavorite(seg.msg.content)"
                      >
                        <NIcon :size="11">
                          <RiStarFill v-if="phraseStore.isFavorited(seg.msg.content)" />
                          <RiStarLine v-else />
                        </NIcon>
                      </button>
                      <button
                        v-if="seg.msg.content"
                        class="fav-btn"
                        :title="t('common.copy')"
                        @click="copyText(seg.msg.content)"
                      >
                        <NIcon :size="11"><RiFileCopyLine /></NIcon>
                      </button>
                    </div>
                  </div>
                </div>

                <!-- 活动组：思考/工具行，流式期间展开、完成后折叠 -->
                <div
                  v-else-if="seg.kind === 'activity'"
                  class="activity-group"
                  :class="{ live: segLive(seg) }"
                >
                  <button class="activity-header" @click="toggleGroup(seg.id)">
                    <NIcon :size="13" class="activity-header-icon"><RiSparklingLine /></NIcon>
                    <span class="activity-header-text">{{ activityElapsed(seg) }}</span>
                    <NIcon
                      :size="12"
                      class="activity-chevron"
                      :class="{ open: groupExpanded(seg) }"
                    ><RiArrowDownSLine /></NIcon>
                  </button>
                  <div v-if="groupExpanded(seg)" class="activity-rows">
                    <template v-for="m in seg.msgs" :key="m.id">
                      <template v-if="m.thinking">
                        <button class="activity-row" @click="toggleRow(`t${m.id}`)">
                          <NIcon :size="14" class="activity-row-icon"><RiBrainLine /></NIcon>
                          <span class="activity-row-label">{{ t("ai.rowThinking") }}</span>
                          <span
                            v-if="rowDuration(seg, m)"
                            class="activity-row-dur"
                          >{{ rowDuration(seg, m) }}</span>
                          <NIcon
                            :size="11"
                            class="activity-row-chevron"
                            :class="{ open: rowOpen(`t${m.id}`) }"
                          ><RiArrowDownSLine /></NIcon>
                        </button>
                        <AiStreamText :msg-id="m.id" body-class="activity-row-body">
                          <div
                            v-if="rowOpen(`t${m.id}`)"
                            class="activity-row-body markdown-body"
                            v-html="parseMarkdown(m.content)"
                          />
                        </AiStreamText>
                      </template>
                      <template v-else-if="m.isProcess && m.processSteps">
                        <template v-for="(step, i) in m.processSteps" :key="`${m.id}:${i}`">
                          <button
                            class="activity-row"
                            :class="{ 'activity-row-failed': step.type === 'tool_ret' && step.isError }"
                            @click="toggleRow(`${m.id}:${i}`)"
                          >
                            <NIcon :size="14" class="activity-row-icon">
                              <RiErrorWarningLine v-if="step.type === 'tool_ret' && step.isError" />
                              <RiToolsLine v-else />
                            </NIcon>
                            <span class="activity-row-label">{{ stepLabel(step) }}</span>
                            <!-- 调用行尚无配对结果行时呼吸点提示仍在执行 -->
                            <span v-if="stepRunning(step)" class="activity-row-running" />
                            <NIcon
                              :size="11"
                              class="activity-row-chevron"
                              :class="{ open: rowOpen(`${m.id}:${i}`) }"
                            ><RiArrowDownSLine /></NIcon>
                          </button>
                          <div
                            v-if="rowOpen(`${m.id}:${i}`)"
                            class="activity-row-body activity-detail"
                          >
                            <!-- 命令/参数/输出三选一：统一走悬浮复制按钮（委托同 .code-block 结构） -->
                            <div
                              v-if="step.command || step.argsJson || step.output"
                              class="code-block activity-code-block"
                            >
                              <span
                                class="code-copy-btn"
                                data-copy-code
                                :title="t('common.copy')"
                              >⧉</span>
                              <pre class="activity-code"><code>{{ step.command ?? step.argsJson ?? step.output }}</code></pre>
                            </div>
                            <div v-else class="markdown-body" v-html="parseMarkdown(step.content)" />
                          </div>
                        </template>
                      </template>
                    </template>
                  </div>
                </div>

                <!-- 其余：assistant 正文（无气泡）/ 审批卡 -->
                <div v-else class="msg assistant">
                  <div class="bare-msg">
                    <div v-if="seg.msg.approval" class="bubble approval">
                      <div class="approval-head">
                        <NIcon :size="14" class="approval-head-icon">
                          <RiShieldKeyholeLine />
                        </NIcon>
                        <span class="approval-title">{{ t("ai.approval.title") }}</span>
                        <span
                          v-if="seg.msg.approval.status === 'pending' && isApprovalActive"
                          class="approval-wait-dot"
                        />
                      </div>
                      <pre v-if="seg.msg.approval.command" class="approval-cmd"><code>{{ seg.msg.approval.command }}</code></pre>
                      <div v-if="seg.msg.approval.riskReason" class="approval-risk">
                        <NIcon :size="13" class="approval-risk-icon">
                          <RiErrorWarningLine />
                        </NIcon>
                        <span>{{ seg.msg.approval.riskReason }}</span>
                      </div>
                      <div class="approval-foot">
                        <template v-if="seg.msg.approval.status === 'pending' && isApprovalActive">
                          <NButton
                            size="small"
                            secondary
                            class="approval-btn"
                            @click="handleApprovalNo(seg.msg)"
                          >
                            {{ t("ai.approval.deny") }}
                          </NButton>
                          <NButton
                            size="small"
                            type="primary"
                            class="approval-btn"
                            @click="handleApprovalYes(seg.msg)"
                          >
                            {{ t("ai.approval.allow") }}
                          </NButton>
                        </template>
                        <span
                          v-else-if="seg.msg.approval.status === 'allowed'"
                          class="approval-status ok"
                        >
                          <NIcon :size="13"><RiCheckboxCircleLine /></NIcon>
                          {{ t("ai.approval.allowed") }}
                        </span>
                        <span v-else-if="seg.msg.approval.status === 'denied'" class="approval-status no">
                          <NIcon :size="13"><RiCloseCircleLine /></NIcon>
                          {{ t("ai.approval.denied") }}
                        </span>
                        <span v-else class="approval-status expired">
                          {{ t("ai.approval.expired") }}
                        </span>
                      </div>
                    </div>
                    <!-- 选择题卡片：单选点击即答；多选勾选后显式提交（序号由 sidecar 映射回 label） -->
                    <div v-else-if="seg.msg.askUser" class="bubble askuser">
                      <div class="askuser-head">
                        <NIcon :size="14" class="askuser-head-icon">
                          <RiQuestionLine />
                        </NIcon>
                        <span class="askuser-title">{{ seg.msg.askUser.title }}</span>
                      </div>
                      <div class="askuser-options">
                        <button
                          v-for="(item, i) in seg.msg.askUser.items"
                          :key="i"
                          class="askuser-option"
                          :class="{ chosen: isAskChosen(seg.msg, i) }"
                          :disabled="seg.msg.askUser.answered != null || isTyping || seg.msg.source === 'import'"
                          @click="onAskOptionClick(seg.msg, i)"
                        >
                          <span class="askuser-option-text">{{ item }}</span>
                          <NIcon
                            v-if="isAskChosen(seg.msg, i)"
                            :size="13"
                          ><RiCheckLine /></NIcon>
                        </button>
                      </div>
                      <!-- 多选：显式提交才发送（可勾选多项，空选不可提交） -->
                      <button
                        v-if="seg.msg.askUser.multiSelect && seg.msg.askUser.answered == null && seg.msg.source !== 'import'"
                        class="askuser-submit"
                        :disabled="isTyping || (seg.msg.askUser.pending?.length ?? 0) === 0"
                        @click="submitAskMulti(seg.msg)"
                      >
                        {{ t("ai.askSubmit")
                        }}<template v-if="(seg.msg.askUser.pending?.length ?? 0) > 0">
                          （{{ seg.msg.askUser.pending!.length }}）</template>
                      </button>
                      <div v-if="seg.msg.askUser.answered != null" class="askuser-tips">
                        {{ t("ai.askAnswered", { answer: seg.msg.askUser.answered }) }}
                      </div>
                      <div v-else-if="seg.msg.askUser.tips" class="askuser-tips">
                        {{ seg.msg.askUser.tips }}
                      </div>
                    </div>
                    <div
                      v-else-if="seg.msg.content"
                      class="markdown-body bare-text"
                      v-html="parseMarkdown(seg.msg.content)"
                    />
                    <!-- 流式打字经 AiStreamText 隔离每拍更新；无打字段时回退到
                         等待点阵（正文开段到首字到达之间） -->
                    <AiStreamText v-else :msg-id="seg.msg.id" body-class="bare-text">
                      <div class="stream-wait">
                        <span class="dot" /><span class="dot" /><span class="dot" />
                      </div>
                    </AiStreamText>
                    <div class="bubble-footer bare-footer">
                      <span class="bubble-time">{{ seg.msg.time }}</span>
                      <!-- 用量统计在回答完整呈现后才显示（流式打字期间隐藏） -->
                      <NPopover
                        v-if="seg.msg.role === 'assistant' && seg.msg.usage && !seg.msg.isStreaming"
                        trigger="hover"
                        :show-arrow="false"
                        :delay="200"
                      >
                        <template #trigger>
                          <span class="bubble-usage">{{ formatUsage(seg.msg.usage) }}</span>
                        </template>
                        <span class="usage-tooltip">{{ usageTooltip(seg.msg.usage) }}</span>
                      </NPopover>
                      <button
                        v-if="seg.msg.content"
                        class="fav-btn"
                        :title="t('common.copy')"
                        @click="copyText(seg.msg.content)"
                      >
                        <NIcon :size="11"><RiFileCopyLine /></NIcon>
                      </button>
                      <!-- 重新生成：仅挂在本条为末条 assistant 正文时，常驻显示（不随悬浮隐藏） -->
                      <button
                        v-if="seg.msg.content && seg.msg.id === regenTargetId"
                        class="fav-btn regen-btn"
                        :title="t('ai.regenerate')"
                        @click="handleRegenerate"
                      >
                        <NIcon :size="11"><RiArrowGoForwardLine /></NIcon>
                      </button>
                    </div>
                  </div>
                </div>
              </template>

              <div
                v-if="isTyping && !messages.some((m) => m.isStreaming)"
                class="msg assistant"
              >
                <!-- 等待首 token：无头像的 sparkle + 点阵，与无气泡消息区风格一致 -->
                <div class="thinking-line">
                  <NIcon :size="13"><RiSparklingLine /></NIcon>
                  <span class="dot" /><span class="dot" /><span class="dot" />
                </div>
              </div>
            </div>
          </NScrollbar>

          <transition name="jump-fade">
            <button
              v-if="!stickBottom && messages.length > 0"
              class="jump-bottom"
              :title="t('ai.scrollToBottom')"
              @click="scrollToBottom"
            >
              <NIcon :size="14"><RiArrowDownLine /></NIcon>
            </button>
          </transition>
        </div>

        <div class="composer-bar">
          <NDropdown
            trigger="click"
            placement="top-start"
            :options="modelPickerOptions"
            @select="onPickModel"
          >
            <NButton
              size="tiny"
              quaternary
              :loading="switching"
              :disabled="modelPickerOptions.length === 0"
            >
              <span class="model-pill-text">
                <template v-if="pickerParts.provider || pickerParts.model">
                  <span class="pill-provider">{{ pickerParts.provider }}</span>
                  <span v-if="pickerParts.provider && pickerParts.model" class="pill-sep">/</span>
                  <span class="pill-model">{{ pickerParts.model }}</span>
                </template>
                <template v-else>{{ t("ai.providerSwitch.noProvider") }}</template>
              </span>
              <NIcon :size="12" style="margin-left: 2px"><RiArrowDownSLine /></NIcon>
            </NButton>
          </NDropdown>

          <!-- 上下文占用状态位（模型选择后）：轮末 [AI_USAGE] 刷新，≥70% 黄色 ≥90% 红色 -->
          <NPopover
            v-if="ctxPercent != null"
            trigger="hover"
            placement="top-start"
            :show-arrow="false"
            :delay="200"
          >
            <template #trigger>
              <span
                class="ctx-chip"
                :class="{ danger: ctxPercent >= 90 }"
                :style="
                  ctxPercent >= 70
                    ? { color: ctxPercent >= 90 ? semantic.danger : semantic.warning }
                    : undefined
                "
              >
                <span class="ctx-bar">
                  <span
                    class="ctx-bar-fill"
                    :style="{ width: Math.min(ctxPercent, 100) + '%' }"
                  />
                </span>
                <span class="ctx-pct">{{ t("ai.ctxRatio", { percent: ctxPercent }) }}</span>
              </span>
            </template>
            <span class="usage-tooltip">{{ ctxTooltip() }}</span>
          </NPopover>

          <NPopover trigger="click" placement="top-start" :width="280">
            <template #trigger>
              <NButton
                size="tiny"
                quaternary
                :title="t('ai.quickPhrases.title')"
                style="margin-left: auto"
              >
                <NIcon :size="14"><RiBookmarkLine /></NIcon>
              </NButton>
            </template>
            <div class="phrases-panel">
              <div v-if="phraseStore.phrases.length === 0" class="phrases-empty">
                {{ t("ai.quickPhrases.empty") }}
              </div>
              <template v-else>
                <div class="phrases-header">
                  <span class="phrases-title">{{ t("ai.quickPhrases.title") }}</span>
                  <button
                    class="phrases-clear-btn"
                    :class="{ confirming: clearConfirming }"
                    @click="handleClearAll"
                  >
                    {{ clearConfirming ? t("ai.quickPhrases.clearAllConfirm") : t("ai.quickPhrases.clearAll") }}
                  </button>
                </div>
                <div class="phrases-list">
                  <div
                    v-for="p in phraseStore.phrases"
                    :key="p.id"
                    class="phrase-item"
                  >
                    <span
                      class="phrase-text"
                      :title="t('ai.quickPhrases.insert')"
                      @click="insertPhrase(p.content)"
                    >{{ p.content }}</span>
                    <button
                      class="phrase-del"
                      :title="t('ai.quickPhrases.delete')"
                      @click="phraseStore.remove(p.id)"
                    >
                      <NIcon :size="12"><RiDeleteBinLine /></NIcon>
                    </button>
                  </div>
                </div>
              </template>
            </div>
          </NPopover>

          <!-- 发送快捷键切换：Enter 发送 / Ctrl+Enter 发送（输入法选词防误触） -->
          <NPopover trigger="click" placement="top-end" :width="200">
            <template #trigger>
              <NButton size="tiny" quaternary :title="t('ai.sendKey.title')">
                <span class="sendkey-label">
                  <NIcon :size="12"><RiKeyboardLine /></NIcon>
                  {{ sendKeyMode === "enter" ? "Enter" : "Ctrl+Enter" }}
                </span>
              </NButton>
            </template>
            <div class="sendkey-panel">
              <button
                class="sendkey-option"
                :class="{ active: sendKeyMode === 'enter' }"
                @click="setSendKeyMode('enter')"
              >
                <span>{{ t("ai.sendKey.enter") }}</span>
                <NIcon v-if="sendKeyMode === 'enter'" :size="13"><RiCheckLine /></NIcon>
              </button>
              <button
                class="sendkey-option"
                :class="{ active: sendKeyMode === 'ctrlEnter' }"
                @click="setSendKeyMode('ctrlEnter')"
              >
                <span>{{ t("ai.sendKey.ctrlEnter") }}</span>
                <NIcon v-if="sendKeyMode === 'ctrlEnter'" :size="13"><RiCheckLine /></NIcon>
              </button>
            </div>
          </NPopover>
        </div>

        <div class="composer">
          <!-- 等待/审批期间输入框保持可用：可预输入下一条消息，仅发送被拦截 -->
          <NInput
            v-model:value="input"
            type="textarea"
            :placeholder="inputPlaceholder"
            :autosize="{ minRows: 1, maxRows: 4 }"
            @keydown="handleKeyPress"
            @paste="handleComposerPaste"
          >
            <template #prefix>
              <!-- + 号：导入会话文件（选择文件 / 粘贴文件均可），置于输入框内 -->
              <NDropdown
                trigger="click"
                placement="top-start"
                :options="importMenuOptions"
                @select="onImportMenuSelect"
              >
                <NButton
                  quaternary
                  circle
                  size="tiny"
                  class="composer-add"
                  :title="t('ai.importSession')"
                >
                  <template #icon>
                    <NIcon :size="14"><RiAddLine /></NIcon>
                  </template>
                </NButton>
              </NDropdown>
            </template>
          </NInput>
          <NButton
            v-if="!isTyping"
            type="primary"
            circle
            :disabled="!canSend"
            :aria-label="t('ai.send')"
            @click="sendMessage"
          >
            <template #icon>
              <NIcon><RiSendPlaneLine /></NIcon>
            </template>
          </NButton>
          <NButton
            v-else
            type="error"
            circle
            :aria-label="t('ai.interrupt')"
            @click="handleStopSession"
          >
            <template #icon>
              <NIcon><RiStopCircleLine /></NIcon>
            </template>
          </NButton>
        </div>
      </div>

      <!-- Restart session confirm -->
      <NModal v-model:show="showConfirmDialog">
        <NCard
          style="width: min(360px, 80vw)"
          :title="t('ai.restartDialog.title')"
          :bordered="false"
          role="dialog"
          aria-modal="true"
        >
          <p>{{ t("ai.restartDialog.content") }}</p>
          <template #footer>
            <NSpace justify="end">
              <NButton @click="cancelNewChat">{{ t("ai.restartDialog.cancel") }}</NButton>
              <NButton type="primary" @click="confirmNewChat">{{ t("ai.restartDialog.confirm") }}</NButton>
            </NSpace>
          </template>
        </NCard>
      </NModal>

      <!-- Import session confirm：粘贴/选择文件检测到会话内容后确认追加 -->
      <NModal v-model:show="showImportConfirm">        <NCard
          style="width: min(360px, 80vw)"
          :title="t('ai.importConfirmTitle')"
          :bordered="false"
          role="dialog"
          aria-modal="true"
        >
          <p>{{ t("ai.importConfirmContent", { count: pendingImportCount }) }}</p>
          <NCheckbox v-model:checked="importWithContext" size="small">
            {{ t("ai.importWithContext") }}
          </NCheckbox>
          <template #footer>
            <NSpace justify="end">
              <NButton @click="cancelImport">{{ t("ai.importDialog.cancel") }}</NButton>
              <NButton type="primary" @click="confirmImport">{{ t("ai.importDialog.confirm") }}</NButton>
            </NSpace>
          </template>
        </NCard>
      </NModal>

      <!-- 历史会话列表：点击条目先预览（只读回放），确认后再导入；蒙板点击不关闭 -->
      <NDrawer
        v-model:show="showHistory"
        default-width="80vw"
        resizable
        :min-width="280"
        :max-width="historyMaxWidth"
        :mask-closable="false"
        placement="right"
      >
        <NDrawerContent :title="t('ai.history')" closable>
          <NSelect
            v-model:value="historyHostFilter"
            size="small"
            class="history-filter"
            :options="historyHostOptions"
            :consistent-menu-width="false"
          />
          <div v-if="historyLoading" class="history-hint">{{ t("ai.historyLoading") }}</div>
          <div v-else-if="filteredHistoryList.length === 0" class="history-hint">{{ t("ai.historyEmpty") }}</div>
          <div v-else class="history-list">
            <div
              v-for="item in filteredHistoryList"
              :key="item.path"
              class="history-item"
              role="button"
              tabindex="0"
              @click="openHistoryItem(item)"
              @keydown.enter="openHistoryItem(item)"
            >
              <span class="hi-meta">
                <span class="hi-host">{{ item.host || t("ai.title") }}</span>
                <span class="hi-right">
                  <button
                    class="hi-del"
                    :class="{ confirming: historyConfirmPath === item.path }"
                    :title="historyConfirmPath === item.path ? t('ai.historyDeleteConfirm') : t('ai.historyDelete')"
                    @click.stop="onDeleteHistoryClick(item)"
                    @keydown.enter.stop
                  >
                    <span v-if="historyConfirmPath === item.path" class="hi-del-text">{{ t("ai.historyDeleteConfirm") }}</span>
                    <NIcon v-else :size="13"><RiDeleteBinLine /></NIcon>
                  </button>
                  <span class="hi-time">{{ item.archived_at_text }}</span>
                </span>
              </span>
              <span class="hi-title">{{ item.title || t("ai.historyNoTitle") }}</span>
              <span v-if="item.last" class="hi-last">{{ item.last }}</span>
              <span class="hi-tags">
                <span class="hi-ssid" :title="item.ssid">{{ item.ssid || "—" }}</span>
                <span class="hi-count">{{ t("ai.historyMsgCount", { count: item.count }) }}</span>
              </span>
            </div>
          </div>
        </NDrawerContent>
      </NDrawer>

      <!-- 历史会话预览：只读回放消息正文，确认后进入导入流程；蒙板点击不关闭 -->
      <NModal v-model:show="showPreview" :mask-closable="false">
        <NCard
          style="width: 60vw"
          :title="previewMeta?.host || t('ai.title')"
          :bordered="false"
          role="dialog"
          aria-modal="true"
        >
          <div class="preview-meta">
            <span class="pm-ssid">{{ previewMeta?.ssid || "—" }}</span>
            <span>{{ previewMeta?.archived_at_text }}</span>
            <span>{{ t("ai.historyMsgCount", { count: previewMessages.length }) }}</span>
          </div>
          <div class="preview-list">
            <template v-for="(m, i) in previewMessages" :key="i">
              <div v-if="m.importFile" class="preview-chip">
                <NIcon :size="13"><RiFileTextLine /></NIcon>
                {{ m.importFile }}
              </div>
              <details v-else-if="m.thinking || m.isProcess" class="preview-details">
                <summary>
                  {{ m.thinking ? t("ai.thinking") : `${t("ai.mdProcess")} · ${m.processSteps?.length ?? 0}` }}
                </summary>
                <template v-if="m.isProcess && m.processSteps?.length">
                  <div
                    v-for="(s, si) in m.processSteps"
                    :key="si"
                    class="markdown-body pm-body"
                    v-html="parseMarkdown(s.content)"
                  />
                </template>
                <div v-else class="markdown-body pm-body" v-html="parseMarkdown(m.content)" />
              </details>
              <div v-else-if="m.role === 'user' && m.content" class="preview-msg user">
                <span class="pm-role">{{ t("ai.mdUser") }}</span>
                <div class="pm-plain">{{ m.content }}</div>
              </div>
              <div
                v-else-if="m.role === 'assistant' && (m.content || m.approval?.command || m.askUser?.title)"
                class="preview-msg"
              >
                <span class="pm-role">{{ t("ai.mdAi") }}</span>
                <div
                  class="markdown-body pm-body"
                  v-html="parseMarkdown(m.content || m.approval?.command || m.askUser?.title || '')"
                />
              </div>
            </template>
          </div>
          <template #footer>
            <NSpace justify="end">
              <NButton @click="showPreview = false">{{ t("ai.importDialog.cancel") }}</NButton>
              <NButton type="primary" @click="importPreview">{{ t("ai.previewImport") }}</NButton>
            </NSpace>
          </template>
        </NCard>
      </NModal>

      <!-- Popout while streaming confirm -->
      <NModal v-model:show="showPopupConfirmDialog">
        <NCard
          style="width: min(360px, 80vw)"
          :title="t('ai.popupDialog.title')"
          :bordered="false"
          role="dialog"
          aria-modal="true"
        >
          <p>{{ t("ai.popupDialog.content") }}</p>
          <template #footer>
            <NSpace justify="end">
              <NButton @click="cancelPopout">{{ t("ai.popupDialog.cancel") }}</NButton>
              <NButton type="primary" @click="confirmPopout">{{ t("ai.popupDialog.confirm") }}</NButton>
            </NSpace>
          </template>
        </NCard>
      </NModal>
    </aside>

    <!-- Model settings -->
  </Teleport>
</template>

<style scoped>
.ai-panel {
  position: fixed;
  top: var(--ashell-header-h);
  right: var(--ashell-activity-w, 0px);
  bottom: 0;
  background: var(--ashell-panel-bg);
  border-left: 1px solid var(--ashell-border);
  display: flex;
  flex-direction: column;
  z-index: 1000;
  user-select: text;
}

/* 浮动态（未固定）盖在固定（停靠）面板之上：固定面板豁免互斥会与本浮层并存，
   刚打开的面板必须完整可见，不能被渲染序更靠后的固定面板压住 */
.ai-panel.open:not(.pinned) {
  z-index: 1010;
}

/* 固定（停靠）态让出本地文件停靠宽度：两个都固定时并排（本地文件在右、AI 在左），
   避免 z-index 同层叠放互相遮挡；仅浮动态（见上条规则）才覆盖固定面板 */
.ai-panel.pinned {
  right: calc(
    var(--ashell-activity-w, 0px) + var(--ashell-local-files-w, 0px)
  );
}

.ai-panel.open {
  box-shadow: -8px 0 24px var(--ashell-shadow);
}

/* 固定（停靠）态：与主内容并排，不再悬浮 */
.ai-panel.pinned.open {
  box-shadow: none;
}

/* 独立窗口模式：面板铺满窗口（顶部让位给窗口标题栏），无侧边阴影 */
.ai-panel.standalone {
  left: 0;
  right: 0;
  width: auto;
  border-left: none;
}

.ai-panel.standalone.open {
  box-shadow: none;
}

.ai-panel.resizing {
  user-select: none;
}

.resize-handle {
  position: absolute;
  top: 0;
  left: -3px;
  width: 6px;
  height: 100%;
  cursor: col-resize;
  z-index: 1;
  background: transparent;
  transition: background 0.15s ease;
}

.resize-handle:hover,
.ai-panel.resizing .resize-handle {
  background: color-mix(in srgb, var(--ashell-primary) 45%, transparent);
}

/* ── Header ── */

.panel-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  /* 与各抽屉统一的紧凑头部规格（同 SftpDrawer） */
  padding: 6px 12px;
  border-bottom: 1px solid var(--ashell-border-soft);
  flex-shrink: 0;
}

.ai-avatar {
  width: 26px;
  height: 26px;
  border-radius: 10px;
  background: linear-gradient(
    135deg,
    var(--ashell-primary) 0%,
    var(--ashell-primary-pressed) 100%
  );
  display: flex;
  align-items: center;
  justify-content: center;
  color: #fff;
  box-shadow: 0 4px 12px color-mix(in srgb, var(--ashell-primary) 40%, transparent);
}

.title {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
  line-height: 1.2;
}

.subtitle {
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  line-height: 1.2;
  color: var(--ashell-text-subtle);
}

/* ── Chat body ── */

.chat-wrap {
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
}

.chat-scroll-area {
  position: relative;
  display: flex;
  flex-direction: column;
  flex: 1;
  min-height: 0;
}

.chat-scroll {
  flex: 1;
  min-height: 0;
}

/* 回到底部：上滚阅读时浮现在滚动区右下角，点击恢复贴底跟随 */
.jump-bottom {
  position: absolute;
  right: 16px;
  bottom: 12px;
  width: 30px;
  height: 30px;
  display: flex;
  align-items: center;
  justify-content: center;
  border: 1px solid var(--ashell-border);
  border-radius: 50%;
  background: var(--ashell-panel-bg-soft);
  color: var(--ashell-text-muted);
  cursor: pointer;
  box-shadow: 0 2px 10px var(--ashell-shadow);
  z-index: 2;
  transition: color 0.15s ease, border-color 0.15s ease;
}

.jump-bottom:hover {
  color: var(--ashell-text-strong);
  border-color: var(--ashell-primary);
}

.jump-fade-enter-active,
.jump-fade-leave-active {
  transition: opacity 0.15s ease, transform 0.15s ease;
}

.jump-fade-enter-from,
.jump-fade-leave-to {
  opacity: 0;
  transform: translateY(6px);
}

.chat-list {
  padding: 16px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.empty {
  color: var(--ashell-text-subtle);
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  text-align: center;
  margin-top: 24px;
}

.setup-card {
  margin: 24px auto 0;
  width: min(100%, 300px);
  padding: 14px 16px;
  border: 1px solid var(--ashell-border);
  border-radius: 10px;
  text-align: left;
}

.setup-card.pulse {
  animation: setup-pulse 1.4s ease;
}

@keyframes setup-pulse {
  0%,
  100% {
    box-shadow: none;
  }
  30% {
    box-shadow: 0 0 0 3px var(--ashell-primary, #4d9ef7);
  }
}

.setup-head {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
}

.setup-desc {
  margin: 6px 0 2px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  line-height: 1.5;
  color: var(--ashell-text-muted, #98a2b3);
}

.setup-item {
  margin-top: 10px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.setup-item-label {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text);
}

.setup-item-hint {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  line-height: 1.5;
  color: var(--ashell-text-muted, #98a2b3);
}

.msg {
  display: flex;
  gap: 8px;
  align-items: flex-end;
  max-width: 100%;
}

.msg.assistant {
  justify-content: flex-start;
}

.msg.user {
  justify-content: flex-end;
}

.bubble {
  max-width: 85%;
  background: var(--ashell-panel-bg-soft);
  border-radius: 12px;
  padding: 10px 12px;
  font-size: calc(13.5px * var(--ashell-ui-font-scale, 1));
  line-height: 1.55;
  white-space: normal;
  word-break: break-word;
  position: relative;
}

.msg.user .bubble {
  background: linear-gradient(
    135deg,
    var(--ashell-primary) 0%,
    var(--ashell-primary-pressed) 100%
  );
  color: var(--ashell-primary-contrast, #fff);
  white-space: pre-wrap;
}

.bubble-content {
  color: var(--ashell-text);
  white-space: pre-wrap;
}

.msg.user .bubble-content {
  color: #fff;
}

/* 消息来源徽标（微信远程答复注入） */
.bubble-source {
  display: inline-block;
  font-size: calc(10px * var(--ashell-ui-font-scale, 1));
  line-height: 1;
  padding: 3px 6px;
  margin-bottom: 4px;
  border-radius: 4px;
  background: rgba(255, 255, 255, 0.18);
  color: rgba(255, 255, 255, 0.85);
}

/* 导入历史文件 chip：勾选"纳入 AI 上下文"后，代替超长伪消息的呈现 */
.import-file-chip {
  max-width: 85%;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 12px;
  border-radius: 10px;
  background: rgba(99, 144, 255, 0.12);
  border: 1px solid rgba(99, 144, 255, 0.3);
}

.import-file-chip .chip-icon {
  flex-shrink: 0;
  color: #9db8ff;
}

.import-file-chip .chip-texts {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.import-file-chip .chip-name {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: rgba(255, 255, 255, 0.9);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.import-file-chip .chip-sub {
  font-size: calc(10px * var(--ashell-ui-font-scale, 1));
  color: rgba(255, 255, 255, 0.5);
}

/* 历史会话抽屉列表 */
.history-filter {
  margin-bottom: 12px;
}

.history-hint {
  padding: 24px 0;
  text-align: center;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
}

.history-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.history-item {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 4px;
  padding: 10px 12px;
  border: 1px solid var(--ashell-border-soft);
  border-radius: 10px;
  background: transparent;
  cursor: pointer;
  text-align: left;
  color: inherit;
  transition: background 0.15s ease;
}

.history-item:hover {
  background: rgba(99, 144, 255, 0.08);
}

/* 删除按钮：与时间同行右对齐，确认态变宽时把时间自然推开 */
.history-item .hi-del {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 22px;
  height: 22px;
  padding: 0 5px;
  border: none;
  border-radius: 6px;
  background: transparent;
  cursor: pointer;
  color: var(--ashell-text-muted);
  opacity: 0.6;
  transition: opacity 0.15s ease, color 0.15s ease, background 0.15s ease;
}

.history-item:hover .hi-del {
  opacity: 1;
}

.history-item .hi-del:hover {
  color: #ff6b6b;
  background: rgba(255, 107, 107, 0.12);
}

.history-item .hi-del.confirming {
  opacity: 1;
  color: #ff6b6b;
  background: rgba(255, 107, 107, 0.15);
}

.history-item .hi-del-text {
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  white-space: nowrap;
}

.history-item .hi-meta {
  display: flex;
  justify-content: space-between;
  align-items: center;
  width: 100%;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
}

.history-item .hi-right {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.history-item .hi-host {
  color: #9db8ff;
}

.history-item .hi-title {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  line-height: 1.4;
  color: var(--ashell-text);
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

/* 最后一条提问：与首条同显用于区分相似会话 */
.history-item .hi-last {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  line-height: 1.4;
  color: var(--ashell-text-muted);
  display: -webkit-box;
  -webkit-line-clamp: 1;
  -webkit-box-orient: vertical;
  overflow: hidden;
}

.history-item .hi-tags {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  margin-top: 2px;
}

.history-item .hi-ssid {
  font-size: calc(10px * var(--ashell-ui-font-scale, 1));
  font-family: var(--ashell-font-mono, monospace);
  padding: 2px 6px;
  border-radius: 4px;
  background: rgba(255, 255, 255, 0.08);
  color: var(--ashell-text-muted);
  max-width: 60%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.history-item .hi-count {
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  margin-left: auto;
}

/* 历史会话预览框 */
.preview-meta {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 12px;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
}

.preview-meta .pm-ssid {
  font-family: var(--ashell-font-mono, monospace);
  padding: 2px 6px;
  border-radius: 4px;
  background: rgba(255, 255, 255, 0.08);
}

.preview-list {
  max-height: 68vh;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding-right: 4px;
}

.preview-msg {
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--ashell-panel-bg-soft);
}

.preview-msg.user {
  background: rgba(99, 144, 255, 0.12);
}

.preview-msg .pm-role {
  display: block;
  margin-bottom: 4px;
  font-size: calc(10px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
}

.preview-msg .pm-plain {
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-word;
}

.preview-details {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
}

.preview-details summary {
  cursor: pointer;
}

.preview-details .pm-body {
  margin-top: 6px;
}

.preview-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  align-self: flex-end;
  padding: 6px 10px;
  border-radius: 8px;
  background: rgba(99, 144, 255, 0.12);
  border: 1px solid rgba(99, 144, 255, 0.3);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: #9db8ff;
}

.bubble-footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 4px;
  margin-top: 4px;
}

.bubble-time {
  font-size: calc(10px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  text-align: right;
}

/* 消息用量小字：时间与用量间留出间隔，弱化视觉权重 */
.bubble-usage {
  font-size: calc(10px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  margin-left: auto;
  margin-right: 4px;
  white-space: nowrap;
  cursor: default;
}

.usage-tooltip {
  white-space: pre-line;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
}

/* ── ZCode 式活动组：思考/工具过程折叠流水 ── */
.activity-group {
  margin: 4px 0;
  min-width: 0;
}

.activity-header {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  background: none;
  border: none;
  color: var(--ashell-text-subtle);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  padding: 4px 6px;
  cursor: pointer;
  border-radius: 6px;
  text-align: left;
}

.activity-header:hover {
  /* 主题变量（深色白 alpha / 浅色黑 alpha）：固定白色 alpha 在浅色下无反馈 */
  background: var(--ashell-hover);
  color: var(--ashell-text);
}

.activity-header-icon {
  flex: none;
  opacity: 0.8;
}

.activity-header-text {
  white-space: nowrap;
}

.activity-chevron {
  flex: none;
  opacity: 0.7;
  transition: transform 0.15s ease;
}

.activity-chevron.open {
  transform: rotate(180deg);
}

.activity-rows {
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin: 2px 0 4px 10px;
  padding-left: 8px;
  border-left: 2px solid var(--ashell-border);
}

.activity-row {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  background: none;
  border: none;
  color: var(--ashell-text-subtle);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  padding: 3px 6px;
  cursor: pointer;
  text-align: left;
  border-radius: 6px;
  overflow: hidden;
}

.activity-row:hover {
  background: var(--ashell-hover);
  color: var(--ashell-text);
}

/* 失败结果行：警示色图标+标签，hover 保持警示色 */
.activity-row-failed,
.activity-row-failed:hover {
  color: var(--ashell-danger);
}

.activity-row-icon {
  flex: none;
  opacity: 0.85;
}

.activity-row-label {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.activity-row-dur {
  flex: none;
  opacity: 0.8;
}

/* 调用行"运行中"呼吸点：结果行未到达时提示该工具仍在执行 */
.activity-row-running {
  flex: none;
  width: 7px;
  height: 7px;
  margin-left: 2px;
  border-radius: 50%;
  background: var(--ashell-primary);
  animation: approval-pulse 1.4s ease-in-out infinite;
}

.activity-row-chevron {
  flex: none;
  margin-left: auto;
  opacity: 0.6;
  transition: transform 0.15s ease;
}

.activity-row-chevron.open {
  transform: rotate(180deg);
}

.activity-row-body {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  padding: 2px 8px 6px 10px;
  margin-left: 10px;
  border-left: 2px solid var(--ashell-border);
  overflow: hidden;
}

/* 活动行展开体代码块的悬浮复制按钮：与 markdown 代码块同款交互，
   点击经 .chat-list 的 data-copy-code 事件委托复制（按钮在 .code-block 内即可命中） */
.activity-code-block {
  position: relative;
  padding-top: 18px;
}

.activity-detail .code-copy-btn {
  position: absolute;
  top: 0;
  right: 4px;
  padding: 1px 6px;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  line-height: 1;
  border-radius: 4px;
  color: var(--ashell-text-subtle);
  background: var(--ashell-bg-elevated, rgba(128, 128, 128, 0.15));
  border: 1px solid var(--ashell-border-soft, rgba(128, 128, 128, 0.25));
  cursor: pointer;
  opacity: 0;
  transition: opacity 0.12s ease;
  user-select: none;
}

.activity-code-block:hover .code-copy-btn {
  opacity: 1;
}

.activity-detail .code-copy-btn:hover {
  color: var(--ashell-text-strong);
  border-color: var(--ashell-border);
}

/* 活动行展开体里的命令/输出/参数代码块 */
.activity-detail {
  overflow-x: auto;
}

.activity-code {
  margin: 0;
  padding: 6px 8px;
  /* 终端底色变量两主题各自有值：黑 alpha 在浅色主题下会变成深底深字 */
  background: var(--ashell-terminal-bg);
  border-radius: 6px;
  font-size: calc(11.5px * var(--ashell-ui-font-scale, 1));
  line-height: 1.5;
  color: var(--ashell-text);
  /* 长命令/长输出自动折行，不出现横向滚动条 */
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

/* 无气泡正文：assistant 回答直接铺在面板底色上 */
.bare-msg {
  flex: 1;
  min-width: 0;
  padding: 2px 4px 0 0;
}

.bare-text {
  color: var(--ashell-text);
}

/* 流式显示层（liveText）：纯文本节点，无 markdown 解析开销；段收尾时一次性
   提交并切换为 markdown 渲染 */
.streaming-raw {
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--ashell-text);
  font-size: calc(13.5px * var(--ashell-ui-font-scale, 1));
  line-height: 1.55;
}

/* 空流式泡占位：正文开段到首字到达间的等待点阵（与思考行同款动效） */
.stream-wait {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 7px 0 5px;
}

.stream-wait .dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--ashell-text-subtle);
  animation: blink 1.2s infinite ease-in-out;
}

.stream-wait .dot:nth-child(2) {
  animation-delay: 0.15s;
}

.stream-wait .dot:nth-child(3) {
  animation-delay: 0.3s;
}

.bare-footer {
  justify-content: flex-start;
  margin-top: 6px;
}

.bare-footer .bubble-usage {
  margin-left: 0;
}

/* 模型选择旁的上下文占用状态位：迷你进度条 + 百分比文字 */
.ctx-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  margin-left: 8px;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  white-space: nowrap;
  cursor: default;
}

.ctx-bar {
  display: inline-block;
  width: 56px;
  height: 6px;
  border-radius: 3px;
  background: var(--ashell-border, rgba(128, 128, 128, 0.35));
  overflow: hidden;
}

.ctx-bar-fill {
  display: block;
  height: 100%;
  border-radius: 2px;
  background: currentColor;
  transition: width 0.4s ease;
}

.ctx-chip.danger .ctx-bar-fill {
  /* ≥90% 时进度条加闪烁提示 */
  animation: ctx-blink 1.2s ease-in-out infinite;
}

@keyframes ctx-blink {
  0%,
  100% {
    opacity: 1;
  }
  50% {
    opacity: 0.45;
  }
}

/* ── Favorite button (user bubbles) ── */

.fav-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  border: none;
  border-radius: 4px;
  background: transparent;
  cursor: pointer;
  color: var(--ashell-text-muted);
  opacity: 0;
  transition: opacity 0.15s ease, color 0.15s ease, background 0.15s ease;
  padding: 0;
}

.msg.user .bubble:hover .fav-btn,
.msg.assistant .bubble:hover .fav-btn,
/* 无气泡正文（.bare-msg）同样悬浮显示；.bubble 选择器覆盖审批卡 */
.msg.assistant .bare-msg:hover .fav-btn {
  opacity: 1;
}

/* 重新生成按钮常驻显示：作用对象是本条回答，不随悬浮隐藏 */
.msg.assistant .fav-btn.regen-btn {
  opacity: 1;
}

.fav-btn:hover {
  background: rgba(255, 255, 255, 0.15);
  color: #fff;
}

.fav-btn.active {
  opacity: 1;
  color: #ffd54a;
}

.fav-btn.active:hover {
  color: #ffe082;
}

/* 浅色主题下助手气泡是浅底，白色半透明图标不可见，换深色 */
:root[data-ashell-theme="light"] .msg.assistant .fav-btn {
  color: rgba(0, 0, 0, 0.4);
}

:root[data-ashell-theme="light"] .msg.assistant .fav-btn:hover {
  background: rgba(0, 0, 0, 0.08);
  color: rgba(0, 0, 0, 0.85);
}

/* ── Process block (AITOOL / TOOL_RET 聚合) ── */

.process-block {
  border: 1px solid var(--ashell-border);
  border-radius: 8px;
  background: var(--ashell-terminal-bg);
  overflow: hidden;
}

.process-summary {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 10px;
  cursor: pointer;
  user-select: none;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  list-style: none;
  transition: background 0.15s ease, color 0.15s ease;
}

.process-summary::-webkit-details-marker {
  display: none;
}

.process-summary:hover {
  background: color-mix(in srgb, var(--ashell-primary) 14%, transparent);
  color: var(--ashell-text-strong);
}

.process-icon {
  flex-shrink: 0;
  color: var(--ashell-primary);
}

.process-summary-text {
  flex: 1;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.process-count {
  flex-shrink: 0;
  font-size: calc(10px * var(--ashell-ui-font-scale, 1));
  padding: 1px 6px;
  border-radius: 8px;
  background: color-mix(in srgb, var(--ashell-primary) 22%, transparent);
  color: var(--ashell-primary);
  font-weight: 600;
}

.process-steps {
  padding: 6px 10px 8px;
  border-top: 1px solid var(--ashell-border-soft);
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.process-step {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  line-height: 1.5;
  padding: 6px 8px;
  border-radius: 4px;
  border: 1px solid var(--ashell-border-soft);
  border-left-width: 3px;
}

.process-step.step-call {
  border-left-color: var(--ashell-primary);
  background: color-mix(in srgb, var(--ashell-primary) 12%, transparent);
}

.process-step.step-ret {
  border-left-color: var(--ashell-prompt);
  background: color-mix(in srgb, var(--ashell-prompt) 12%, transparent);
}

.process-step :deep(p) {
  margin: 0 0 4px;
}

.process-step :deep(p:last-child) {
  margin-bottom: 0;
}

.process-step :deep(blockquote) {
  margin: 0 0 4px;
  padding: 2px 8px;
  border-left: 2px solid var(--ashell-primary);
  background: color-mix(in srgb, var(--ashell-primary) 18%, transparent);
  border-radius: 0 3px 3px 0;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text);
  display: inline-block;
}

.process-step :deep(blockquote p) {
  margin: 0;
}

.process-step :deep(strong) {
  color: var(--ashell-text-strong);
  font-weight: 600;
}

.process-step :deep(pre) {
  margin: 4px 0;
  padding: 6px 8px;
  border-radius: 4px;
  background: var(--ashell-terminal-bg);
  border: 1px solid var(--ashell-border-soft);
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
}

/* 同消息气泡：命令过长时折行而不是横向滚动 */
.process-step :deep(pre code) {
  display: block;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.process-step :deep(code) {
  font-family: var(--ashell-mono);
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
}

.process-step :deep(:not(pre) > code) {
  padding: 1px 4px;
  border-radius: 3px;
  background: color-mix(in srgb, var(--ashell-primary) 20%, transparent);
}

.process-step :deep(details) {
  margin: 2px 0;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
}

.process-step :deep(summary) {
  cursor: pointer;
  color: var(--ashell-text-subtle);
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  padding: 2px 0;
}

.process-step :deep(details > pre) {
  margin-top: 4px;
}

/* ── Thinking block ── */

.thinking-block {
  border: 1px solid var(--ashell-border-soft);
  border-radius: 8px;
  background: color-mix(in srgb, var(--ashell-primary) 5%, transparent);
  overflow: hidden;
}

.thinking-summary {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 5px 10px;
  cursor: pointer;
  user-select: none;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  list-style: none;
  transition: background 0.15s ease, color 0.15s ease;
}

.thinking-summary::-webkit-details-marker {
  display: none;
}

.thinking-summary::before {
  content: "▶";
  font-size: calc(9px * var(--ashell-ui-font-scale, 1));
  transition: transform 0.15s ease;
}

.thinking-block[open] .thinking-summary::before {
  transform: rotate(90deg);
}

.thinking-summary:hover {
  background: color-mix(in srgb, var(--ashell-primary) 10%, transparent);
  color: var(--ashell-text-strong);
}

.thinking-content {
  padding: 8px 10px;
  border-top: 1px solid var(--ashell-border-soft);
  font-size: calc(12.5px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
  line-height: 1.6;
}

.thinking-content :deep(p) {
  margin: 0 0 6px;
}

.thinking-content :deep(p:last-child) {
  margin-bottom: 0;
}

.thinking-content :deep(pre) {
  margin: 4px 0;
  padding: 6px 8px;
  border-radius: 4px;
  background: var(--ashell-terminal-bg);
  border: 1px solid var(--ashell-border-soft);
  overflow-x: auto;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
}

.msg.user .bubble-time {
  color: rgba(255, 255, 255, 0.6);
}

.dot {
  color: var(--ashell-text-subtle);
  letter-spacing: 2px;
}

/* ── 等待首 token 的 sparkle + 点阵（无头像，与无气泡消息区风格一致） ── */

.thinking-line {
  display: flex;
  align-items: center;
  gap: 5px;
  padding: 4px 6px;
  color: var(--ashell-text-subtle);
}

.thinking-line .dot {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--ashell-text-subtle);
  animation: blink 1.2s infinite ease-in-out;
}

.thinking-line .dot:nth-child(3) {
  animation-delay: 0.15s;
}

.thinking-line .dot:nth-child(4) {
  animation-delay: 0.3s;
}

@keyframes blink {
  0%,
  80%,
  100% {
    opacity: 0.3;
    transform: scale(0.8);
  }
  40% {
    opacity: 1;
    transform: scale(1);
  }
}

/* ── 选择题卡片（bubble.askuser 承担卡片外观） ── */

.bubble.askuser {
  border: 1px solid color-mix(in srgb, var(--ashell-primary) 40%, transparent);
  border-left: 3px solid var(--ashell-primary);
  background: color-mix(in srgb, var(--ashell-primary) 6%, var(--ashell-panel-bg-soft));
  padding: 10px 12px;
}

.askuser-head {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 8px;
}

.askuser-head-icon {
  color: var(--ashell-primary);
}

.askuser-title {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
}

.askuser-options {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.askuser-option {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  padding: 7px 10px;
  border: 1px solid var(--ashell-border);
  border-radius: 6px;
  background: var(--ashell-panel-bg);
  cursor: pointer;
  font-size: calc(12.5px * var(--ashell-ui-font-scale, 1));
  line-height: 1.4;
  color: var(--ashell-text);
  text-align: left;
  transition: border-color 0.15s ease, background 0.15s ease;
}

.askuser-option:hover:not(:disabled) {
  border-color: var(--ashell-primary);
  background: color-mix(in srgb, var(--ashell-primary) 10%, transparent);
}

.askuser-option:disabled {
  cursor: default;
  opacity: 0.6;
}

.askuser-option.chosen {
  border-color: var(--ashell-primary);
  color: var(--ashell-primary);
  font-weight: 600;
  opacity: 1;
}

.askuser-option-text {
  flex: 1;
  min-width: 0;
}

.askuser-tips {
  margin-top: 8px;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  line-height: 1.4;
  color: var(--ashell-text-subtle);
}

/* 多选题提交按钮 */
.askuser-submit {
  margin-top: 8px;
  width: 100%;
  padding: 7px 10px;
  border: none;
  border-radius: 6px;
  background: var(--ashell-primary);
  color: var(--ashell-primary-contrast, #fff);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  cursor: pointer;
  transition: opacity 0.15s ease, filter 0.15s ease;
}

.askuser-submit:hover:not(:disabled) {
  filter: brightness(1.12);
}

.askuser-submit:disabled {
  opacity: 0.4;
  cursor: default;
}

/* ── 审批卡片（bubble.approval 承担卡片外观） ── */

.bubble.approval {
  border: 1px solid color-mix(in srgb, var(--ashell-warning) 40%, transparent);
  border-left: 3px solid var(--ashell-warning);
  background: color-mix(in srgb, var(--ashell-warning) 5%, var(--ashell-panel-bg-soft));
  padding: 10px 12px;
}

.approval-head {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-bottom: 8px;
}

.approval-head-icon {
  color: var(--ashell-warning);
}

.approval-title {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
}

/* 等待中的呼吸圆点，提示卡片正等待操作 */
.approval-wait-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  margin-left: auto;
  background: var(--ashell-warning);
  animation: approval-pulse 1.4s ease-in-out infinite;
}

@keyframes approval-pulse {
  0%,
  100% {
    opacity: 0.25;
  }
  50% {
    opacity: 1;
  }
}

.approval-cmd {
  margin: 0 0 8px;
  padding: 8px;
  border-radius: 6px;
  background: var(--ashell-terminal-bg);
  font-family: var(--ashell-mono);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  line-height: 1.5;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  color: var(--ashell-text);
}

.approval-risk {
  display: flex;
  align-items: flex-start;
  gap: 5px;
  margin-bottom: 10px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  line-height: 1.45;
  color: var(--ashell-warning);
}

.approval-risk-icon {
  flex-shrink: 0;
  margin-top: 2px;
}

.approval-foot {
  display: flex;
  gap: 8px;
}

/* 等宽双按钮：一眼二选一 */
.approval-foot .approval-btn {
  flex: 1;
}

.approval-status {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  margin-left: auto;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  line-height: 1;
}

.approval-status.ok {
  color: var(--ashell-success);
}

.approval-status.no {
  color: var(--ashell-danger);
}

.approval-status.expired {
  color: var(--ashell-text-subtle);
}

/* ── Markdown inside assistant bubbles ── */

.markdown-body :deep(p) {
  margin: 0 0 6px;
}

.markdown-body :deep(p:last-child) {
  margin-bottom: 0;
}

.markdown-body :deep(pre) {
  margin: 6px 0;
  padding: 8px;
  border-radius: 4px;
  background: var(--ashell-terminal-bg);
}

/* 长命令/长 token 自动折行，避免横向滚动条 */
.markdown-body :deep(pre code) {
  display: block;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.markdown-body :deep(code) {
  font-family: var(--ashell-mono);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
}

.markdown-body :deep(:not(pre) > code) {
  padding: 1px 4px;
  border-radius: 3px;
  background: color-mix(in srgb, var(--ashell-primary) 15%, transparent);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
}

.markdown-body :deep(.code-lang) {
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  margin-bottom: 4px;
}

/* 代码块容器 + 悬停复现的复制按钮（span 实现，见 codeHighlightExtension） */
.markdown-body :deep(.code-block) {
  position: relative;
}

.markdown-body :deep(.code-copy-btn) {
  position: absolute;
  top: 22px;
  right: 6px;
  padding: 2px 6px;
  font-size: calc(13px * var(--ashell-ui-font-scale, 1));
  line-height: 1;
  border-radius: 4px;
  color: var(--ashell-text-subtle);
  background: var(--ashell-bg-elevated, rgba(128, 128, 128, 0.15));
  border: 1px solid var(--ashell-border-soft, rgba(128, 128, 128, 0.25));
  cursor: pointer;
  opacity: 0;
  transition: opacity 0.12s ease;
  user-select: none;
}

.markdown-body :deep(.code-block:hover) .code-copy-btn {
  opacity: 1;
}

.markdown-body :deep(.code-copy-btn:hover) {
  color: var(--ashell-text-strong);
  border-color: var(--ashell-border);
}

.markdown-body :deep(blockquote) {
  margin: 6px 0;
  padding: 4px 10px;
  border-left: 3px solid var(--ashell-primary);
  color: var(--ashell-text-muted);
}

.markdown-body :deep(ul) {
  margin: 4px 0;
  padding-left: 20px;
  list-style: disc outside;
}

.markdown-body :deep(ol) {
  margin: 4px 0;
  padding-left: 20px;
  list-style: decimal outside;
}

.markdown-body :deep(li) {
  margin: 2px 0;
}

.markdown-body :deep(strong) {
  color: var(--ashell-text-strong);
}

.markdown-body :deep(a) {
  color: var(--ashell-primary-hover);
  text-decoration: none;
}

.markdown-body :deep(a:hover) {
  text-decoration: underline;
}

.markdown-body :deep(details) {
  margin: 4px 0;
}

.markdown-body :deep(summary) {
  cursor: pointer;
  color: var(--ashell-text-subtle);
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
}

.markdown-body :deep(hr) {
  border: none;
  border-top: 1px solid var(--ashell-border-soft);
  margin: 8px 0;
}

.markdown-body :deep(table) {
  border-collapse: collapse;
  margin: 6px 0;
}

.markdown-body :deep(th),
.markdown-body :deep(td) {
  border: 1px solid var(--ashell-border);
  padding: 4px 8px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
}

/* ── Composer ── */

.composer-bar {
  display: flex;
  align-items: center;
  padding: 6px 16px;
  border-top: 1px solid var(--ashell-border-soft);
  flex-shrink: 0;
}

/* composer 工具栏 tiny 按钮（模型/常用语）：全局 8px 圆角
   落在近方形小按钮上呈椭圆感，统一收窄为 4px 的方正观感 */
.composer-bar :deep(.n-button--tiny-type) {
  border-radius: 4px;
}

.model-pill-text {
  display: inline-flex;
  align-items: center;
}

.pill-provider {
  color: var(--ashell-text-subtle, rgba(255, 255, 255, 0.5));
  white-space: nowrap;
}

.pill-sep {
  margin: 0 4px;
  opacity: 0.4;
}

.pill-model {
  white-space: nowrap;
  font-weight: 500;
}

.process-stop {
  flex-basis: 100%;
  display: flex;
  justify-content: center;
  padding-top: 4px;
}

.composer {
  display: flex;
  align-items: flex-end;
  gap: 8px;
  padding: 4px 16px 16px;
  flex-shrink: 0;
}

.settings-hint {
  padding: 8px 12px;
  margin-top: 4px;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle, rgba(255, 255, 255, 0.55));
  background: var(--ashell-border-soft, rgba(255, 255, 255, 0.06));
  border-radius: 6px;
}

/* ── Quick phrases panel ── */

/* 发送快捷键切换按钮与选项面板 */
.sendkey-label {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-muted);
}

.sendkey-panel {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.sendkey-option {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 7px 8px;
  border: none;
  border-radius: 6px;
  background: transparent;
  cursor: pointer;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text);
  text-align: left;
}

.sendkey-option:hover {
  background: color-mix(in srgb, var(--ashell-primary) 12%, transparent);
}

.sendkey-option.active {
  color: var(--ashell-primary);
  font-weight: 600;
}

.phrases-panel {
  max-height: 300px;
  overflow-y: auto;
}

.phrases-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 4px 8px 8px;
  border-bottom: 1px solid var(--ashell-border-soft);
  margin-bottom: 4px;
}

.phrases-title {
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  font-weight: 600;
  color: var(--ashell-text-strong);
}

.phrases-clear-btn {
  border: none;
  background: transparent;
  cursor: pointer;
  font-size: calc(11px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  padding: 2px 6px;
  border-radius: 4px;
  transition: color 0.15s ease, background 0.15s ease;
}

.phrases-clear-btn:hover {
  color: var(--ashell-danger);
  background: color-mix(in srgb, var(--ashell-danger) 12%, transparent);
}

.phrases-clear-btn.confirming {
  color: var(--ashell-danger);
  font-weight: 600;
}

.phrases-empty {
  text-align: center;
  font-size: calc(12px * var(--ashell-ui-font-scale, 1));
  color: var(--ashell-text-subtle);
  padding: 16px 0;
}

.phrases-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.phrase-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: 6px;
  transition: background 0.15s ease;
}

.phrase-item:hover {
  background: color-mix(in srgb, var(--ashell-primary) 12%, transparent);
}

.phrase-text {
  flex: 1;
  font-size: calc(12.5px * var(--ashell-ui-font-scale, 1));
  line-height: 1.4;
  color: var(--ashell-text);
  cursor: pointer;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.phrase-del {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border: none;
  border-radius: 4px;
  background: transparent;
  cursor: pointer;
  color: var(--ashell-text-subtle);
  opacity: 0;
  transition: opacity 0.15s ease, color 0.15s ease, background 0.15s ease;
  padding: 0;
}

.phrase-item:hover .phrase-del {
  opacity: 1;
}

.phrase-del:hover {
  background: color-mix(in srgb, var(--ashell-danger) 20%, transparent);
  color: var(--ashell-danger);
}
</style>
