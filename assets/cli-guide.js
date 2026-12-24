/* ============================================================
   AShell Agent CLI 指南页（cli.html）交互与动态区块
   ============================================================ */
(function () {
  "use strict";

  var C = window.AShellCliDocs;
  var D = window.ASHELL_CLI_DATA || { commands: [], mcpTools: [] };

  var GUIDE_ITEMS = [
    { id: "overview", zh: "概览与工作方式", en: "Overview & architecture" },
    { id: "install", zh: "安装与服务接入", en: "Install & prerequisites" },
    { id: "auth", zh: "凭据与权限模型", en: "Credentials & permissions" },
    { id: "quickstart", zh: "快速开始", en: "Quick start" },
    { id: "exec", zh: "exec", en: "exec", mono: true },
    { id: "terminal-exec", zh: "terminal-exec", en: "terminal-exec", mono: true },
    {
      id: "job-start", zh: "job-start（后台长任务）", en: "job-start (background jobs)", mono: true, since: "dev",
      subs: [
        { id: "sub-job-start", zh: "job-start", en: "job-start" },
        { id: "sub-jobs", zh: "jobs", en: "jobs" },
        { id: "sub-job-status", zh: "job-status", en: "job-status" },
        { id: "sub-job-logs", zh: "job-logs", en: "job-logs" },
        { id: "sub-job-kill", zh: "job-kill", en: "job-kill" }
      ]
    },
    {
      id: "sftp-put", zh: "SFTP 文件传输（sftp-*）", en: "SFTP transfer (sftp-*)", since: "dev",
      subs: [
        { id: "sub-sftp-ls", zh: "sftp-ls", en: "sftp-ls" },
        { id: "sub-sftp-put", zh: "sftp-put", en: "sftp-put" },
        { id: "sub-sftp-get", zh: "sftp-get", en: "sftp-get" }
      ]
    },
    {
      id: "add-host", zh: "主机库管理（add-host 等）", en: "Host inventory (add-host…)", since: "dev",
      subs: [
        { id: "sub-add-host", zh: "add-host", en: "add-host" },
        { id: "sub-update-host", zh: "update-host", en: "update-host" },
        { id: "sub-delete-host", zh: "delete-host", en: "delete-host" },
        { id: "sub-restore-host", zh: "restore-host", en: "restore-host" }
      ]
    },
    { id: "hosts", zh: "hosts 与会话查询", en: "hosts & session lookup" },
    { id: "audit", zh: "audit", en: "audit", mono: true },
    { id: "completions", zh: "completions", en: "completions", mono: true },
    { id: "mcp", zh: "mcp", en: "mcp", mono: true },
    { id: "serve", zh: "serve", en: "serve", mono: true },
    { id: "conventions", zh: "通用规则、输出与帮助", en: "Conventions, output & help" },
    { id: "troubleshooting", zh: "错误码与故障排查", en: "Errors & troubleshooting" }
  ];

  var DEMOS = [
    {
      id: "exec",
      zh: "执行命令",
      en: "Run commands",
      titleZh: "示例会话 · 无需手动填写 SSH 密码",
      titleEn: "Session · SSH credentials stay inside AShell",
      codeZh: [
        "# 1. 确认当前令牌能访问哪些主机",
        "ashell-cli hosts --json",
        "",
        "# 2. 在主机上执行命令（默认复用连接，退出码透传）",
        "ashell-cli exec prod-web -- 'cd /srv/app && git rev-parse --short HEAD'",
        "",
        "# 3. 命令含管道、$() 或多层引号时，-- 后整体用一个单引号包住",
        "ashell-cli exec prod-web -- 'ps -eo pid,comm | grep nginx | wc -l'"
      ].join("\n"),
      codeEn: [
        "# 1. List the hosts this token can access",
        "ashell-cli hosts --json",
        "",
        "# 2. Run a remote command (reuses the connection; exit code passes through)",
        "ashell-cli exec prod-web -- 'cd /srv/app && git rev-parse --short HEAD'",
        "",
        "# 3. Quote the whole command after -- when it contains pipes, $(), or nested quotes",
        "ashell-cli exec prod-web -- 'ps -eo pid,comm | grep nginx | wc -l'"
      ].join("\n")
    },
    {
      id: "terminal",
      zh: "复用用户终端",
      en: "Reuse a terminal",
      titleZh: "需要用户屏幕上的 shell 现场时才用",
      titleEn: "Only when you need the shell state on the user's screen",
      codeZh: [
        "# 查看可复用的已激活终端（拿到 sid）",
        "ashell-cli terminal-sessions",
        "",
        "# 注入命令：命令对用户可见，保留已 cd 的目录与 shell 状态",
        "ashell-cli terminal-exec <sid> -- 'git status --short'"
      ].join("\n"),
      codeEn: [
        "# List active terminals you are allowed to reuse (grab the sid)",
        "ashell-cli terminal-sessions",
        "",
        "# Inject a command: visible to the user, keeps cwd and shell state",
        "ashell-cli terminal-exec <sid> -- 'git status --short'"
      ].join("\n")
    },
    {
      id: "jobs",
      zh: "后台长任务",
      en: "Background jobs",
      since: "dev",
      titleZh: "超过 120 秒的任务交给 nohup 后台任务",
      titleEn: "Offload jobs longer than 120s to remote background jobs",
      codeZh: [
        "# 启动（记下输出的 job id；默认 workdir 为 ~/.ashell-jobs）",
        "ashell-cli job-start prod-web -- './scripts/release.sh'",
        "",
        "# 查状态、看日志末尾（每次都要带同一台主机与同一 workdir）",
        "ashell-cli job-status prod-web <job-id>",
        "ashell-cli job-logs prod-web <job-id> --bytes 50000"
      ].join("\n"),
      codeEn: [
        "# Start a job (save the returned job id; default workdir: ~/.ashell-jobs)",
        "ashell-cli job-start prod-web -- './scripts/release.sh'",
        "",
        "# Check status and tail logs (always use the same host and workdir)",
        "ashell-cli job-status prod-web <job-id>",
        "ashell-cli job-logs prod-web <job-id> --bytes 50000"
      ].join("\n")
    },
    {
      id: "mcp",
      zh: "MCP 配置",
      en: "MCP setup",
      titleZh: "mcpServers 配置片段（JSON）",
      titleEn: "mcpServers configuration snippet (JSON)",
      lang: "json",
      codeZh: [
        "{",
        '  "mcpServers": {',
        '    "ashell": {',
        '      "command": "/path/to/ashell-cli",',
        '      "args": ["mcp"],',
        '      "env": {',
        '        "ASHELL_SERVER": "http://127.0.0.1:8090",',
        '        "ASHELL_TOKEN": "ash_..."',
        "      }",
        "    }",
        "  }",
        "}"
      ].join("\n"),
      codeEn: [
        "{",
        '  "mcpServers": {',
        '    "ashell": {',
        '      "command": "/path/to/ashell-cli",',
        '      "args": ["mcp"],',
        '      "env": {',
        '        "ASHELL_SERVER": "http://127.0.0.1:8090",',
        '        "ASHELL_TOKEN": "ash_..."',
        "      }",
        "    }",
        "  }",
        "}"
      ].join("\n")
    }
  ];

  var activeDemo = "exec";

  function renderDemo() {
    var version = C.getVersion();
    var lang = C.getLang();
    var visible = DEMOS.filter(function (d) { return version === "dev" || d.since !== "dev"; });
    if (!visible.some(function (d) { return d.id === activeDemo; })) activeDemo = visible[0].id;

    var tabsEl = document.getElementById("demoTabs");
    var panelsEl = document.getElementById("demoPanels");
    if (!tabsEl || !panelsEl) return;

    var tabsHtml = "";
    var panelsHtml = "";
    for (var i = 0; i < visible.length; i++) {
      var d = visible[i];
      var selected = d.id === activeDemo;
      tabsHtml += '<button type="button" role="tab" id="demo-tab-' + d.id + '" aria-controls="demo-panel-' + d.id + '" aria-selected="' + (selected ? "true" : "false") + '" data-demo-tab="' + d.id + '" tabindex="' + (selected ? "0" : "-1") + '">' + C.esc(lang === "en" ? d.en : d.zh) + "</button>";
      panelsHtml += '<div class="tab-panel demo-pane" id="demo-panel-' + d.id + '" role="tabpanel" aria-labelledby="demo-tab-' + d.id + '"'
        + (selected ? "" : " hidden") + ">"
        + C.codeBlock(lang === "en" ? d.codeEn : d.codeZh, { title: lang === "en" ? d.titleEn : d.titleZh, lang: d.lang || "bash" })
        + "</div>";
    }
    tabsEl.innerHTML = tabsHtml;
    panelsEl.innerHTML = panelsHtml;
  }

  function renderSidebarCommands() {
    var version = C.getVersion();
    var lang = C.getLang();
    var data = window.ASHELL_CLI_DATA || { commands: [] };

    var guideUl = document.getElementById("sideGuideCommandList");
    if (guideUl) {
      var order = ["exec", "terminal-exec", "job-start", "sftp-put", "add-host", "hosts", "audit", "completions", "mcp", "serve"];
      var shortLabels = { "job-start": "job-start", "sftp-put": "sftp-*", "add-host": "add-host …" };
      var gh = "";
      for (var k = 0; k < order.length; k++) {
        var id = order[k];
        var item = null;
        for (var i = 0; i < GUIDE_ITEMS.length; i++) if (GUIDE_ITEMS[i].id === id) item = GUIDE_ITEMS[i];
        if (!item || (item.since === "dev" && version !== "dev")) continue;
        var label = shortLabels[id] || (lang === "en" ? item.en : item.zh);
        gh += '<li><a href="#' + id + '" class="is-mono">' + C.esc(label) + (item.since === "dev" ? '<span class="side-pill">' + C.esc(C.t("side.newBadge")) + "</span>" : "") + "</a></li>";
      }
      guideUl.innerHTML = gh;
    }

    var refUl = document.getElementById("sideRefCommandList");
    if (refUl) {
      var groups = [
        { id: "discover", zh: "发现与会话", en: "Discovery & sessions" },
        { id: "exec", zh: "命令执行", en: "Execution" },
        { id: "hosts-write", zh: "主机库写操作", en: "Host writes", since: "dev" },
        { id: "sftp", zh: "文件传输", en: "File transfer", since: "dev" },
        { id: "jobs", zh: "后台任务", en: "Background jobs", since: "dev" },
        { id: "integration", zh: "审计与服务集成", en: "Audit & integration" }
      ];
      var rh = "";
      for (var g = 0; g < groups.length; g++) {
        var grp = groups[g];
        if (grp.since === "dev" && version !== "dev") continue;
        var cmds = data.commands.filter(function (c) { return c.group === grp.id && (version === "dev" || c.since !== "dev"); });
        if (!cmds.length) continue;
        rh += '<li class="side-subgroup-label">' + C.esc(lang === "en" ? grp.en : grp.zh) + "</li>";
        for (var k = 0; k < cmds.length; k++) {
          var cmd = cmds[k];
          var base = "cli-reference.html?version=" + version + "#cmd-" + cmd.name;
          rh += '<li><a href="' + base + '" class="is-mono side-cmd-link" data-cmd-name="' + C.esc(cmd.name) + '">' + C.esc(cmd.name)
            + (cmd.since === "dev" ? '<span class="side-pill">' + C.esc(C.t("side.newBadge")) + "</span>" : "") + "</a></li>";
        }
      }
      refUl.innerHTML = rh;
    }
  }

  function toc() {
    var lang = C.getLang();
    var version = C.getVersion();
    var out = [];
    for (var i = 0; i < GUIDE_ITEMS.length; i++) {
      var item = GUIDE_ITEMS[i];
      if (item.since === "dev" && version !== "dev") continue;
      out.push({ id: item.id, label: lang === "en" ? item.en : item.zh, mono: !!item.mono });
      var subs = item.subs || [];
      for (var s = 0; s < subs.length; s++) {
        out.push({ id: subs[s].id, label: subs[s].label || (lang === "en" ? subs[s].en : subs[s].zh), sub: true, mono: true });
      }
    }
    return out;
  }

  function renderSkillBlocks() {
    var branch = C.getVersion() === "stable" ? "v0.12.1" : "dev";
    var url = "https://raw.githubusercontent.com/vcqr/ashell/" + branch + "/skills/ashell-cli/SKILL.md";
    var code = [
      "mkdir -p ~/.zcode/skills/ashell-cli ~/.claude/skills/ashell-cli",
      "curl -fsSL " + url + " \\",
      "  -o ~/.zcode/skills/ashell-cli/SKILL.md",
      "cp ~/.zcode/skills/ashell-cli/SKILL.md ~/.claude/skills/ashell-cli/SKILL.md"
    ].join("\n");
    var zh = document.getElementById("skillInstallCodeZh");
    var en = document.getElementById("skillInstallCodeEn");
    if (zh) zh.innerHTML = C.codeBlock(code, { title: "install skill (" + branch + ")", lang: "bash" });
    if (en) en.innerHTML = C.codeBlock(code, { title: "install skill (" + branch + ")", lang: "bash" });
  }

  function render() {
    renderDemo();
    renderSidebarCommands();
    renderSkillBlocks();
  }

  document.addEventListener("click", function (e) {
    var tab = e.target.closest("[data-demo-tab]");
    if (!tab) return;
    activeDemo = tab.getAttribute("data-demo-tab");
    renderDemo();
  });

  document.addEventListener("keydown", function (e) {
    var tab = e.target.closest("[data-demo-tab]");
    if (!tab || (e.key !== "ArrowRight" && e.key !== "ArrowLeft")) return;
    var buttons = Array.prototype.slice.call(document.querySelectorAll("[data-demo-tab]"));
    var idx = buttons.indexOf(tab);
    if (idx < 0) return;
    var next = e.key === "ArrowRight" ? (idx + 1) % buttons.length : (idx - 1 + buttons.length) % buttons.length;
    activeDemo = buttons[next].getAttribute("data-demo-tab");
    renderDemo();
    var nextBtn = document.querySelector('[data-demo-tab="' + activeDemo + '"]');
    if (nextBtn) nextBtn.focus();
    e.preventDefault();
  });

  C.init({ render: render, toc: toc });
})();
