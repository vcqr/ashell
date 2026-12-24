/* ============================================================
   AShell 官网脚本 — 双语切换 / 功能卡片渲染 / 交互
   ============================================================ */
(function () {
  "use strict";

  /* ---------- 双语字典 ---------- */
  var I18N = {
    zh: {
      "nav.features": "功能介绍",
      "nav.webserver": "Web 服务器",
      "nav.cli": "Agent CLI",
      "meta.title": "AShell — 现代化跨平台终端 / SSH 客户端",
      "meta.description": "AShell：现代化、跨平台的终端 / SSH 客户端，免费开源（MIT）。整合本地终端、远程 SSH、SFTP、主机监控、端口转发、AI 助手、加密备份与 Agent 接口（CLI / MCP），支持 macOS / Windows / Linux 及 Docker Web 服务器模式。",
      "nav.download": "下载",
      "nav.build": "源码构建",

      "hero.badge": "开源跨平台终端 · MIT License",
      "hero.tagline": "一个现代化、跨平台的终端 / SSH 客户端 —— 把本地终端、远程 SSH、SFTP、主机监控、端口转发与 AI 助手整合进一个桌面应用。",
      "hero.sub": "注重性能、隐私与可定制。SSH 凭证本地加密存储，AI sidecar 运行在你自己的机器上。",
      "hero.cta.download": "下载最新版",
      "hero.cta.github": "GitHub 仓库",
      "hero.cta.docker": "Docker 部署",

      "stats.platforms": "目标平台",
      "stats.modules": "功能模块",
      "stats.langs": "界面语言",
      "stats.forward": "端口转发模式",
      "stats.ai": "内嵌 AI 引擎",

      "pillars.title": "为什么选择 AShell",
      "p1.title": "AI 助手",
      "p1.desc": "内嵌 Claude Agent SDK 与 Pi 双引擎，直接复用当前 SSH 会话，在你授权后执行远程命令；过程可折叠，破坏性操作需确认，审批还能推送到微信远程答复。",
      "p2.title": "简洁",
      "p2.desc": "本地终端、远程 SSH、SFTP、监控与端口转发收进同一个窗口；表单化建转发规则、按名称或地址快捷连接、命令模板一键插入，少敲命令、少切工具。",
      "p3.title": "可定制",
      "p3.desc": "主题、字体、透明度、壁纸、鼠标行为随你调配；中英双语界面，随选随切。",

      "features.title": "功能特性",
      "features.sub": "从连接到运维，一个应用全覆盖。",

      "web.title": "不只是桌面应用 —— Web 服务器模式",
      "web.desc": "同一套核心，Docker 一键部署。浏览器即可使用 SSH / SFTP / 终端与 AI 助手，数据全部留在你自己的服务器上。",
      "web.copy": "复制",
      "web.copied": "已复制 ✓",
      "web.recommend": "推荐",
      "web.opt1.t": "Docker 部署",
      "web.opt1.d": "拉取 GHCR 多架构镜像（amd64 / arm64），首次启动自动生成访问令牌。",
      "web.opt2.t": "本地构建镜像",
      "web.opt2.d": "交叉编译 musl 静态二进制，组装极简 alpine 镜像，容器内零编译。",
      "web.opt3.t": "直接运行二进制",
      "web.opt3.d": "构建前端产物后编译 ashell-server，一行命令在本机 8090 端口起服务。",
      "web.note.t": "安全与令牌",
      "web.note.d": "单用户模型，对外暴露请置于 HTTPS 反代之后。令牌优先级：--token 参数 > ASHELL_WEB_TOKEN 环境变量 > 数据目录中的 web-token 文件（首次启动自动生成）。GHCR 包可能默认私有，拉取需先 docker login ghcr.io；请勿与桌面版共用数据目录同时运行。",

      "agent.title": "面向 AI Agent 的接口 —— CLI / MCP",
      "agent.desc": "列出授权主机 → 建立会话 → 执行命令 → 断连。权限由 Agent 令牌决定，命令逐条审计，适合脚本与 AI Agent 协作。",
      "agent.opt1.t": "作用域令牌 + 审计",
      "agent.opt1.d": "令牌授权目录子树与单台主机白名单，只能执行命令，拿不到主机凭证、文件或备份；支持过期、撤销与 90 天操作审计。",
      "agent.opt2.t": "会话复用与终端注入",
      "agent.opt2.d": "同一主机默认复用 SSH 会话（探活、30 分钟空闲回收）；terminal-exec 可直接复用界面上已打开的 shell，保留 cd / export / sudo 状态。",
      "agent.opt3.t": "MCP 服务端",
      "agent.opt3.d": "ashell-cli mcp 提供 list_hosts / connect / exec / disconnect / list_terminal_sessions / terminal_exec 等工具，适配 MCP 2026-07-28 无状态协议。",
      "agent.opt4.t": "技能文档 SKILL.md（面向 AI Agent）",
      "agent.skill.intro": "仓库 skills/ashell-cli/SKILL.md 是面向 AI Agent 的使用说明，告诉 Agent 怎么正确调用 ashell-cli：",
      "agent.skill.p1": "何时使用与凭据配置",
      "agent.skill.p2": "exec 与 terminal-exec 的取舍",
      "agent.skill.p3": "退出码与错误处理约定",
      "agent.skill.auto.t": "桌面端一键安装",
      "agent.skill.auto.d": "设置 → Agent 集成 → 安装技能文档",
      "agent.skill.auto.h": "或按 <目录>/ashell-cli/SKILL.md 布局装到任意目录",
      "agent.cmd.hosts": "授权范围内的主机",
      "agent.cmd.exec": "执行命令，退出码透传远端",
      "agent.cmd.sessions": "列出已打开的终端",
      "agent.cmd.texec": "复用界面上的 shell",
      "agent.cmd.mcp": "以 MCP 服务端启动",
      "agent.note": "高危命令（rm -rf、关机重启、写块设备等）默认被拦截；目标主机密钥需先在 AShell 界面中信任。桌面安装包不随带 ashell-cli，可在「设置 → Agent 集成」一键安装或从 Releases 获取独立压缩包。",
      "agent.guideBtn": "阅读 Agent CLI 指南 →",
      "agent.refBtn": "完整命令参考 →",

      "dl.title": "下载 AShell",
      "dl.desc": "前往 GitHub Releases 获取对应平台的安装包，所有平台均提供 x86_64 与 ARM64 构建；Agent CLI 另提供独立压缩包。",
      "dl.win.meta": "NSIS 安装包 / 便携版 · x64 · ARM64",
      "dl.cta": "前往 Releases",

      "build.title": "从源码构建",
      "build.desc": "需要 Node.js 20.19+ 或 22.12+（推荐 22 LTS，Vite 8 要求）、Rust stable 与 Bun（编译 AI sidecar），以及对应平台的系统依赖。开发模式支持 Vite + Rust 热重载，生产构建自动编译 sidecar 与前端。",
      "build.cmd.sidecar": "# dev 模式使用 AI 助手时需先手动编译 sidecar",
      "build.cmd.dev": "# 开发模式",
      "build.cmd.prod": "# 生产构建（自动编译 sidecar）",
      "build.more": "查看完整文档 →",

      "footer.desc": "现代化跨平台终端 / SSH 客户端",
      "footer.made": "以 Tauri 2 + Vue 3 构建"
    },
    en: {
      "nav.features": "Features",
      "nav.webserver": "Web Server",
      "nav.cli": "Agent CLI",
      "meta.title": "AShell — Modern Cross-Platform Terminal / SSH Client",
      "meta.description": "AShell is a modern, cross-platform terminal / SSH client. Free and open source (MIT), combining local terminal, remote SSH, SFTP, host monitoring, port forwarding, AI assistant, encrypted backups, and an Agent interface (CLI / MCP), with a Docker Web Server mode.",
      "nav.download": "Download",
      "nav.build": "Build",

      "hero.badge": "Open-source cross-platform terminal · MIT License",
      "hero.tagline": "A modern, cross-platform terminal / SSH client — bundling a local terminal, remote SSH, SFTP, host monitoring, port forwarding, and an AI assistant into a single desktop app.",
      "hero.sub": "Built for performance, privacy, and customizability. SSH credentials are encrypted locally and the AI sidecar runs on your own machine.",
      "hero.cta.download": "Download Latest",
      "hero.cta.github": "GitHub Repo",
      "hero.cta.docker": "Docker Deploy",

      "stats.platforms": "Target platforms",
      "stats.modules": "Feature modules",
      "stats.langs": "UI languages",
      "stats.forward": "Forwarding modes",
      "stats.ai": "Built-in AI engines",

      "pillars.title": "Why AShell",
      "p1.title": "AI Assistant",
      "p1.desc": "Built-in Claude Agent SDK and Pi engines reuse your active SSH session to run remote commands after you approve. Tool traces are foldable, destructive actions require confirmation, and approvals can be answered from WeChat.",
      "p2.title": "Simplicity",
      "p2.desc": "Local shells, remote SSH, SFTP, monitoring, and port forwarding in one window. Build forwarding rules with forms, connect to hosts by name or address, and insert command templates in one click — fewer commands, fewer tools.",
      "p3.title": "Customizability",
      "p3.desc": "Themes, fonts, opacity, wallpaper, mouse behavior — all yours to tune. Bilingual UI switches on demand.",

      "features.title": "Features",
      "features.sub": "From connectivity to operations, one app covers it all.",

      "web.title": "More than a desktop app — Web Server Mode",
      "web.desc": "Same core, one-command Docker deploy. Use SSH / SFTP / terminals and the AI assistant right in your browser, with all data on your own server.",
      "web.copy": "Copy",
      "web.copied": "Copied ✓",
      "web.recommend": "Recommended",
      "web.opt1.t": "Docker Deploy",
      "web.opt1.d": "Pull the multi-arch GHCR image (amd64 / arm64); an access token is generated on first start.",
      "web.opt2.t": "Build the Image Locally",
      "web.opt2.d": "Cross-compile musl static binaries and assemble a minimal alpine image — zero compilation inside the container.",
      "web.opt3.t": "Run the Binary Directly",
      "web.opt3.d": "Build the frontend, compile ashell-server, and serve on port 8090 with a single command.",
      "web.note.t": "Security & Tokens",
      "web.note.d": "Single-user model — put it behind an HTTPS reverse proxy before exposing it. Token precedence: --token > ASHELL_WEB_TOKEN > the web-token file in the data directory (auto-generated on first start). GHCR packages may be private by default (docker login ghcr.io); do not run simultaneously with the desktop app on the same data directory.",

      "agent.title": "Built for AI Agents — CLI / MCP",
      "agent.desc": "List authorized hosts → open a session → run commands → disconnect. Scoped tokens govern access and every command is audited.",
      "agent.opt1.t": "Scoped Tokens & Audit",
      "agent.opt1.d": "Tokens authorize folder subtrees plus a per-host allowlist; they can only run commands, never read credentials, files, or backups. Expiry, revocation, and 90-day audit logs included.",
      "agent.opt2.t": "Session Reuse & Terminal Exec",
      "agent.opt2.d": "Reuses an existing SSH session per host (health-checked, reclaimed after 30 min idle). terminal-exec can drive the shell already open on screen, preserving cd / export / sudo state.",
      "agent.opt3.t": "MCP Server",
      "agent.opt3.d": "ashell-cli mcp exposes list_hosts / connect / exec / disconnect / list_terminal_sessions / terminal_exec on the stateless MCP 2026-07-28 protocol.",
      "agent.opt4.t": "Skill Doc: SKILL.md for AI Agents",
      "agent.skill.intro": "skills/ashell-cli/SKILL.md in the repo tells AI agents how to use ashell-cli correctly:",
      "agent.skill.p1": "When to use it & credential setup",
      "agent.skill.p2": "Choosing exec vs. terminal-exec",
      "agent.skill.p3": "Exit-code & error-handling conventions",
      "agent.skill.auto.t": "One-click install in the desktop app",
      "agent.skill.auto.d": "Settings → Agent Integration → Install skill doc",
      "agent.skill.auto.h": "or use the <dir>/ashell-cli/SKILL.md layout in any directory",
      "agent.cmd.hosts": "hosts within scope",
      "agent.cmd.exec": "run a command, exit code relayed",
      "agent.cmd.sessions": "list open terminals",
      "agent.cmd.texec": "drive the on-screen shell",
      "agent.cmd.mcp": "start the MCP server",
      "agent.note": "Dangerous commands (rm -rf, shutdown, raw block devices) are blocked by default; target host keys must be trusted in the AShell UI first. ashell-cli is not bundled in desktop installers — install it from Settings → Agent Integration or grab the standalone release archive.",
      "agent.guideBtn": "Read the Agent CLI Guide →",
      "agent.refBtn": "Full command reference →",

      "dl.title": "Download AShell",
      "dl.desc": "Grab the installer for your platform from GitHub Releases. Every platform ships x86_64 and ARM64 builds; the Agent CLI is also available as a standalone archive.",
      "dl.win.meta": "NSIS installer / portable zip · x64 · ARM64",
      "dl.cta": "Go to Releases",

      "build.title": "Build from Source",
      "build.desc": "Requires Node.js 20.19+ or 22.12+ (22 LTS recommended for Vite 8), Rust stable, Bun (to compile the AI sidecar), and platform dependencies. Dev mode supports Vite + Rust hot reload; production builds compile the sidecar and frontend automatically.",
      "build.cmd.sidecar": "# needed in dev mode for the AI assistant",
      "build.cmd.dev": "# dev mode",
      "build.cmd.prod": "# production build (compiles sidecar automatically)",
      "build.more": "Read the full docs →",

      "footer.desc": "A modern cross-platform terminal / SSH client",
      "footer.made": "Built with Tauri 2 + Vue 3"
    }
  };

  /* ---------- 功能卡片数据 ---------- */
  function svg(p) {
    return '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">' + p + "</svg>";
  }

  var FEATURES = [
    {
      svg: svg('<polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/>'),
      zh: { t: "终端", d: "多 Tab 多窗口，本地与远程一应俱全。", tags: ["ConPTY / forkpty", "WebGL 渲染", "Telnet / 串口", "进度条识别", "命令建议", "sudo 自动填充"] },
      en: { t: "Terminal", d: "Multi-tab, multi-window — local and remote alike.", tags: ["ConPTY / forkpty", "WebGL render", "Telnet / Serial", "Progress detection", "Suggestions", "sudo auto-fill"] }
    },
    {
      svg: svg('<rect x="2" y="2" width="20" height="8" rx="2"/><rect x="2" y="14" width="20" height="8" rx="2"/><line x1="6" y1="6" x2="6.01" y2="6"/><line x1="6" y1="18" x2="6.01" y2="18"/>'),
      zh: { t: "主机管理", d: "无限层级目录树，凭证加密存储。", tags: ["拖拽排序", "AES-256-GCM", "图标 / 颜色标记", "分栏表单"] },
      en: { t: "Host Management", d: "Infinitely nested folder tree with encrypted credentials.", tags: ["Drag & drop", "AES-256-GCM", "Icon / color tags", "Split form"] }
    },
    {
      svg: svg('<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z"/>'),
      zh: { t: "SFTP 文件管理", d: "与终端共享同一 SSH 连接的文件管理器。", tags: ["流式上传 / 下载", "在线编辑", "面包屑导航", "权限着色"] },
      en: { t: "SFTP Files", d: "A file manager sharing the terminal's SSH connection.", tags: ["Streaming transfer", "Inline editor", "Breadcrumb path", "Permission coloring"] }
    },
    {
      svg: svg('<polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/>'),
      zh: { t: "主机监控", d: "实时掌握远程主机资源与网络流量。", tags: ["CPU / 内存 / 磁盘", "Top 5 进程", "网络流量图", "1.5s 轮询"] },
      en: { t: "Monitoring", d: "Live view of remote resources and network traffic.", tags: ["CPU / Mem / Disk", "Top 5 processes", "Throughput chart", "1.5s polling"] }
    },
    {
      svg: svg('<path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/>'),
      zh: { t: "端口转发", d: "表单化创建转发规则，无需手敲命令。", tags: ["-L / -R / -D", "可视化规则表", "流量状态刷新"] },
      en: { t: "Port Forwarding", d: "Create forwarding rules from a form — no CLI needed.", tags: ["-L / -R / -D", "Visual rule table", "Live status"] }
    },
    {
      svg: svg('<path d="M4.9 19.1C1 15.2 1 8.8 4.9 4.9"/><path d="M7.8 16.2c-2.3-2.3-2.3-6.1 0-8.5"/><circle cx="12" cy="12" r="2"/><path d="M16.2 7.8c2.3 2.3 2.3 6.1 0 8.5"/><path d="M19.1 4.9C23 8.8 23 15.2 19.1 19.1"/>'),
      zh: { t: "广播输入", d: "一次输入，多个终端按键级同步执行。", tags: ["按键级转发", "跨窗口", "目标可选"] },
      en: { t: "Broadcast Input", d: "Type once, synced keystroke-level across terminals.", tags: ["Keystroke relay", "Cross-window", "Selectable targets"] }
    },
    {
      svg: svg('<path d="M12 8V4H8"/><rect width="16" height="12" x="4" y="8" rx="2"/><path d="M2 14h2"/><path d="M20 14h2"/><circle cx="15" cy="13" r="1"/><circle cx="9" cy="13" r="1"/>'),
      zh: { t: "AI 助手", d: "内嵌 Claude Agent SDK 与 Pi 双引擎，按需选择。", tags: ["远程命令执行", "执行过程折叠", "破坏性操作确认", "自定义模型"] },
      en: { t: "AI Assistant", d: "Claude Agent SDK + Pi engines, factory-selected per session.", tags: ["Remote execution", "Foldable traces", "Confirm dangerous ops", "Custom models"] }
    },
    {
      svg: svg('<path d="M21 8v13H3V8"/><path d="M1 3h22v5H1z"/><path d="M10 12h4"/>'),
      zh: { t: "备份与恢复", d: "加密打包，本地与远端多形态备份。", tags: ["PBKDF2 + AES-256-GCM", "S3 / SFTP / WebDAV", "全量配置与历史", "备份历史管理"] },
      en: { t: "Backup & Restore", d: "Encrypted archives, locally or to remote storage.", tags: ["PBKDF2 + AES-256-GCM", "S3 / SFTP / WebDAV", "Full config & history", "Backup history"] }
    },
    {
      svg: svg('<path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/>'),
      zh: { t: "通知与微信远程", d: "审批与提问推送，微信里直接答复。", tags: ["飞书 / 企微 / 钉钉", "自定义 Webhook 加签", "微信扫码机器人", "@会话ID 远程答复"] },
      en: { t: "Notifications & WeChat", d: "Push approvals and answer them from WeChat.", tags: ["Feishu / WeCom / DingTalk", "Signed Webhooks", "WeChat bot", "Remote approval"] }
    },
    {
      svg: svg('<rect x="3" y="11" width="18" height="11" rx="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/>'),
      zh: { t: "安全与网络", d: "操作密码、主机指纹与代理统一管控。", tags: ["操作密码", "TOFU 主机指纹", "HTTP / SOCKS5 代理", "Agent 令牌与审计"] },
      en: { t: "Security & Network", d: "Operation password, host fingerprints, and proxies.", tags: ["Operation password", "TOFU host keys", "HTTP / SOCKS5 proxy", "Agent tokens & audit"] }
    },
    {
      svg: svg('<path d="M12 20h9"/><path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z"/>'),
      zh: { t: "效率与无障碍", d: "命令模板、快捷键录制与读屏支持。", tags: ["命令模板", "自定义快捷键", "托盘与全局热键", "读屏模式 / 设置搜索"] },
      en: { t: "Productivity & A11y", d: "Command snippets, keybindings, and accessibility.", tags: ["Command templates", "Custom keybindings", "Tray & global hotkeys", "Screen reader / Search"] }
    },
    {
      svg: svg('<circle cx="13.5" cy="6.5" r=".6" fill="currentColor"/><circle cx="17.5" cy="10.5" r=".6" fill="currentColor"/><circle cx="8.5" cy="7.5" r=".6" fill="currentColor"/><circle cx="6.5" cy="12.5" r=".6" fill="currentColor"/><path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.9 0 1.5-.9 1.5-1.5 0-.4-.2-.7-.4-1-.3-.3-.4-.6-.4-1 0-.8.7-1.5 1.5-1.5H16c3.3 0 6-2.7 6-6 0-4.5-4.5-8-10-8Z"/>'),
      zh: { t: "窗口与外观", d: "毛玻璃、壁纸与透明度自由组合。", tags: ["Acrylic 模糊", "背景壁纸", "系统字体枚举", "暗 / 亮主题"] },
      en: { t: "Window & Appearance", d: "Blur, wallpaper, and opacity — freely combined.", tags: ["Acrylic blur", "Wallpaper", "Font enumeration", "Dark / Light"] }
    },
    {
      svg: svg('<circle cx="12" cy="12" r="10"/><path d="M2 12h20"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10Z"/>'),
      zh: { t: "国际化与启动", d: "中英双语全覆盖，会话恢复与自动连接。", tags: ["简体中文 / English", "会话恢复", "自动连接", "默认 Shell"] },
      en: { t: "i18n & Startup", d: "Full bilingual coverage, session restore and auto-connect.", tags: ["中文 / English", "Session restore", "Auto-connect", "Default shell"] }
    },
    {
      svg: svg('<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M3 21v-5h5"/>'),
      zh: { t: "自动更新", d: "新版本自动发现、一键下载并重启升级。", tags: ["启动检查", "一键安装", "Release Notes"] },
      en: { t: "Auto Update", d: "Detects new versions, one-click install and restart.", tags: ["Startup check", "One-click install", "Release Notes"] }
    }
  ];

  var lang = "zh";
  try {
    var saved = localStorage.getItem("ashell-lang");
    if (saved === "en" || saved === "zh") lang = saved;
    else if ((navigator.language || "").toLowerCase().indexOf("zh") !== 0) lang = "en";
  } catch (e) { /* localStorage 不可用时保持默认 */ }

  /* ---------- 应用语言 ---------- */
  function applyLang(next) {
    lang = next;
    var dict = I18N[lang];

    document.documentElement.lang = lang === "zh" ? "zh-CN" : "en";
    if (dict["meta.title"]) document.title = dict["meta.title"];
    var descMeta = document.querySelector('meta[name="description"]');
    if (descMeta && dict["meta.description"]) descMeta.setAttribute("content", dict["meta.description"]);

    var nodes = document.querySelectorAll("[data-i18n]");
    for (var i = 0; i < nodes.length; i++) {
      var key = nodes[i].getAttribute("data-i18n");
      if (dict[key] != null) nodes[i].textContent = dict[key];
    }

    renderFeatures();
    updateToggle();

    try { localStorage.setItem("ashell-lang", lang); } catch (e) { }
  }

  /* ---------- 渲染功能卡片 ---------- */
  function renderFeatures() {
    var grid = document.getElementById("featuresGrid");
    if (!grid) return;
    var html = "";
    for (var i = 0; i < FEATURES.length; i++) {
      var f = FEATURES[i];
      var c = f[lang];
      html += '<article class="fcard reveal is-visible">'
        + '<div class="fcard__head"><div class="fcard__icon" aria-hidden="true">' + f.svg + '</div><h3>' + c.t + "</h3></div>"
        + "<p>" + c.d + "</p>"
        + '<div class="fcard__tags">';
      for (var j = 0; j < c.tags.length; j++) html += "<span>" + c.tags[j] + "</span>";
      html += "</div></article>";
    }
    grid.innerHTML = html;
  }

  /* ---------- 语言切换按钮 ---------- */
  var langToggle = document.getElementById("langToggle");
  var langLabel = document.getElementById("langLabel");
  var langThumb = document.getElementById("langThumb");

  function updateToggle() {
    if (!langToggle) return;
    // 按钮上显示「另一种语言」供切换
    langLabel.textContent = lang === "zh" ? "EN" : "中";
    langThumb.textContent = lang === "zh" ? "中" : "E";
    langToggle.classList.toggle("is-en", lang === "en");
    langToggle.classList.toggle("is-zh", lang === "zh");
  }

  if (langToggle) {
    langToggle.addEventListener("click", function () {
      applyLang(lang === "zh" ? "en" : "zh");
    });
  }

  /* ---------- 汉堡菜单 ---------- */
  var burger = document.getElementById("navBurger");
  var navLinks = document.getElementById("navLinks");
  if (burger && navLinks) {
    burger.addEventListener("click", function () {
      var open = navLinks.classList.toggle("is-open");
      burger.classList.toggle("is-open", open);
      burger.setAttribute("aria-expanded", open ? "true" : "false");
    });
    navLinks.addEventListener("click", function (e) {
      if (e.target.tagName === "A") {
        navLinks.classList.remove("is-open");
        burger.classList.remove("is-open");
        burger.setAttribute("aria-expanded", "false");
      }
    });
  }

  /* ---------- 导航滚动态 ---------- */
  var nav = document.getElementById("nav");
  function onScroll() {
    if (nav) nav.classList.toggle("is-scrolled", window.scrollY > 8);
  }
  window.addEventListener("scroll", onScroll, { passive: true });
  onScroll();

  /* ---------- 复制按钮 ---------- */
  document.addEventListener("click", function (e) {
    var btn = e.target.closest ? e.target.closest(".copy-btn") : null;
    if (!btn) return;
    var target = document.getElementById(btn.getAttribute("data-copy-target"));
    if (!target) return;
    var text = target.innerText;

    function done() {
      var dict = I18N[lang];
      btn.textContent = dict["web.copied"];
      btn.classList.add("is-copied");
      setTimeout(function () {
        btn.textContent = dict["web.copy"];
        btn.classList.remove("is-copied");
      }, 1800);
    }

    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done, function () { fallbackCopy(text, done); });
    } else {
      fallbackCopy(text, done);
    }
  });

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

  /* ---------- 滚动入场动画 ---------- */
  var reduced = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  var revealEls = Array.prototype.slice.call(document.querySelectorAll(".reveal"));

  function markVisible(el) { el.classList.add("is-visible"); }

  if (reduced || !("IntersectionObserver" in window)) {
    revealEls.forEach(markVisible);
  } else {
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (entry.isIntersecting) {
          markVisible(entry.target);
          io.unobserve(entry.target);
        }
      });
    }, { threshold: 0.12, rootMargin: "0px 0px -40px 0px" });
    revealEls.forEach(function (el) { io.observe(el); });
  }

  /* ---------- 年份 ---------- */
  var yearEl = document.getElementById("year");
  if (yearEl) yearEl.textContent = new Date().getFullYear();

  /* ---------- 初始化 ---------- */
  applyLang(lang);
})();
