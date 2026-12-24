/* ============================================================
   AShell Agent CLI 文档共用脚本
   双语 / 版本切换 / 代码高亮与复制 / 目录与 scroll-spy / 移动导航
   ============================================================ */
(function () {
  "use strict";

  var DICT = {
    zh: {
      "skip": "跳到主要内容",
      "nav.features": "功能介绍",
      "nav.webserver": "Web 服务器",
      "nav.cli": "Agent CLI",
      "nav.download": "下载",
      "nav.build": "源码构建",
      "nav.menu": "菜单",
      "banner.dev.tag": "开发版",
      "banner.dev.text": "正在查看 dev 分支文档，包含尚未随正式版发布的新命令与参数。",
      "banner.dev.action": "切换到 v0.12.1 稳定版 →",
      "banner.stable.tag": "稳定版 v0.12.1",
      "banner.stable.text": "正在查看 v0.12.1 正式版可用命令；标记为开发版的新能力已隐藏。",
      "banner.stable.action": "查看最新开发版 →",
      "version.label": "文档版本",
      "version.dev": "开发分支 dev（最新能力）",
      "version.stable": "稳定版 v0.12.1（当前 Release）",
      "footer.desc": "现代化跨平台终端 / SSH 客户端",
      "footer.made": "以 Tauri 2 + Vue 3 构建",
      "copy": "复制",
      "copied": "已复制 ✓",
      "toc.title": "本页目录",
      "toc.back": "回到顶部 ↑",
      "mobile.toc": "文档导航",
      "mobile.ref": "命令参考 →",
      "mobile.guide": "CLI 指南 →",
      "sidebar.close": "收起导航 ✕",
      "side.guide": "指南",
      "side.ref": "命令参考",
      "side.resources": "相关资源",
      "side.overview": "概览与架构",
      "side.install": "安装与前提",
      "side.auth": "凭据与权限",
      "side.quickstart": "快速开始",
      "side.conventions": "通用规则与帮助",
      "side.mcp": "MCP 服务端",
      "side.troubleshooting": "错误与排障",
      "side.allRef": "完整命令参考",
      "side.mcpTools": "MCP 工具参考",
      "side.globalOpts": "全局参数",
      "side.exitCodes": "退出码与错误",
      "side.githubReadme": "仓库 README",
      "side.skill": "Agent 技能 (SKILL.md)",
      "side.releases": "Releases 下载",
      "side.issues": "反馈问题 (Issues)",
      "side.newBadge": "新",
      "ref.moreHelpTitle": "更多帮助",
      "ref.moreHelpDesc": "CLI 内置了完整的帮助信息；遇到参数问题时，先在终端运行：",
      "backTop": "回到顶部",
      "ref.required": "必填",
      "ref.default": "默认值",
      "ref.choices": "可选值",
      "ref.env": "环境变量",
      "ref.conflicts": "互斥项",
      "ref.aliases": "别名",
      "ref.examples": "使用示例",
      "ref.positionals": "位置参数",
      "ref.positionalsDesc": "按命令行出现顺序传入的位置参数。",
      "ref.options": "选项",
      "ref.optionsDesc": "该子命令专属选项，请写在子命令名称之后；只有 --server / --token / --global-token / --json 可放在子命令前后。",
      "ref.permission": "所需权限",
      "ref.globalToken": "仅全局令牌",
      "ref.anyToken": "Agent 令牌或全局令牌",
      "ref.nextVersion": "下一版本",
      "ref.stableVersion": "v0.12.1 可用",
      "ref.shownCount": "当前显示 {n} / {total} 个子命令 · {tools} 个 MCP 工具",
      "ref.searchPlaceholder": "搜索子命令、--option 或参数说明…",
      "ref.expandAll": "展开示例",
      "ref.collapseAll": "收起示例",
      "ref.expandDetails": "展开全部详情",
      "ref.collapseDetails": "收起全部详情",
      "ref.clear": "清空",
      "ref.empty": "没有匹配的子命令或参数。试试清空搜索，或切换到开发版查看全部命令。",
      "ref.searchingInStable": "稳定版模式下仅搜索 v0.12.1 可用内容。"
    },
    en: {
      "skip": "Skip to content",
      "nav.features": "Features",
      "nav.webserver": "Web Server",
      "nav.cli": "Agent CLI",
      "nav.download": "Download",
      "nav.build": "Build",
      "nav.menu": "Menu",
      "banner.dev.tag": "DEV",
      "banner.dev.text": "You are viewing docs for the dev branch, including commands and options not yet shipped in a stable release.",
      "banner.dev.action": "Switch to stable v0.12.1 →",
      "banner.stable.tag": "Stable v0.12.1",
      "banner.stable.text": "You are viewing commands available in the v0.12.1 release. Development-only capabilities are hidden.",
      "banner.stable.action": "View latest dev docs →",
      "version.label": "Doc version",
      "version.dev": "dev branch (latest features)",
      "version.stable": "Stable v0.12.1 (current release)",
      "footer.desc": "A modern cross-platform terminal / SSH client",
      "footer.made": "Built with Tauri 2 + Vue 3",
      "copy": "Copy",
      "copied": "Copied ✓",
      "toc.title": "On this page",
      "toc.back": "Back to top ↑",
      "mobile.toc": "Docs menu",
      "mobile.ref": "Command reference →",
      "mobile.guide": "CLI guide →",
      "sidebar.close": "Close navigation ✕",
      "side.guide": "Guide",
      "side.ref": "Command reference",
      "side.resources": "Resources",
      "side.overview": "Overview & architecture",
      "side.install": "Install & prerequisites",
      "side.auth": "Credentials & permissions",
      "side.quickstart": "Quick start",
      "side.conventions": "Conventions & help",
      "side.mcp": "MCP server",
      "side.troubleshooting": "Errors & troubleshooting",
      "side.allRef": "Full command reference",
      "side.mcpTools": "MCP tools reference",
      "side.globalOpts": "Global options",
      "side.exitCodes": "Exit codes & errors",
      "side.githubReadme": "Repository README",
      "side.skill": "Agent skill (SKILL.md)",
      "side.releases": "Releases download",
      "side.issues": "Report an issue",
      "side.newBadge": "new",
      "ref.moreHelpTitle": "More help",
      "ref.moreHelpDesc": "Built-in help is always available in your terminal. For any flag or subcommand, run:",
      "backTop": "Back to top",
      "ref.required": "Required",
      "ref.default": "Default",
      "ref.choices": "Possible choices",
      "ref.env": "Env",
      "ref.conflicts": "Conflicts with",
      "ref.aliases": "Aliases",
      "ref.examples": "Examples",
      "ref.positionals": "Positional arguments",
      "ref.positionalsDesc": "Arguments passed by position, in command-line order.",
      "ref.options": "Options",
      "ref.optionsDesc": "Options specific to this subcommand; pass them after the subcommand name. Only --server / --token / --global-token / --json work on either side.",
      "ref.permission": "Permission",
      "ref.globalToken": "Global token only",
      "ref.anyToken": "Agent or global token",
      "ref.nextVersion": "Next release",
      "ref.stableVersion": "In v0.12.1",
      "ref.shownCount": "Showing {n} / {total} subcommands · {tools} MCP tools",
      "ref.searchPlaceholder": "Search subcommands, --options, or descriptions…",
      "ref.expandAll": "Expand examples",
      "ref.collapseAll": "Collapse examples",
      "ref.expandDetails": "Expand all details",
      "ref.collapseDetails": "Collapse all details",
      "ref.clear": "Clear",
      "ref.empty": "No matching subcommands or options. Clear the search, or switch to the dev docs to see all commands.",
      "ref.searchingInStable": "Stable mode only searches content available in v0.12.1."
    }
  };

  var LANG_KEY = "ashell-lang";
  var VERSION_KEY = "ashell-cli-doc-version";
  var lang = "zh";
  var version = "dev";
  var pageRender = null;
  var tocProvider = null;
  var preserveOnRender = false;
  var initialized = false;
  var scrollTicking = false;

  function esc(value) {
    return String(value == null ? "" : value)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  }

  function t(key) {
    var dict = DICT[lang] || DICT.zh;
    if (dict[key] != null) return dict[key];
    return DICT.zh[key] != null ? DICT.zh[key] : key;
  }

  function pick(obj, key) {
    if (!obj) return "";
    var val = obj[lang === "en" ? "en" : "zh"];
    return val != null ? val : obj.zh || obj[0] || "";
  }

  function readStorage(key) {
    try { return localStorage.getItem(key); } catch (e) { return null; }
  }

  function writeStorage(key, val) {
    try { localStorage.setItem(key, val); } catch (e) { /* ignore */ }
  }

  function parseVersion(raw) {
    if (raw === "stable" || raw === "v0.12.1" || raw === "release") return "stable";
    if (raw === "dev" || raw === "latest") return "dev";
    return null;
  }

  function initLang() {
    var saved = readStorage(LANG_KEY);
    if (saved === "zh" || saved === "en") return saved;
    return (navigator.language || "").toLowerCase().indexOf("zh") === 0 ? "zh" : "en";
  }

  function initVersion() {
    var params = new URLSearchParams(window.location.search);
    var fromUrl = parseVersion(params.get("version"));
    if (fromUrl) return fromUrl;
    return parseVersion(readStorage(VERSION_KEY)) || "stable";
  }

  /* ---------- 轻量语法高亮（先 token 化再转义，避免破坏标签） ---------- */
  var BASH_RE = /("(?:\\[\s\S]|[^"\\])*"|'[^']*')|(#[^\n]*)|(--[A-Za-z0-9][\w-]*|-[A-Za-z]\b)|(\b(?:ashell-cli|ashell-server|docker|curl|tar|mkdir|chmod|export|printf|cat|cd|cp|mv|source|claude|npm|cargo|Invoke-WebRequest|Out-File|Expand-Archive)\b)|(\b\d+(?:\.\d+)?\b)/g;
  var JSON_RE = /("(?:\\[\s\S]|[^"\\])*")(\s*:)?|(\b(?:true|false|null)\b)|(-?\b\d+(?:\.\d+)?\b)/g;

  function highlight(code, language) {
    var text = String(code).replace(/^\n+|\s+$/g, "");
    if (language === "text" || language === "plain") return esc(text);
    var re = language === "json" ? new RegExp(JSON_RE.source, "g") : new RegExp(BASH_RE.source, "g");
    var out = "";
    var last = 0;
    var m;
    while ((m = re.exec(text)) !== null) {
      out += esc(text.slice(last, m.index));
      if (language === "json") {
        if (m[1] && m[2]) out += '<span class="tok-flag">' + esc(m[1]) + "</span>" + esc(m[2]);
        else if (m[1]) out += '<span class="tok-str">' + esc(m[1]) + "</span>";
        else if (m[3]) out += '<span class="tok-kw">' + esc(m[3]) + "</span>";
        else if (m[4]) out += '<span class="tok-num">' + esc(m[4]) + "</span>";
      } else {
        if (m[1]) out += '<span class="tok-str">' + esc(m[1]) + "</span>";
        else if (m[2]) out += '<span class="tok-comment">' + esc(m[2]) + "</span>";
        else if (m[3]) out += '<span class="tok-flag">' + esc(m[3]) + "</span>";
        else if (m[4]) out += '<span class="tok-cmd">' + esc(m[4]) + "</span>";
        else if (m[5]) out += '<span class="tok-num">' + esc(m[5]) + "</span>";
      }
      last = re.lastIndex;
    }
    out += esc(text.slice(last));
    return out;
  }

  /* ---------- 增强手写 HTML 中的代码块 ---------- */
  function buildBar(langKey, title) {
    return '<div class="code-block__bar">'
      + '<span class="code-block__dot code-block__dot--r" aria-hidden="true"></span>'
      + '<span class="code-block__dot code-block__dot--y" aria-hidden="true"></span>'
      + '<span class="code-block__dot code-block__dot--g" aria-hidden="true"></span>'
      + '<span class="code-block__title">' + esc(title || "shell") + "</span>"
      + '<span class="code-block__lang">' + esc(langKey || "bash") + "</span>"
      + '<button class="code-block__copy js-copy" type="button">' + esc(t("copy")) + "</button>"
      + "</div>";
  }

  function enhanceCodeBlocks(root) {
    var scope = root || document;
    var blocks = scope.querySelectorAll(".code-block");
    for (var i = 0; i < blocks.length; i++) {
      (function (block) {
        var codeEl = block.querySelector("pre code");
        if (!codeEl) return;
        var raw = codeEl.getAttribute("data-raw-code");
        if (raw == null) {
          raw = codeEl.textContent.replace(/^\n+/, "").replace(/\s+$/, "");
          codeEl.setAttribute("data-raw-code", raw);
        }
        var language = block.getAttribute("data-lang") || "bash";
        var title = block.getAttribute("data-title-" + (lang === "en" ? "en" : "zh"))
          || block.getAttribute("data-title") || language;
        if (!block.querySelector(".code-block__bar")) {
          block.insertAdjacentHTML("afterbegin", buildBar(language, title));
        } else {
          var titleEl = block.querySelector(".code-block__title");
          var copyBtn = block.querySelector(".code-block__copy");
          if (titleEl) titleEl.textContent = title;
          if (copyBtn) {
            copyBtn.textContent = t("copy");
            copyBtn.classList.remove("is-copied");
          }
        }
        if (!block.hasAttribute("data-enhanced")) {
          codeEl.innerHTML = highlight(raw, language);
          block.setAttribute("data-enhanced", "1");
        }
      })(blocks[i]);
    }
  }

  function codeBlock(code, opts) {
    opts = opts || {};
    var language = opts.lang || "bash";
    var title = opts.title || language;
    var clean = String(code).replace(/^\n+|\s+$/g, "");
    return '<div class="code-block" data-enhanced="1" data-lang="' + esc(language) + '" data-title="' + esc(title) + '">'
      + buildBar(language, title)
      + '<pre><code data-raw-code="' + esc(clean) + '">' + highlight(clean, language) + "</code></pre>"
      + "</div>";
  }

  var ICONS = {
    info: '<circle cx="12" cy="12" r="10"/><line x1="12" y1="16" x2="12" y2="12"/><line x1="12" y1="8" x2="12.01" y2="8"/>',
    tip: '<path d="M9 18h6"/><path d="M10 22h4"/><path d="M15.09 14c.18-.98.65-1.74 1.41-2.5A4.65 4.65 0 0 0 18 8 6 6 0 0 0 6 8c0 1 .23 2.23 1.5 3.5A4.61 4.61 0 0 1 8.91 14"/>',
    warn: '<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3Z"/><line x1="12" y1="9" x2="12" y2="13"/><line x1="12" y1="17" x2="12.01" y2="17"/>',
    danger: '<circle cx="12" cy="12" r="10"/><line x1="12" y1="8" x2="12" y2="12"/><line x1="12" y1="16" x2="12.01" y2="16"/>'
  };

  function callout(type, title, html) {
    type = ICONS[type] ? type : "info";
    var cls = type === "info" ? "" : " callout--" + type;
    return '<div class="callout' + cls + '" role="note">'
      + '<svg class="callout__icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + ICONS[type] + "</svg>"
      + '<div class="callout__body"><strong class="callout__title">' + esc(title) + "</strong>" + html + "</div></div>";
  }

  /* ---------- 跨页链接携带版本参数 ---------- */
  function versionedHref(base) {
    var hashIdx = base.indexOf("#");
    var hash = hashIdx >= 0 ? base.slice(hashIdx) : "";
    var head = hashIdx >= 0 ? base.slice(0, hashIdx) : base;
    var qIdx = head.indexOf("?");
    var pathname = qIdx >= 0 ? head.slice(0, qIdx) : head;
    var params = new URLSearchParams(qIdx >= 0 ? head.slice(qIdx + 1) : "");
    params.delete("version");
    params.set("version", version);
    var qs = params.toString();
    return pathname + (qs ? "?" + qs : "") + hash;
  }

  function updateCrossLinks() {
    var nodes = document.querySelectorAll("[data-doc-link]");
    for (var i = 0; i < nodes.length; i++) {
      var base = nodes[i].getAttribute("data-doc-link");
      nodes[i].setAttribute("href", versionedHref(base));
    }
    var ghBase = version === "stable"
      ? "https://github.com/vcqr/ashell/blob/v0.12.1/"
      : "https://github.com/vcqr/ashell/blob/dev/";
    var ghLinks = document.querySelectorAll("[data-gh-path]");
    for (var j = 0; j < ghLinks.length; j++) {
      ghLinks[j].setAttribute("href", ghBase + ghLinks[j].getAttribute("data-gh-path"));
    }
  }

  /* ---------- 页面目录 ---------- */
  function renderToc() {
    var list = document.getElementById("pageTocList");
    if (!list || !tocProvider) return;
    var items = tocProvider(lang, version) || [];
    var html = "";
    for (var i = 0; i < items.length; i++) {
      var it = items[i];
      var cls = [];
      if (it.sub) cls.push("is-sub");
      if (it.mono) cls.push("is-mono");
      html += '<li><a href="#' + esc(it.id) + '" data-toc-target="' + esc(it.id) + '"'
        + (cls.length ? ' class="' + cls.join(" ") + '"' : "") + ">"
        + esc(it.label) + "</a></li>";
    }
    list.innerHTML = html;
    syncActiveLinks();
  }

  function updateActiveClass(ids) {
    var links = document.querySelectorAll("[data-toc-target], .docs-sidebar a[href^='#'], .docs-sidebar a[data-scroll-spy]");
    for (var i = 0; i < links.length; i++) {
      var id = links[i].getAttribute("data-toc-target")
        || (links[i].getAttribute("href") || "").replace(/^#/, "");
      if (!id) continue;
      var isActive = ids.indexOf(id) !== -1;
      links[i].classList.toggle("is-active", isActive);
      if (isActive && links[i].closest(".side-group")) {
        // 只高亮直接对应项
      }
    }
  }

  function isRefPage() {
    return document.body.classList.contains("ref-page");
  }

  function scrollOffset() {
    if (isRefPage()) return window.innerWidth <= 960 ? 285 : 250;
    return window.innerWidth <= 960 ? 155 : 100;
  }

  function syncActiveLinks() {
    var links = document.querySelectorAll("#pageTocList a[data-toc-target]");
    var anchorOffset = scrollOffset();
    var line = window.scrollY + anchorOffset;
    var bestId = null;
    var bestTop = -Infinity;
    var seen = {};
    for (var i = 0; i < links.length; i++) {
      var id = links[i].getAttribute("data-toc-target");
      if (seen[id]) continue;
      seen[id] = true;
      var el = document.getElementById(id);
      if (!el || el.offsetParent === null) continue;
      var top = el.getBoundingClientRect().top + window.scrollY;
      if (top <= line && top > bestTop) {
        bestTop = top;
        bestId = id;
      }
    }
    if (!bestId) {
      for (var j = 0; j < links.length; j++) {
        var id2 = links[j].getAttribute("data-toc-target");
        var el2 = document.getElementById(id2);
        if (el2 && el2.offsetParent !== null) { bestId = id2; break; }
      }
    }
    updateActiveClass(bestId ? [bestId] : []);
  }

  function onScroll() {
    var nav = document.getElementById("nav");
    if (nav) nav.classList.toggle("is-scrolled", window.scrollY > 8);
    var btt = document.getElementById("backToTopFloat");
    if (btt) btt.classList.toggle("is-visible", window.scrollY > 560);
    if (!scrollTicking) {
      scrollTicking = true;
      requestAnimationFrame(function () {
        scrollTicking = false;
        syncActiveLinks();
      });
    }
  }

  /* ---------- 语言与版本应用 ---------- */
  function updateChrome() {
    document.documentElement.lang = lang === "zh" ? "zh-CN" : "en";
    document.body.setAttribute("data-lang", lang);
    document.body.setAttribute("data-version", version);

    var body = document.body;
    var title = lang === "en" ? body.getAttribute("data-title-en") : body.getAttribute("data-title-zh");
    if (title) document.title = title;
    var desc = lang === "en" ? body.getAttribute("data-desc-en") : body.getAttribute("data-desc-zh");
    var descMeta = document.querySelector('meta[name="description"]');
    if (desc && descMeta) descMeta.setAttribute("content", desc);

    var dict = DICT[lang];
    var nodes = document.querySelectorAll("[data-i18n]");
    for (var i = 0; i < nodes.length; i++) {
      var key = nodes[i].getAttribute("data-i18n");
      if (dict[key] != null) nodes[i].textContent = dict[key];
    }
    var htmlNodes = document.querySelectorAll("[data-i18n-html]");
    for (var h = 0; h < htmlNodes.length; h++) {
      var hkey = htmlNodes[h].getAttribute("data-i18n-html");
      if (dict[hkey] != null) htmlNodes[h].innerHTML = dict[hkey];
    }
    var ph = document.querySelectorAll("[data-i18n-placeholder]");
    for (var p = 0; p < ph.length; p++) {
      var pkey = ph[p].getAttribute("data-i18n-placeholder");
      if (dict[pkey] != null) ph[p].setAttribute("placeholder", dict[pkey]);
    }
    var aria = document.querySelectorAll("[data-i18n-aria]");
    for (var a = 0; a < aria.length; a++) {
      var akey = aria[a].getAttribute("data-i18n-aria");
      if (dict[akey] != null) aria[a].setAttribute("aria-label", dict[akey]);
    }

    var zhBlocks = document.querySelectorAll(".lang-zh");
    for (var z = 0; z < zhBlocks.length; z++) zhBlocks[z].hidden = lang !== "zh";
    var enBlocks = document.querySelectorAll(".lang-en");
    for (var e = 0; e < enBlocks.length; e++) enBlocks[e].hidden = lang !== "en";

    var versionOnly = document.querySelectorAll("[data-only-version]");
    for (var v = 0; v < versionOnly.length; v++) {
      versionOnly[v].hidden = versionOnly[v].getAttribute("data-only-version") !== version;
    }

    var langLabel = document.getElementById("langLabel");
    var langThumb = document.getElementById("langThumb");
    var langToggle = document.getElementById("langToggle");
    if (langLabel) langLabel.textContent = lang === "zh" ? "EN" : "中";
    if (langThumb) langThumb.textContent = lang === "zh" ? "中" : "E";
    if (langToggle) {
      langToggle.classList.toggle("is-en", lang === "en");
      langToggle.classList.toggle("is-zh", lang === "zh");
    }

    var banner = document.getElementById("versionBanner");
    if (banner) {
      banner.classList.toggle("is-stable", version === "stable");
      var tag = banner.querySelector("[data-banner-tag]");
      var txt = banner.querySelector("[data-banner-text]");
      var act = banner.querySelector("[data-banner-action]");
      if (tag) tag.textContent = t(version === "stable" ? "banner.stable.tag" : "banner.dev.tag");
      if (txt) txt.textContent = t(version === "stable" ? "banner.stable.text" : "banner.dev.text");
      if (act) {
        act.textContent = t(version === "stable" ? "banner.stable.action" : "banner.dev.action");
        act.setAttribute("data-set-version", version === "stable" ? "dev" : "stable");
      }
    }
    var selects = document.querySelectorAll(".docs-version-select");
    for (var s = 0; s < selects.length; s++) selects[s].value = version;

    var data = window.ASHELL_CLI_DATA;
    if (data) {
      var cmds = data.commands.filter(function (c) { return version === "dev" || c.since !== "dev"; }).length;
      var tools = data.mcpTools.filter(function (m) { return version === "dev" || m.since !== "dev"; }).length;
      var totalCmds = data.commands.length;
      var countNodes = document.querySelectorAll("[data-count-commands]");
      for (var c = 0; c < countNodes.length; c++) countNodes[c].textContent = cmds;
      var toolNodes = document.querySelectorAll("[data-count-mcp]");
      for (var m2 = 0; m2 < toolNodes.length; m2++) toolNodes[m2].textContent = tools;
      var statNodes = document.querySelectorAll("[data-stable-cmd-count]");
      for (var sc = 0; sc < statNodes.length; sc++) statNodes[sc].textContent = totalCmds;
    }

    updateCrossLinks();
    enhanceCodeBlocks(document);
  }

  function findAnchorBeforeRender() {
    var offset = window.scrollY + 130;
    var candidates = document.querySelectorAll(".docs-main section[id], .docs-main article[id], .docs-main .ref-command[id]");
    var current = null;
    for (var i = 0; i < candidates.length; i++) {
      var el = candidates[i];
      if (el.offsetParent === null) continue;
      var top = el.getBoundingClientRect().top + window.scrollY;
      if (top <= offset) current = el.id;
      else break;
    }
    return current || (location.hash ? location.hash.slice(1) : null);
  }

  function withoutSmooth(fn) {
    var root = document.documentElement;
    var prev = root.style.scrollBehavior;
    root.style.scrollBehavior = "auto";
    try { fn(); } finally {
      root.style.scrollBehavior = prev;
    }
  }

  function jumpToElement(el) {
    withoutSmooth(function () { el.scrollIntoView({ block: "start", behavior: "auto" }); });
  }

  function applyAll(opts) {
    opts = opts || {};
    var keepId = opts.keepPosition ? findAnchorBeforeRender() : null;
    var keepY = window.scrollY;
    updateChrome();
    if (pageRender) pageRender(lang, version);
    updateCrossLinks();
    enhanceCodeBlocks(document);
    renderToc();
    if (opts.keepPosition) {
      requestAnimationFrame(function () {
        var target = keepId && document.getElementById(keepId);
        if (target && target.offsetParent !== null) {
          var margin = scrollOffset();
          var top = target.getBoundingClientRect().top + window.scrollY - margin;
          withoutSmooth(function () { window.scrollTo(0, Math.max(0, top)); });
        } else {
          withoutSmooth(function () { window.scrollTo(0, keepY); });
        }
      });
    }
  }

  function setLanguage(next) {
    if (next !== "zh" && next !== "en") return;
    lang = next;
    writeStorage(LANG_KEY, lang);
    applyAll({ keepPosition: true });
  }

  function setVersion(next, opts) {
    next = parseVersion(next);
    if (!next) return;
    version = next;
    writeStorage(VERSION_KEY, version);
    var url = new URL(window.location.href);
    if (version === "stable") url.searchParams.set("version", "stable");
    else url.searchParams.delete("version");
    try { history.replaceState(null, "", url.pathname + url.search + url.hash); } catch (e) { }
    applyAll({ keepPosition: opts && opts.keepPosition !== false });
  }

  function closeSidebar() {
    var sidebar = document.getElementById("docsSidebar");
    var backdrop = document.getElementById("sidebarBackdrop");
    var btn = document.getElementById("docsMenuBtn");
    if (sidebar) sidebar.classList.remove("is-open");
    if (backdrop) backdrop.classList.remove("is-open");
    if (btn) btn.setAttribute("aria-expanded", "false");
  }

  function openSidebar() {
    var sidebar = document.getElementById("docsSidebar");
    var backdrop = document.getElementById("sidebarBackdrop");
    var btn = document.getElementById("docsMenuBtn");
    if (sidebar) sidebar.classList.add("is-open");
    if (backdrop) backdrop.classList.add("is-open");
    if (btn) btn.setAttribute("aria-expanded", "true");
  }

  /* ---------- 剪贴板 ---------- */
  function fallbackCopy(text, done) {
    var ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    try { document.execCommand("copy"); } catch (e) { }
    document.body.removeChild(ta);
    done();
  }

  function handleCopy(btn) {
    var text = btn.getAttribute("data-copy-text") || "";
    var targetId = btn.getAttribute("data-copy-target");
    if (targetId) {
      var target = document.getElementById(targetId);
      if (target) text = target.textContent;
    } else {
      var block = btn.closest(".code-block, .usage-box");
      if (block) {
        var codeEl = block.querySelector("[data-raw-code], pre code, code");
        if (codeEl) text = codeEl.getAttribute("data-raw-code") || codeEl.textContent;
      }
    }
    if (!text) return;
    function done() {
      var original = btn.getAttribute("data-label-original");
      if (!original) {
        original = btn.textContent;
        btn.setAttribute("data-label-original", original);
      }
      btn.textContent = t("copied");
      btn.classList.add("is-copied");
      setTimeout(function () {
        btn.textContent = btn.getAttribute("data-reset-label") || original;
        btn.classList.remove("is-copied");
      }, 1800);
    }
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done, function () { fallbackCopy(text, done); });
    } else {
      fallbackCopy(text, done);
    }
  }

  function bindEvents() {
    var langToggle = document.getElementById("langToggle");
    if (langToggle) langToggle.addEventListener("click", function () { setLanguage(lang === "zh" ? "en" : "zh"); });

    var burger = document.getElementById("navBurger");
    var navLinks = document.getElementById("navLinks");
    if (burger && navLinks) {
      burger.addEventListener("click", function () {
        var open = navLinks.classList.toggle("is-open");
        burger.classList.toggle("is-open", open);
        burger.setAttribute("aria-expanded", open ? "true" : "false");
      });
      navLinks.addEventListener("click", function (e) {
        if (e.target.closest("a")) {
          navLinks.classList.remove("is-open");
          burger.classList.remove("is-open");
          burger.setAttribute("aria-expanded", "false");
        }
      });
    }

    document.addEventListener("click", function (e) {
      var copyBtn = e.target.closest(".js-copy, .copy-btn");
      if (copyBtn) {
        handleCopy(copyBtn);
        return;
      }
      var verBtn = e.target.closest("[data-set-version]");
      if (verBtn) {
        setVersion(verBtn.getAttribute("data-set-version"));
        return;
      }
      var anchor = e.target.closest(".anchor-link, .arg-anchor");
      if (anchor) {
        var href = anchor.getAttribute("href") || "";
        if (href.charAt(0) === "#") {
          e.preventDefault();
          var targetEl = document.getElementById(href.slice(1));
          if (targetEl) jumpToElement(targetEl);
          try { history.pushState(null, "", href); } catch (err) { }
        }
        return;
      }
      var tocLink = e.target.closest(".page-toc a[href^='#'], .docs-sidebar a[href^='#'], a.mobile-toc-link[href^='#']");
      if (tocLink) {
        closeSidebar();
      } else if (e.target.closest(".docs-sidebar a[href]")) {
        closeSidebar();
      }
    });

    var menuBtn = document.getElementById("docsMenuBtn");
    if (menuBtn) menuBtn.addEventListener("click", function () {
      var sidebar = document.getElementById("docsSidebar");
      if (sidebar && sidebar.classList.contains("is-open")) closeSidebar();
      else openSidebar();
    });
    var closeBtn = document.getElementById("sidebarCloseBtn");
    if (closeBtn) closeBtn.addEventListener("click", closeSidebar);
    var backdrop = document.getElementById("sidebarBackdrop");
    if (backdrop) backdrop.addEventListener("click", closeSidebar);

    document.addEventListener("keydown", function (e) {
      if (e.key === "Escape") closeSidebar();
      if (e.key === "/" && !e.ctrlKey && !e.metaKey && !e.altKey) {
        var tag = (e.target && e.target.tagName || "").toLowerCase();
        if (tag === "input" || tag === "textarea" || tag === "select" || (e.target && e.target.isContentEditable)) return;
        var search = document.getElementById("refSearch");
        if (search) {
          e.preventDefault();
          search.focus();
          search.select();
        }
      }
    });

    var selects = document.querySelectorAll(".docs-version-select");
    for (var i = 0; i < selects.length; i++) {
      selects[i].addEventListener("change", function (e) { setVersion(e.target.value); });
    }

    window.addEventListener("scroll", onScroll, { passive: true });
    window.addEventListener("resize", onScroll, { passive: true });
    window.addEventListener("popstate", function () {
      var params = new URLSearchParams(window.location.search);
      version = parseVersion(params.get("version")) || "stable";
      applyAll({ keepPosition: false });
    });

    var btt = document.getElementById("backToTopFloat");
    if (btt) btt.addEventListener("click", function () {
      window.scrollTo({ top: 0, behavior: "smooth" });
    });
  }

  function scrollToInitialHash() {
    if (!location.hash) return;
    var id;
    try { id = decodeURIComponent(location.hash.slice(1)); } catch (e) { id = location.hash.slice(1); }
    var attempt = function (n) {
      var el = document.getElementById(id);
      if (el && el.offsetParent !== null) {
        jumpToElement(el);
        el.classList.add("is-flash-target");
        setTimeout(function () { el.classList.remove("is-flash-target"); }, 1800);
      } else if (n > 0) {
        setTimeout(function () { attempt(n - 1); }, 50);
      }
    };
    requestAnimationFrame(function () { attempt(6); });
  }

  function init(options) {
    options = options || {};
    lang = initLang();
    version = initVersion();
    pageRender = options.render || null;
    tocProvider = options.toc || null;
    applyAll({ keepPosition: false });
    if (!initialized) {
      bindEvents();
      initialized = true;
      onScroll();
      var yearEl = document.getElementById("year");
      if (yearEl) yearEl.textContent = new Date().getFullYear();
      scrollToInitialHash();
    }
    return api;
  }

  function refreshStatic() {
    updateChrome();
  }

  var api = {
    init: init,
    refreshStatic: refreshStatic,
    refreshToc: renderToc,
    esc: esc,
    t: t,
    pick: pick,
    highlight: highlight,
    codeBlock: codeBlock,
    callout: callout,
    versionedHref: versionedHref,
    getLang: function () { return lang; },
    getVersion: function () { return version; }
  };

  window.AShellCliDocs = api;
})();
