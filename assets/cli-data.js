/* ============================================================
   AShell Agent CLI 命令与 MCP 工具结构化参考数据
   核对来源（2026-12-24）：
     - dev 分支 HEAD 36b7eb7（src-tauri/src/bin/ashell-cli.rs、mcp.rs、server.rs）
     - 发布 tag v0.12.1（commit 4627fec，对应 main 分支）
   since: 未标注 = v0.12.1 已包含；"dev" = v0.12.1 之后才合入、下一正式版提供
   ============================================================ */
(function () {
  "use strict";

  function bi(zh, en) { return { zh: zh, en: en }; }

  function p(flag, type, required, zh, en, extra) {
    var o = { flag: flag, type: type, required: !!required, desc: bi(zh, en) };
    if (extra) for (var k in extra) if (Object.prototype.hasOwnProperty.call(extra, k)) o[k] = extra[k];
    return o;
  }

  function opt(id, flag, type, zh, en, extra) {
    var o = { id: id, flag: flag, type: type || "bool", required: false, desc: bi(zh, en) };
    if (extra) for (var k in extra) if (Object.prototype.hasOwnProperty.call(extra, k)) o[k] = extra[k];
    return o;
  }

  function ex(zhTitle, enTitle, code, lang) {
    return { title: bi(zhTitle, enTitle), code: code, lang: lang || "bash" };
  }

  var groups = [
    { id: "discover", title: bi("主机、目录与会话发现", "Host, folder & session discovery") },
    { id: "exec", title: bi("命令执行（exec 与用户终端）", "Command execution (exec & user terminals)") },
    { id: "hosts-write", title: bi("主机库写操作", "Host inventory writes"), since: "dev" },
    { id: "sftp", title: bi("SFTP 文件传输", "SFTP file transfer"), since: "dev" },
    { id: "jobs", title: bi("后台长任务", "Background jobs"), since: "dev" },
    { id: "integration", title: bi("审计、MCP、服务与补全", "Audit, MCP, server & completions") }
  ];

  var globalOptions = [
    opt("server", "--server <SERVER>", "string",
      "AShell 服务的 HTTP 地址，覆盖环境变量 <code>ASHELL_SERVER</code>；都未给出时使用 <code>http://127.0.0.1:8090</code>。会自动去掉末尾多余的 <code>/</code>。注意桌面端的 Agent 服务端口每次启动随机分配，应从「设置 → Agent 集成 → 查看」弹窗复制实际地址。",
      "HTTP base URL of the AShell service; overrides <code>ASHELL_SERVER</code>, then falls back to <code>http://127.0.0.1:8090</code>. Trailing slashes are trimmed. Desktop mode assigns a random Agent API port on each launch — copy the URL from the Settings → Agent Integration → View dialog.",
      { default: "http://127.0.0.1:8090", env: "ASHELL_SERVER" }),

    opt("token", "--token <TOKEN>", "string",
      "指定 Agent 令牌（通常为 <code>ash_...</code>），权限受令牌的目录/主机范围与能力位约束。<strong>与 <code>--global-token</code> 在命令行互斥</strong>。未传时按 <code>ASHELL_GLOBAL_TOKEN</code> → <code>ASHELL_TOKEN</code> → <code>~/.ashell/cli-token</code> 回退（详见指南「凭据与权限」的完整优先级链）。",
      "Pass an Agent token (typically <code>ash_...</code>) whose scope and capability flags limit what you can do. <strong>Mutually exclusive with <code>--global-token</code> on the command line.</strong> When omitted, resolution falls back through <code>ASHELL_GLOBAL_TOKEN</code> → <code>ASHELL_TOKEN</code> → <code>~/.ashell/cli-token</code> (see the full priority chain in the guide).",
      { conflicts: ["--global-token"] }),

    opt("global-token", "--global-token <GLOBAL_TOKEN>", "string",
      "指定全局访问令牌（范围不限主机，可复用已打开的终端，可读 <code>audit</code>）。<strong>与 <code>--token</code> 在命令行互斥</strong>；环境变量为 <code>ASHELL_GLOBAL_TOKEN</code>，<strong>绝不会回退读取 <code>cli-token</code> 或 <code>web-token</code> 文件</strong>。传给 <code>serve</code> 子命令时会被忽略（那是客户端令牌，服务端令牌要用 <code>--web-token</code>）。",
      "Pass a global access token (unrestricted hosts, can reuse open terminals, can read <code>audit</code>). <strong>Mutually exclusive with <code>--token</code> on the CLI.</strong> Read from <code>ASHELL_GLOBAL_TOKEN</code> when omitted; it <strong>never falls back to <code>cli-token</code> or <code>web-token</code> files</strong>. Ignored by the <code>serve</code> subcommand (use <code>--web-token</code> for the server).",
      { conflicts: ["--token"] }),

    opt("json", "--json", "bool",
      "以 JSON 输出成功结果，方便脚本与 <code>jq</code> 处理。多数命令直接输出后端 <code>data</code>；两个例外：<code>exec</code> 额外加入 <code>sid</code>、<code>reused</code>、<code>kept_alive</code> 字段，<code>disconnect</code> 输出 <code>{\"disconnected\": \"...\"}</code>。错误信息<strong>不会</strong>转成 JSON，仍输出到 stderr（前缀 <code>ashell-cli: </code>）并以非零退出。",
      "Print successful results as JSON for scripts and <code>jq</code>. Most commands print the backend <code>data</code> verbatim; two exceptions: <code>exec</code> adds <code>sid</code>, <code>reused</code>, and <code>kept_alive</code>, and <code>disconnect</code> prints <code>{\"disconnected\": \"...\"}</code>. Errors are <strong>not</strong> converted to JSON — they still go to stderr prefixed with <code>ashell-cli: </code> with a non-zero exit code.",
      { default: "false" })
  ];

  var commands = [
    /* ---------------- discover ---------------- */
    {
      name: "hosts",
      group: "discover",
      usage: "ashell-cli hosts [--json]",
      perm: bi("Agent 令牌（仅范围内主机）或全局令牌", "Agent token (in-scope hosts only) or global token"),
      summary: bi(
        "列出当前凭据可见的主机。文本模式逐行显示 <code>id</code>、名称、<code>user@addr:port</code>、协议和目录名；<code>--json</code> 返回完整数组（含 <code>gid</code>、<code>desc</code>、<code>jump_host_id</code> 等字段）。",
        "List hosts visible to the current credential. Text mode prints id, name, user@addr:port, protocol, and folder name per line; --json returns the full array (including gid, desc, jump_host_id, etc.)."
      ),
      positionals: [],
      options: [],
      examples: [
        ex("查看可操作的主机", "List accessible hosts", "ashell-cli hosts\nashell-cli --json hosts"),
        ex("用 jq 提取名称与 ID", "Extract names and IDs with jq", "ashell-cli --json hosts | jq '.[] | {id, name, addr, gid}'")
      ]
    },
    {
      name: "groups",
      group: "discover",
      since: "dev",
      usage: "ashell-cli groups [--json]",
      perm: bi("Agent 令牌（仅授权目录）或全局令牌", "Agent token (granted folders only) or global token"),
      summary: bi(
        "列出当前令牌被授权的目录（文件夹），返回 <code>id</code>、<code>parent_id</code>、<code>name</code>、<code>level</code>。<code>add-host</code> / <code>update-host</code> 的 <code>--gid</code> 从这里获取——<code>hosts</code> 只带目录名，且空目录不会出现在主机列表里。",
        "List folders granted to the current token with id, parent_id, name, and level. Use these IDs as --gid for add-host / update-host — hosts only carry folder names, and empty folders never appear in the host list."
      ),
      positionals: [],
      options: [],
      examples: [
        ex("查找可写入的目标目录 gid", "Find a target folder gid", "ashell-cli groups\nashell-cli --json groups | jq '.[].id'")
      ]
    },
    {
      name: "whoami",
      group: "discover",
      since: "dev",
      usage: "ashell-cli whoami [--json]",
      perm: bi("任意有效凭据", "Any valid credential"),
      summary: bi(
        "描述当前凭据：名称、前缀、能力位 <code>caps</code>、授权目录 <code>groups</code>、授权主机 <code>hosts</code>、<code>allow_dangerous</code>、<code>allow_terminal</code> 与过期时间。<strong>永不返回令牌明文本身</strong>。遇到 403 时第一个该跑它。",
        "Describe the active credential: name, prefix, capability list (caps), authorized folders (groups) and hosts, allow_dangerous, allow_terminal, and expiration. Never returns the token secret itself. Run this first when debugging HTTP 403."
      ),
      positionals: [],
      options: [],
      examples: [
        ex("文本查看能力位与开关", "Inspect capabilities in text form", "ashell-cli whoami"),
        ex("机器可读检查是否有某项能力", "Check a capability programmatically", "ashell-cli --json whoami | jq '.scopes.caps'")
      ]
    },
    {
      name: "sessions",
      group: "discover",
      usage: "ashell-cli sessions [--json]",
      perm: bi("Agent 令牌或全局令牌（仅本令牌名下的会话）", "Agent or global token (only this token's own sessions)"),
      summary: bi(
        "列出当前令牌名下已打开的 agent 会话（<code>sid</code>、主机、空闲秒数）。<strong>不包含用户在 UI 打开的终端</strong>（后者用 <code>terminal-sessions</code>）。空闲 30 分钟的会话由服务端自动回收。",
        "List agent sessions currently owned by this token (sid, host, idle seconds). Does NOT include terminals opened by the user in the UI (use terminal-sessions for those). Sessions idle for 30 minutes are reaped automatically."
      ),
      positionals: [],
      options: [],
      examples: [
        ex("查看本令牌保留的连接", "Inspect cached connections", "ashell-cli sessions")
      ]
    },
    {
      name: "disconnect",
      group: "discover",
      usage: "ashell-cli disconnect <SID> [--json]",
      perm: bi("Agent 令牌或全局令牌（会话所有者）", "Agent or global token (session owner)"),
      summary: bi(
        "断开并关闭一个 agent 会话（由 <code>exec</code> / <code>connect</code> 创建）。<strong>不能用来断开 <code>terminal-sessions</code> 里的用户终端 sid</strong>。默认输出 <code>disconnected &lt;sid&gt;</code>；<code>--json</code> 输出 <code>{\"disconnected\": \"&lt;sid&gt;\"}</code>。",
        "Close an agent session opened by exec / connect. Cannot close terminal session IDs from terminal-sessions (those belong to the user's open tabs). Prints disconnected <sid> by default, or {\"disconnected\": \"<sid>\"} with --json."
      ),
      positionals: [
        p("<SID>", "string", true, "要断开的 agent 会话 ID（见 <code>sessions</code> 或 <code>exec --json</code> 输出）。", "Agent session ID to close (see sessions or exec --json output).")
      ],
      options: [],
      examples: [
        ex("主动释放一个不再使用的会话", "Release a session you no longer need", "ashell-cli sessions\nashell-cli disconnect <sid>")
      ]
    },
    {
      name: "terminal-sessions",
      group: "discover",
      usage: "ashell-cli terminal-sessions [--json]",
      perm: bi("全局令牌；或开启 allow_terminal 的 Agent 令牌（仅范围内 SSH 终端）", "Global token; or Agent token with allow_terminal (in-scope SSH terminals only)"),
      summary: bi(
        "列出用户当前在 AShell 里打开的、且本令牌有权复用的终端会话，输出 <code>sid</code>、类型（<code>ssh</code> / <code>telnet</code> / <code>serial</code> / <code>local</code>）、主机与完成信号（<code>hooked</code> / <code>marker</code> / <code>none</code>）。",
        "List active terminal sessions open in AShell that this token may reuse: sid, kind (ssh / telnet / serial / local), host, and completion signal (hooked / marker / none)."
      ),
      positionals: [],
      options: [],
      examples: [
        ex("找到用户已打开终端的 sid", "Find the sid of a terminal open on screen", "ashell-cli terminal-sessions")
      ]
    },

    /* ---------------- exec ---------------- */
    {
      name: "exec",
      group: "exec",
      usage: "ashell-cli exec <HOST> [--timeout <SEC>] [--fresh] [--close] [--allow-dangerous] [--json] -- <CMD>...",
      perm: bi("exec 能力位或全局令牌（目标须在令牌范围内）", "exec capability or global token (target must be in scope)"),
      summary: bi(
        "在远端主机执行一条非交互式命令并等待结果。默认复用该主机已有的 SSH 会话（先探活，断线自动重建）并在结束后保留连接。远端退出码原样透传。",
        "Run a non-interactive command on a remote host and wait for it to finish. Reuses an existing SSH session for that host by default (health-checked and rebuilt if dead) and keeps it open afterwards. Remote exit status passes through."
      ),
      intro: bi(
        "<code>cmd</code> 写在 <code>--</code> 之后；多个参数在 CLI 内以空格拼接，因此含引号、管道、<code>$()</code> 或重定向的命令请整体用一对单引号包住。<code>--close</code> 时无论成功失败都会尝试断开连接。",
        "Pass the command after <code>--</code>. Multiple tokens after <code>--</code> are joined with spaces inside the CLI, so wrap commands containing quotes, pipes, $(), or redirections in one pair of single quotes. With <code>--close</code>, disconnection is attempted whether the command succeeds or fails."
      ),
      positionals: [
        p("<HOST>", "string / integer", true,
          "目标主机 ID（整数）或精确主机名。纯数字字符串一律按 ID 匹配；同名主机有多个时会报错并提示改用 ID。目标必须在令牌授权范围内。",
          "Target host ID (integer) or exact host name. Purely numeric strings are always matched as IDs; duplicate host names fail with a hint to use the ID. Must be in the token's scope."),
        p("<CMD>...", "string (1+)", true,
          "要在远端执行的命令，写在 <code>--</code> 之后，不能为空。无 TTY、无状态 shell：<code>cd</code> / <code>export</code> 不跨调用保留。",
          "Command to run on the remote host, after --. Must not be empty. Non-TTY, stateless shell: cd / export do not persist across calls.")
      ],
      options: [
        opt("timeout", "--timeout <SEC>", "integer (u64)",
          "等待命令完成的超时秒数，范围 <code>1–120</code>。超时且未拿到退出码时 CLI 返回 <code>124</code>（与 GNU timeout 一致），远端进程可能仍在运行。",
          "Timeout in seconds for command completion, range 1–120. On timeout without an exit status, CLI exits 124 (like GNU timeout); the remote process may still be running.",
          { default: "30" }),
        opt("fresh", "--fresh", "bool",
          "强制新建会话（请求服务端不复用现有连接），即使该主机已有存活会话。",
          "Force a brand-new session instead of reusing an existing live session for the host.",
          { default: "false" }),
        opt("close", "--close", "bool",
          "执行完成后立即断开该会话（即用即断），不留给后续命令复用。无论执行成败都会尝试断开。",
          "Disconnect the session immediately after execution instead of keeping it for reuse. Disconnection is attempted on both success and failure.",
          { default: "false" }),
        opt("allow-dangerous", "--allow-dangerous", "bool",
          "请求放行服务端危险命令护栏。<strong>仅全局访问令牌按此参数生效</strong>；Agent 令牌忽略该参数，只看令牌自身的 <code>allow_dangerous</code> 开关。仅在向用户说明风险并获得明确同意后对当前这一条命令使用。",
          "Request bypassing the dangerous-command guardrail. <strong>Only honored for global access tokens</strong>; Agent tokens ignore it and use their own allow_dangerous setting. Pass it only after explaining the risk and receiving explicit user consent for this specific command.",
          { default: "false" })
      ],
      examples: [
        ex("常规巡检", "Routine health check", "ashell-cli exec prod-web -- 'uptime && df -h /'"),
        ex("带引号与管道的命令整体单引号包住", "Quote pipes and inner quotes as one argument", "ashell-cli exec 12 -- 'python3 -c \"print(1+2)\"'\nashell-cli exec 12 -- 'ps -eo pid,comm | grep nginx'"),
        ex("脚本判断退出码与连接复用状态", "Check exit status and reuse metadata in scripts", "ashell-cli --json exec prod-web -- 'test -f /etc/nginx/nginx.conf'\necho \"cli exit: $?\"")
      ]
    },
    {
      name: "terminal-exec",
      group: "exec",
      usage: "ashell-cli terminal-exec <SID> [--timeout <SEC>] [--allow-dangerous] [--json] -- <CMD>...",
      perm: bi("exec 能力位 + allow_terminal 的 Agent 令牌（仅范围内 SSH 终端），或全局令牌（含本地终端）", "Agent token with exec + allow_terminal (in-scope SSH terminals), or global token (incl. local terminals)"),
      summary: bi(
        "往用户已打开的终端会话注入一条命令并采集输出。命令出现在用户屏幕上，复用该 shell 的状态与 TTY（<code>cd</code>、<code>export</code>、<code>sudo -s</code> 的效果保留）。",
        "Inject a command into an open user terminal session and collect output. Typed visibly into that shell, preserving its state and TTY (cd, export, and sudo -s carry over)."
      ),
      positionals: [
        p("<SID>", "string", true,
          "终端会话 ID（由 <code>terminal-sessions</code> 获取），<strong>不是主机 ID，也不是 agent 会话 sid</strong>。",
          "Terminal session ID from terminal-sessions — NOT a host ID and not an agent session sid."),
        p("<CMD>...", "string (1+)", true,
          "要注入终端的命令，写在 <code>--</code> 后。禁止传入密码、交互确认或全屏/交互程序。",
          "Command to inject into the terminal after --. Never send passwords, interactive confirmations, or full-screen programs.")
      ],
      options: [
        opt("timeout", "--timeout <SEC>", "integer (u64)",
          "等待输出与完成信号的最大秒数（1–120），发送给服务端时转换为毫秒 <code>wait_ms</code>。",
          "Maximum seconds to wait for output and completion signals (1–120), sent to the server as wait_ms in milliseconds.",
          { default: "30" }),
        opt("allow-dangerous", "--allow-dangerous", "bool",
          "放行危险命令护栏（仅全局令牌按此参数生效；Agent 令牌看自身开关）。",
          "Request guardrail bypass (honored only for global tokens per call; Agent tokens use their own switch).",
          { default: "false" })
      ],
      examples: [
        ex("在用户终端现场查看状态", "Inspect state in the user's terminal context", "ashell-cli terminal-sessions\nashell-cli terminal-exec <sid> -- 'pwd && git status --short'"),
        ex("JSON 检查 exit_code / completion / timed_out", "Inspect exit_code / completion / timed_out via JSON", "ashell-cli --json terminal-exec <sid> -- 'make test' | jq '{exit_code, completion, timed_out, quiesced, truncated}'")
      ]
    },

    /* ---------------- hosts-write (dev) ---------------- */
    {
      name: "add-host",
      group: "hosts-write",
      since: "dev",
      usage: "ashell-cli add-host --name <NAME> --addr <ADDR> --user <USER> [OPTIONS]",
      perm: bi("host_write 能力位（Agent 令牌仅限授权目录、根目录 gid=0 不可写）或全局令牌", "host_write capability (Agent tokens limited to granted folders, gid=0 read-only) or global token"),
      summary: bi(
        "在 AShell 主机库中新增一台 <strong>SSH</strong> 主机（不支持创建 Telnet/串口主机）。密码由 AShell 加密存储、接口永不回显。新建主机的 SSH 主机密钥不会自动信任，首次 <code>exec</code> 前需在 AShell 界面确认指纹。",
        "Register a new SSH host in AShell (Telnet/serial hosts cannot be created here). Passwords are stored encrypted and never echoed back by the API. The new host's SSH host key is not auto-trusted — verify the fingerprint in the AShell UI before the first exec."
      ),
      positionals: [],
      groups: [
        { id: "basic", title: bi("基本连接信息", "Basic connection info") },
        { id: "auth", title: bi("认证凭据", "Authentication"), desc: bi("--password 与 --password-stdin 互斥。脚本与 Agent 优先使用 --password-stdin，避免密码进入 shell 历史与进程列表。", "Mutually exclusive: --password and --password-stdin. Prefer --password-stdin in scripts and agents so passwords stay out of shell history and process lists.") },
        { id: "placement", title: bi("目录、备注与跳板机", "Folder, note & jump host") }
      ],
      options: [
        opt("name", "--name <NAME>", "string", "主机显示名称（必填）。", "Host display name (required).", { required: true, group: "basic" }),
        opt("addr", "--addr <ADDR>", "string", "主机域名或 IP 地址（必填）。", "Hostname or IP address (required).", { required: true, group: "basic" }),
        opt("user", "--user <USER>", "string", "SSH 登录用户名（必填）。", "SSH login username (required).", { required: true, aliases: ["--username"], group: "basic" }),
        opt("port", "--port <PORT>", "u16 (1–65535)", "SSH 端口。", "SSH port.", { default: "22", group: "basic" }),
        opt("password", "--password <PASSWORD>", "string",
          "明文登录密码，服务端加密存储。会出现在本地 shell 历史与 <code>ps</code> 进程列表中，慎用。与 <code>--password-stdin</code> 互斥。",
          "Plaintext password (stored encrypted by AShell). Appears in shell history and process lists — use with care. Conflicts with --password-stdin.",
          { conflicts: ["--password-stdin"], group: "auth" }),
        opt("password-stdin", "--password-stdin", "bool",
          "从标准输入读取一行作为密码（只剥末尾 CR/LF，<strong>保留首尾空格</strong>；空输入或 EOF 报错退出 1）。与 <code>--password</code> 互斥。",
          "Read one line from stdin as the password (strips only trailing CR/LF, <strong>preserving leading/trailing spaces</strong>; empty input or EOF fails with exit 1). Conflicts with --password.",
          { default: "false", conflicts: ["--password"], group: "auth", example: "printf '%s\\n' \"$SSH_PASS\" | ashell-cli add-host --name web-1 --addr 10.0.0.5 --user root --gid 3 --password-stdin" }),
        opt("private-key-path", "--private-key-path <PATH>", "string",
          "私钥文件路径——是<strong>运行 AShell 服务端那台机器</strong>上的文件系统路径，建连时由服务端读取（接口不接收 PEM 文本）。",
          "Path to a private key file on the machine running the AShell server, read by the server at connect time (the API does not accept raw PEM text).",
          { group: "auth" }),
        opt("gid", "--gid <GID>", "integer (i64)",
          "目标目录 ID，用 <code>ashell-cli groups</code> 查询。Agent 令牌只能落在授权目录内，<strong>根目录 gid=0 对 Agent 令牌恒不可写</strong>。",
          "Target folder ID (query with ashell-cli groups). Agent tokens can only write into granted folders; root folder gid=0 is never writable by an Agent token.",
          { default: "0", group: "placement" }),
        opt("desc", "--desc <DESC>", "string", "备注说明，可通过响应中的 <code>desc</code> 确认。", "Free-form note; returned in the response as desc.", { group: "placement" }),
        opt("jump-host-id", "--jump-host-id <ID>", "integer (i64)",
          "跳板机的主机 ID，必须也是 SSH 主机且在令牌授权范围内。",
          "Host ID of an existing SSH jump host, which must also be inside the token's scope.",
          { group: "placement" })
      ],
      examples: [
        ex("在授权目录内新增密钥登录主机", "Add a key-based host into a granted folder", "ashell-cli groups\nashell-cli add-host --name web-1 --addr 10.0.0.5 --user deploy --gid 3 \\\n  --private-key-path /home/ashell/.ssh/id_ed25519 --desc \"生产 Web 1\"")
      ]
    },
    {
      name: "update-host",
      group: "hosts-write",
      since: "dev",
      usage: "ashell-cli update-host <HOST> [OPTIONS]",
      perm: bi("host_write 能力位或全局令牌（目标主机与新 gid / 跳板机都须在范围内）", "host_write capability or global token (target, new gid, and jump host must be in scope)"),
      summary: bi(
        "修改已有 SSH 主机的字段。<strong>未传入的字段保持原值不变</strong>（CLI 只把显式给出的字段发给后端）。至少提供一个修改项，否则报错退出 1。",
        "Modify fields of an existing SSH host. Omitted fields are left unchanged (the CLI only sends keys you explicitly pass). At least one change is required, otherwise it exits with code 1."
      ),
      positionals: [
        p("<HOST>", "string", true, "要修改的主机 ID 或精确名称。", "Host ID or exact name to modify.")
      ],
      groups: [
        { id: "identity", title: bi("连接字段", "Connection fields") },
        { id: "auth", title: bi("密码与私钥", "Password & key"), desc: bi("密码设值/清除开关两两互斥，不要同时传。", "Password value and clear flags conflict with each other — pass only one.") },
        { id: "placement", title: bi("目录、备注与跳板机", "Folder, note & jump host") }
      ],
      options: [
        opt("name", "--name <NAME>", "string", "新的主机名称。", "New display name.", { group: "identity" }),
        opt("addr", "--addr <ADDR>", "string", "新的地址（域名或 IP）。", "New hostname or IP.", { group: "identity" }),
        opt("user", "--user <USER>", "string", "新的登录用户名。", "New login username.", { aliases: ["--username"], group: "identity" }),
        opt("port", "--port <PORT>", "u16 (1–65535)", "新的 SSH 端口。", "New SSH port.", { group: "identity" }),
        opt("password", "--password <PASSWORD>", "string",
          "新密码（明文入参，服务端加密存储）。与 <code>--password-stdin</code>、<code>--clear-password</code> 互斥。",
          "New password (plaintext argument, encrypted at rest). Conflicts with --password-stdin and --clear-password.",
          { conflicts: ["--password-stdin", "--clear-password"], group: "auth" }),
        opt("password-stdin", "--password-stdin", "bool",
          "从标准输入读取一行新密码（保留首尾空格，空输入报错）。与 <code>--password</code>、<code>--clear-password</code> 互斥。",
          "Read a new password from stdin (preserves spaces, rejects empty input). Conflicts with --password and --clear-password.",
          { default: "false", conflicts: ["--password", "--clear-password"], group: "auth" }),
        opt("clear-password", "--clear-password", "bool",
          "显式清除已保存的密码（向服务端发送 <code>clear_password: true</code>）。",
          "Explicitly remove the stored password (sends clear_password: true).",
          { default: "false", conflicts: ["--password", "--password-stdin"], group: "auth" }),
        opt("private-key-path", "--private-key-path <PATH>", "string",
          "新的私钥文件路径（<strong>AShell 服务端所在机器</strong>上的路径）。",
          "New private key file path (on the machine running AShell).",
          { group: "auth" }),
        opt("gid", "--gid <GID>", "integer (i64)",
          "移动到目标目录 ID（Agent 令牌只能移到授权目录内）。",
          "Move host to this folder ID (Agent tokens can only move within granted folders).",
          { group: "placement" }),
        opt("desc", "--desc <DESC>", "string",
          "设置新备注（传空字符串可清空备注）。",
          "Set a new note (pass an empty string to clear it).",
          { group: "placement" }),
        opt("jump-host-id", "--jump-host-id <ID>", "integer (i64)",
          "设置新的跳板机主机 ID（须在令牌范围内）。与 <code>--no-jump-host</code> 互斥。",
          "Set a new jump host ID (must be in token scope). Conflicts with --no-jump-host.",
          { conflicts: ["--no-jump-host"], group: "placement" }),
        opt("no-jump-host", "--no-jump-host", "bool",
          "清除跳板机配置（向服务端发送 <code>clear_jump_host: true</code>）。与 <code>--jump-host-id</code> 互斥。",
          "Remove the jump host setting (sends clear_jump_host: true). Conflicts with --jump-host-id.",
          { default: "false", conflicts: ["--jump-host-id"], group: "placement" })
      ],
      examples: [
        ex("只改端口，其余字段不变", "Change only the SSH port", "ashell-cli update-host 12 --port 2222"),
        ex("通过 stdin 安全更换密码", "Rotate password safely via stdin", "printf '%s\\n' \"$NEW_PW\" | ashell-cli update-host web-1 --password-stdin"),
        ex("清除备注与跳板机", "Clear note and jump host", "ashell-cli update-host 12 --desc '' --no-jump-host")
      ]
    },
    {
      name: "delete-host",
      group: "hosts-write",
      since: "dev",
      usage: "ashell-cli delete-host <HOST> [--yes] [--json]",
      perm: bi("host_delete 能力位或全局令牌（主机须在令牌范围内）", "host_delete capability or global token (host must be in scope)"),
      summary: bi(
        "<strong>软删除</strong>一台主机（凭证保留，可用 <code>restore-host</code> 恢复）。不加 <code>--yes</code> 时只回显目标并以退出码 <code>2</code> 拒绝执行，因此非常适合先干跑确认目标。被其他主机当作跳板机引用时会拒绝删除（HTTP 400）。",
        "Soft-delete a host (credentials are kept and restore-host can bring it back). Without --yes, prints the target and refuses with exit code 2 — handy as a dry run. Refused with HTTP 400 if another host uses it as its jump host."
      ),
      positionals: [
        p("<HOST>", "string", true, "要删除的主机 ID 或精确名称（删除前先记下它的 <code>id</code>，软删后不再出现在 <code>hosts</code> 里）。", "Host ID or exact name to delete (note its numeric id beforehand: soft-deleted hosts disappear from hosts).")
      ],
      options: [
        opt("yes", "--yes", "bool",
          "确认执行软删除。省略时输出 stderr 提示 + 目标主机信息（若加 <code>--json</code> 则目标以 JSON 打到 stdout），并以退出码 <code>2</code> 结束、不删除。",
          "Confirm soft deletion. When omitted, prints a stderr notice plus the target host (JSON on stdout if --json) and exits with code 2 without deleting.",
          { default: "false" })
      ],
      examples: [
        ex("先预览目标，再确认删除", "Preview the target, then confirm deletion", "ashell-cli delete-host 12 ; echo \"exit=$?\"\n# 确认无误后再执行：\nashell-cli delete-host 12 --yes")
      ]
    },
    {
      name: "restore-host",
      group: "hosts-write",
      since: "dev",
      usage: "ashell-cli restore-host <ID> [--json]",
      perm: bi("host_delete 能力位或全局令牌（主机须在令牌范围内）", "host_delete capability or global token (host must be in scope)"),
      summary: bi(
        "恢复被软删除的主机。<strong>位置参数只接受数值主机 ID（i64），不接受名称</strong>（软删主机不在 <code>hosts</code> 列表中）。若所属目录已被删除、或跳板机仍处于删除态，返回 HTTP 409——先恢复依赖项。",
        "Restore a soft-deleted host. Takes a numeric host ID (i64) ONLY, not a name (soft-deleted hosts aren't listed by hosts). Fails with HTTP 409 if its folder was deleted or its jump host is still deleted — restore dependencies first."
      ),
      positionals: [
        p("<ID>", "integer (i64)", true, "被软删主机的数值 ID（clap 强类型解析，传非整数直接报参数错误、退出码 2）。", "Numeric ID of the soft-deleted host (parsed as i64 by clap; non-integers fail with exit 2).")
      ],
      options: [],
      examples: [
        ex("恢复 ID 为 12 的主机", "Restore host with ID 12", "ashell-cli restore-host 12")
      ]
    },

    /* ---------------- sftp (dev) ---------------- */
    {
      name: "sftp-ls",
      group: "sftp",
      since: "dev",
      usage: "ashell-cli sftp-ls <HOST> [PATH] [--close] [--json]",
      perm: bi("sftp 能力位 + 实际建会话所需的 exec 能力位（或全局令牌）", "sftp capability plus exec capability for opening the session (or global token)"),
      summary: bi(
        "通过 SFTP 列出远端目录内容。文本模式先打印路径，再逐行列出大小、类型、文件名（符号链接附 <code>-> 目标</code>）；JSON 返回 <code>{ path, files: [...] }</code>。",
        "List a remote directory over SFTP. Text mode prints the path, then size, type, and filename (with -> target for symlinks); JSON returns { path, files: [...] }."
      ),
      positionals: [
        p("<HOST>", "string", true, "目标 SSH 主机 ID 或精确名称。", "Target SSH host ID or exact name."),
        p("[PATH]", "string (optional)", false,
          "远端目录路径（非空时须为<strong>绝对路径</strong>）。省略时列出登录用户的家目录。",
          "Remote directory path (must be absolute when provided). Omit to list the user's home directory.")
      ],
      options: [
        opt("close", "--close", "bool", "本次操作完成后断开会话（默认保留复用）。", "Close the session after this operation (kept open by default).", { default: "false" })
      ],
      examples: [
        ex("查看家目录与 /var/log", "Inspect home directory and /var/log", "ashell-cli sftp-ls prod-web\nashell-cli sftp-ls prod-web /var/log")
      ]
    },
    {
      name: "sftp-put",
      group: "sftp",
      since: "dev",
      usage: "ashell-cli sftp-put <HOST> <LOCAL> <REMOTE> [--from-local] [--force] [--close] [--json]",
      perm: bi("sftp 能力位 + exec 会话能力位（或全局令牌）", "sftp capability + exec session capability (or global token)"),
      summary: bi(
        "把文件上传到远端主机的绝对路径。默认从 <strong>CLI 所在机器</strong>流式读取；加 <code>--from-local</code> 则改由服务端读取 <strong>AShell 所在机器</strong>的文件。目标已存在默认拒绝，须加 <code>--force</code> 覆盖。",
        "Upload a file to an absolute path on a remote host. By default streams from the machine running the CLI; --from-local instead makes the AShell server machine read a local file. Existing targets are never overwritten unless --force is set."
      ),
      positionals: [
        p("<HOST>", "string", true, "目标 SSH 主机 ID 或精确名称。", "Target SSH host ID or exact name."),
        p("<LOCAL>", "string", true,
          "源文件路径。默认是 CLI 所在机器可读的文件路径；与 <code>--from-local</code> 同用时时必须是 <strong>AShell 服务端机器上的绝对路径</strong>。",
          "Source file path. By default read on the CLI machine; with --from-local it must be an absolute path on the AShell server machine."),
        p("<REMOTE>", "string", true, "远端目标绝对路径（含文件名）。", "Absolute destination path on the remote host (including filename).")
      ],
      options: [
        opt("from-local", "--from-local", "bool",
          "改为从 <strong>AShell 服务端所在机器</strong>读取 <code>&lt;LOCAL&gt;</code> 指定的文件。等于授予 Agent 读取 AShell 机器文件的能力，只给可信 Agent。",
          "Read <LOCAL> from the AShell server machine instead of the CLI machine. Equivalent to letting the agent read files on the AShell host — grant only to trusted agents.",
          { default: "false" }),
        opt("force", "--force", "bool",
          "允许覆盖远端已存在的目标文件（默认拒绝并返回 409）。覆盖前先征得用户同意。",
          "Allow overwriting an existing remote target (otherwise refused with 409). Ask the user before overwriting.",
          { default: "false" }),
        opt("close", "--close", "bool", "本次操作完成后断开会话。", "Close the session after this operation.", { default: "false" })
      ],
      examples: [
        ex("从 CLI 机器上传配置（不覆盖已有文件）", "Upload config from the CLI machine (no overwrite)", "ashell-cli sftp-put prod-web ./app.conf /etc/app.conf"),
        ex("确认覆盖后更新文件", "Overwrite after confirmation", "ashell-cli sftp-put prod-web ./app.conf /etc/app.conf --force"),
        ex("读取 AShell 服务器上的备份包再上传", "Upload a backup stored on the AShell server machine", "ashell-cli sftp-put prod-web /srv/backups/app.tgz /tmp/app.tgz --from-local")
      ]
    },
    {
      name: "sftp-get",
      group: "sftp",
      since: "dev",
      usage: "ashell-cli sftp-get <HOST> <REMOTE> [--out <FILE> | --to-local <DIR>] [--force] [--close] [--json]",
      perm: bi("sftp 能力位 + exec 会话能力位（或全局令牌）", "sftp capability + exec session capability (or global token)"),
      summary: bi(
        "下载远端文件。默认<strong>流式</strong>下载到 CLI 所在机器（先写同目录临时文件，成功后原子改名，不留半截文件），传输过程没有 180s 总超时限制。加 <code>--to-local</code> 则改为由服务端直接落盘到 AShell 机器目录。",
        "Download a remote file. By default streams to the CLI machine via an atomic temp-file-then-rename flow with no 180s total transfer timeout. With --to-local, the server writes directly to a directory on the AShell machine instead."
      ),
      positionals: [
        p("<HOST>", "string", true, "目标 SSH 主机 ID 或精确名称。", "Target SSH host ID or exact name."),
        p("<REMOTE>", "string", true, "远端源文件的<strong>绝对路径</strong>。", "Absolute path of the remote source file.")
      ],
      options: [
        opt("out", "--out <FILE>", "path",
          "下载到 CLI 所在机器的这个具体文件路径；省略时使用远端文件名写入当前目录。与 <code>--to-local</code> 互斥。",
          "Write the download to this file path on the CLI machine; defaults to the remote basename in the current directory. Conflicts with --to-local.",
          { conflicts: ["--to-local"] }),
        opt("to-local", "--to-local <DIR>", "string",
          "改为把文件落到 <strong>AShell 服务端所在机器</strong>的这个目录（传服务端绝对目录路径；文件名取远端 basename，由服务端写入 <code>local_dir</code>）。与 <code>--out</code> 互斥。",
          "Instead save into this directory on the AShell server machine (server-side directory path; filename is the remote basename). Conflicts with --out.",
          { conflicts: ["--out"] }),
        opt("force", "--force", "bool",
          "允许覆盖已存在的本地/落盘目标。默认目标已存在时报错退出非零（流式模式为本地错误退出 1，--to-local 模式返回 409），原文件保持不动。",
          "Allow overwriting an existing destination. By default refuses with a non-zero exit (local exit 1 for streaming, HTTP 409 for --to-local) and leaves the existing file untouched.",
          { default: "false" }),
        opt("close", "--close", "bool", "本次操作完成后断开会话。", "Close the session after this operation.", { default: "false" })
      ],
      examples: [
        ex("下载日志到当前目录或指定文件", "Download logs to cwd or a specific file", "ashell-cli sftp-get prod-web /var/log/app.log\nashell-cli sftp-get prod-web /var/log/app.log --out ./logs/prod-web-app.log"),
        ex("落到 AShell 服务端机器的 /tmp", "Save to /tmp on the AShell server machine", "ashell-cli sftp-get prod-web /var/log/app.log --to-local /tmp")
      ]
    },

    /* ---------------- jobs (dev) ---------------- */
    {
      name: "job-start",
      group: "jobs",
      since: "dev",
      usage: "ashell-cli job-start <HOST> [--workdir <DIR>] [--allow-dangerous] -- <CMD>...",
      perm: bi("exec 能力位（同时受危险命令护栏约束）或全局令牌", "exec capability (subject to dangerous-command guardrails) or global token"),
      summary: bi(
        "在远端启动脱离会话的后台长任务（<code>nohup</code> 包装），解决 <code>exec</code> 最多 120 秒的限制。stdout/stderr、pid 与退出码文件都落在远端 <code>workdir</code>（默认 <code>~/.ashell-jobs</code>）。<strong>服务端不保存任务状态</strong>，必须记住返回的 <code>job_id</code>。",
        "Start a detached long-running background job on the remote host (nohup wrapper) to overcome exec's 120s cap. Stdout/stderr, pid, and exit-code files live in remote workdir (default ~/.ashell-jobs). The server keeps NO job state — save the returned job_id."
      ),
      intro: bi(
        "<strong>注意</strong>：<code>job-start</code> 不支持 <code>--close</code>，也没有 <code>--timeout</code>（任务本身在后台持续运行，超时上限不适用于它）。危险命令护栏同样生效，且 <code>nohup</code> / <code>sh -c</code> 包装不会绕过检测。",
        "Note: job-start has no --close flag and no --timeout flag (the job itself keeps running detached). Dangerous-command guardrails still apply, and wrapping in nohup / sh -c does not bypass detection."
      ),
      positionals: [
        p("<HOST>", "string", true, "目标 SSH 主机 ID 或精确名称。", "Target SSH host ID or exact name."),
        p("<CMD>...", "string (1+)", true, "要在后台执行的命令，写在 <code>--</code> 后（含引号/管道请整体单引号包住）。", "Command to run in the background, after -- (quote the whole command for pipes/quotes).")
      ],
      options: [
        opt("workdir", "--workdir <DIR>", "string",
          "远端存放日志、pid 与退出码文件的目录（支持绝对路径或 <code>~/...</code>，省略时为 <code>~/.ashell-jobs</code>）。后续 <code>job-status</code> / <code>job-logs</code> / <code>job-kill</code> / <code>jobs</code> 必须传同一个 <code>workdir</code> 与同一台主机。",
          "Remote directory for log, pid, and exit-code files (absolute or ~/...; defaults to ~/.ashell-jobs). Later jobs / job-status / job-logs / job-kill calls must pass the same host and workdir.",
          { default: "~/.ashell-jobs" }),
        opt("allow-dangerous", "--allow-dangerous", "bool",
          "放行危险命令护栏（仅全局令牌按次生效；Agent 令牌用自身开关）。须先获用户明确同意。",
          "Bypass dangerous-command guardrails (per-call only for global tokens; Agent tokens use their own switch). Require explicit user consent first.",
          { default: "false" })
      ],
      examples: [
        ex("启动发布脚本并记录 job id", "Start a release script and capture its job id", "ashell-cli --json job-start prod-web -- './scripts/release.sh'\n# 输出里拿到 job_id 后再用 job-status / job-logs 跟踪")
      ]
    },
    {
      name: "jobs",
      group: "jobs",
      since: "dev",
      usage: "ashell-cli jobs <HOST> [--workdir <DIR>] [--close] [--json]",
      perm: bi("exec 能力位或全局令牌", "exec capability or global token"),
      summary: bi(
        "列出指定远端 <code>workdir</code> 下扫描到的任务。<strong>注意命令名是 <code>jobs</code>，没有 <code>&lt;job&gt;</code> 参数</strong>。文本模式第二列是 <code>finished</code> 或 <code>running?</code>——后者只表示还没有退出码文件，可能是真在跑，也可能是被杀掉了。",
        "List jobs found in a remote workdir. Note the subcommand is jobs with no <job> argument. The second column in text mode is finished or running? — running? only means no exit file yet (could be running or killed)."
      ),
      positionals: [
        p("<HOST>", "string", true, "任务所在的主机 ID 或精确名称。", "Host ID or name where the jobs live.")
      ],
      options: [
        opt("workdir", "--workdir <DIR>", "string", "远端任务目录（须与启动时一致，默认 <code>~/.ashell-jobs</code>）。", "Remote job directory (must match startup, default ~/.ashell-jobs).", { default: "~/.ashell-jobs" }),
        opt("close", "--close", "bool", "本次查询后断开会话。", "Close the session after this query.", { default: "false" })
      ],
      examples: [
        ex("列出默认 workdir 下的任务", "List jobs in the default workdir", "ashell-cli jobs prod-web")
      ]
    },
    {
      name: "job-status",
      group: "jobs",
      since: "dev",
      usage: "ashell-cli job-status <HOST> <JOB> [--workdir <DIR>] [--close] [--json]",
      perm: bi("exec 能力位或全局令牌", "exec capability or global token"),
      summary: bi(
        "查询单个后台任务状态：<code>running</code>（运行中）/ <code>done</code>（已结束，附退出码）/ <code>gone</code>（pid 已不存在但无退出码文件，可能被外部杀死或主机重启）。",
        "Query one background job's state: running, done (with exit code), or gone (pid no longer exists and no exit file — possibly killed externally or host rebooted)."
      ),
      positionals: [
        p("<HOST>", "string", true, "任务所在主机 ID 或名称。", "Host ID or name of the job."),
        p("<JOB>", "string", true, "<code>job-start</code> 返回的任务 ID（<code>job_id</code>）。", "Job ID returned by job-start.")
      ],
      options: [
        opt("workdir", "--workdir <DIR>", "string", "启动时使用的远端目录（默认 <code>~/.ashell-jobs</code>）。", "Remote workdir used at startup (default ~/.ashell-jobs).", { default: "~/.ashell-jobs" }),
        opt("close", "--close", "bool", "查询完成后断开会话。", "Close the session after querying.", { default: "false" })
      ],
      examples: [
        ex("查看状态（注意 CLI 退出码语义）", "Check status (mind CLI exit code semantics)", "ashell-cli job-status prod-web <job-id>\n# 文本输出形如 running 或 done (exit 0)；本 CLI 进程只要查询成功就退出 0\nashell-cli --json job-status prod-web <job-id> | jq '{state, exit_code}'")
      ]
    },
    {
      name: "job-logs",
      group: "jobs",
      since: "dev",
      usage: "ashell-cli job-logs <HOST> <JOB> [--workdir <DIR>] [--bytes <N>] [--close] [--json]",
      perm: bi("exec 能力位或全局令牌", "exec capability or global token"),
      summary: bi(
        "读取远端任务日志末尾（服务端执行类似 <code>tail -c</code>），默认最多 <strong>200,000 字节（约 200KB）</strong>，最大 1,000,000 字节。只返回末尾 N 字节，<strong>不支持增量 offset</strong>。",
        "Read the tail of a remote job's log (server-side tail -c style), defaulting to 200,000 bytes (~200KB) and capped at 1,000,000 bytes. Returns only the last N bytes — no incremental offset support."
      ),
      positionals: [
        p("<HOST>", "string", true, "任务所在主机 ID 或名称。", "Host ID or name of the job."),
        p("<JOB>", "string", true, "任务 ID（<code>job_id</code>）。", "Job ID.")
      ],
      options: [
        opt("workdir", "--workdir <DIR>", "string", "启动时使用的远端目录（默认 <code>~/.ashell-jobs</code>）。", "Remote workdir used at startup (default ~/.ashell-jobs).", { default: "~/.ashell-jobs" }),
        opt("bytes", "--bytes <N>", "u32 (1–1000000)",
          "本次最多读取的字节数，范围 1–1,000,000。省略时按 200000 字节处理。输出被截断时 stderr 会提示。",
          "Maximum bytes to read in this call (1–1,000,000). Defaults to 200000 when omitted. Stderr notes when output was truncated.",
          { default: "200000" }),
        opt("close", "--close", "bool", "读取完成后断开会话。", "Close the session after reading.", { default: "false" })
      ],
      examples: [
        ex("读取末尾 50KB 日志", "Read the last 50KB of logs", "ashell-cli job-logs prod-web <job-id> --bytes 50000")
      ]
    },
    {
      name: "job-kill",
      group: "jobs",
      since: "dev",
      usage: "ashell-cli job-kill <HOST> <JOB> [--workdir <DIR>] [--close] [--json]",
      perm: bi("exec 能力位或全局令牌", "exec capability or global token"),
      summary: bi(
        "向任务启动时记录的 wrapper shell pid 发送 <code>SIGKILL</code>。<strong>重要限制</strong>：不会触发 EXIT trap（任务状态变 <code>gone</code> 而非 <code>done</code>），脚本派生出的子进程很可能继续存活；对已结束的任务也可能报告已终止，请用 <code>job-status</code> 和 <code>exec</code> 核对实际进程。",
        "Send SIGKILL to the wrapper shell pid recorded at startup. Important caveats: EXIT traps do not run (state becomes gone, not done), and child processes spawned by the script often keep running. Already-finished jobs may still report a kill — verify with job-status and exec."
      ),
      positionals: [
        p("<HOST>", "string", true, "任务所在主机 ID 或名称。", "Host ID or name of the job."),
        p("<JOB>", "string", true, "要终止的任务 ID。", "Job ID to terminate.")
      ],
      options: [
        opt("workdir", "--workdir <DIR>", "string", "启动时使用的远端目录（默认 <code>~/.ashell-jobs</code>）。", "Remote workdir used at startup (default ~/.ashell-jobs).", { default: "~/.ashell-jobs" }),
        opt("close", "--close", "bool", "操作完成后断开会话。", "Close the session after the operation.", { default: "false" })
      ],
      examples: [
        ex("终止任务并核对残留子进程", "Kill a job and check for surviving child processes", "ashell-cli job-kill prod-web <job-id>\nashell-cli job-status prod-web <job-id>\nashell-cli exec prod-web -- 'ps -ef | grep release.sh | grep -v grep'")
      ]
    },

    /* ---------------- integration ---------------- */
    {
      name: "audit",
      group: "integration",
      usage: "ashell-cli audit [--token-id <ID>] [--host-id <ID>] [--limit <N>] [-f] [--json]",
      perm: bi("<strong>仅全局访问令牌</strong>（Agent 令牌返回 401/403 并提示使用全局令牌）", "<strong>Global access token only</strong> (Agent tokens are refused with a hint to use a global token)"),
      summary: bi(
        "查看 AShell 记录的操作审计日志（主人视角数据）。默认返回最近 50 条；加 <code>-f</code> / <code>--follow</code> 后每 2 秒轮询一次新记录并持续打印到 Ctrl-C。",
        "Read AShell's agent audit log (owner-level data). Returns the latest 50 entries by default; with -f / --follow it polls for new records every 2 seconds until Ctrl-C."
      ),
      positionals: [],
      options: [
        opt("token-id", "--token-id <ID>", "integer (i64)", "只显示某个 Agent 令牌的审计记录（值为 <code>agent_tokens.id</code>）。", "Filter audit entries to a specific Agent token ID (agent_tokens.id)."),
        opt("host-id", "--host-id <ID>", "integer (i64)", "只显示针对某台主机的审计记录（值为 <code>hosts.id</code>）。", "Filter audit entries to a specific host ID (hosts.id)."),
        opt("limit", "--limit <N>", "integer (i64)", "每次返回的条数，范围 1–1000；跟随模式下也用于首屏与每轮查询条数。", "Entries per fetch, range 1–1000; also used for the initial page and each poll in follow mode.", { default: "50" }),
        opt("follow", "-f, --follow", "bool",
          "持续每 2 秒轮询新记录直到 Ctrl-C。<strong>与 <code>--json</code> 同用时不会持续跟随</strong>：代码在 <code>opts.json</code> 分支直接打印当前结果并返回退出码 0。",
          "Poll for new records every 2 seconds until Ctrl-C. <strong>When combined with --json, it does NOT follow</strong>: the JSON branch prints the current batch once and returns exit code 0.",
          { flag: "--follow", aliases: ["-f"], default: "false" })
      ],
      examples: [
        ex("跟随某台主机的实时审计", "Follow live audit events for one host", "ashell-cli --global-token \"$GT\" audit --host-id 12 --limit 20 -f"),
        ex("机器可读地取最近 100 条", "Fetch the latest 100 entries as JSON", "ashell-cli --global-token \"$GT\" --json audit --limit 100 | jq '.'")
      ]
    },
    {
      name: "mcp",
      group: "integration",
      usage: "ashell-cli mcp",
      perm: bi("由传入的凭据决定；stdout 专用于 MCP 协议，日志走 stderr", "Governed by the provided credential; stdout is reserved for MCP protocol, logs go to stderr"),
      summary: bi(
        "以 stdio 方式启动 MCP 服务端（供 Claude Code、Cursor、ZCode 等 AI Agent 客户端拉起）。所有 <code>/api/agent/*</code> 能力都通过 HTTP 调用同一套 AShell 授权接口，没有任何绕过服务端权限的后门。",
        "Start an MCP server over stdin/stdout to be launched by AI agent clients (Claude Code, Cursor, ZCode, etc.). Every tool call maps to an HTTP request against the same authorized AShell API — no backdoor around server permissions."
      ),
      intro: bi(
        "<strong>版本差异极大</strong>：v0.12.1 正式版只有 7 个工具且<strong>只支持 2026-07-28 无状态协议</strong>；<code>dev</code> 分支提供 21 个工具并同时兼容传统 <code>initialize</code> 握手（2024-11-05 至 2025-11-25）与 2026-07-28 无状态协议。具体客户端配置请阅读<a href=\"cli.html#mcp\" data-doc-link=\"cli.html#mcp\">指南：mcp</a>。此子命令本身没有专属选项，令牌与服务地址通过全局参数或环境变量注入（MCP 配置推荐用 <code>env</code>）。",
        "<strong>Large difference between versions</strong>: stable v0.12.1 exposes 7 tools and <strong>only supports stateless MCP 2026-07-28</strong>; the dev branch exposes 21 tools and supports both legacy initialize handshakes (2024-11-05 through 2025-11-25) and 2026-07-28 stateless requests. See <a href=\"cli.html#mcp\" data-doc-link=\"cli.html#mcp\">Guide: mcp</a> for client configuration. This subcommand has no flags of its own; pass credentials and server URL via global flags or environment variables (env block recommended in MCP configs)."
      ),
      positionals: [],
      options: [],
      examples: [
        ex("手工以 stdio 启动（一般由客户端自动拉起）", "Start manually over stdio (normally spawned by the client)", "ASHELL_SERVER=http://127.0.0.1:8090 ASHELL_TOKEN=ash_xxx ashell-cli mcp")
      ]
    },
    {
      name: "serve",
      group: "integration",
      usage: "ashell-cli serve [--host <HOST>] [--port <PORT>] [--bind <ADDR>] [--web-token <TOKEN>] [--force-key-file] [--dist <DIR>]",
      perm: bi("不需要客户端令牌；它本身就是启动 AShell 服务", "No client token required — it starts the AShell service itself"),
      summary: bi(
        "以 headless 方式启动本机 AShell 服务（与 <code>ashell-server</code> 共用同一 <code>ServeArgs</code> 入口），固定监听地址、持久化 <code>web-token</code>，无需打开桌面界面。阻塞运行直到 Ctrl-C / SIGTERM。",
        "Start a headless AShell service on the local machine (shares ServeArgs with ashell-server), with a fixed bind address and persistent web-token, no desktop UI required. Blocks until Ctrl-C / SIGTERM."
      ),
      intro: bi(
        "<strong>数据目录冲突警告</strong>：使用与桌面端相同的 <code>~/.ashell/</code> 数据目录与 SQLite 数据库，<strong>不要与桌面端同时运行</strong>，以免 SQLite 争用。另外，<code>serve</code> 下的 <code>--token</code> 是客户端 Agent 令牌参数，<strong>不是服务端访问令牌</strong>：dev 会打印 stderr 警告并忽略，v0.12.1 会静默忽略（都不生效）。服务端令牌请用 <code>--web-token</code>。（独立二进制 <code>ashell-server</code> 另保留 <code>--token</code> 兼容别名，但 <code>ashell-cli serve</code> 没有。）",
        "<strong>Data directory warning</strong>: serve uses the same ~/.ashell/ directory and SQLite database as the desktop app — <strong>do not run both at the same time</strong>. Also, --token on serve is the client Agent token flag, <strong>not</strong> the server access token: dev prints a stderr warning and ignores it, while v0.12.1 silently ignores it. Use --web-token for the server credential. (The standalone ashell-server binary has a legacy --token alias; ashell-cli serve does not.)"
      ),
      positionals: [],
      groups: [
        { id: "listen", title: bi("监听地址", "Listen address"), desc: bi("优先级：--bind（或 ASHELL_BIND） > --host + --port。", "Precedence: --bind (or ASHELL_BIND) > --host + --port.") },
        { id: "security", title: bi("服务端令牌与密钥存储", "Server token & key storage") },
        { id: "web", title: bi("Web 前端托管（可选）", "Optional web frontend hosting") }
      ],
      options: [
        opt("host", "--host <HOST>", "string",
          "监听的主机名或 IP（默认 <code>127.0.0.1</code>；IPv6 字面量自动加方括号）。与 <code>--bind</code> 同时给出时以 <code>--bind</code> 为准。对局域网开放须显式传 <code>--host 0.0.0.0</code> 并确保令牌足够强。",
          "Hostname or IP to listen on (default 127.0.0.1; IPv6 literals are bracketed automatically). Overridden by --bind. Use --host 0.0.0.0 deliberately to expose on LAN and protect it with a strong token.",
          { default: "127.0.0.1", group: "listen" }),
        opt("port", "--port <PORT>", "u16 (1–65535)",
          "监听端口（默认 <code>8090</code>）。clap 校验范围 1–65535（不接受 0）。",
          "Port to listen on (default 8090). Validated by clap to 1–65535 (0 is rejected).",
          { default: "8090", group: "listen" }),
        opt("bind", "--bind <ADDR>", "string",
          "完整监听地址 <code>host:port</code> 或 <code>[IPv6]:port</code>。优先级高于 <code>--host</code> 和 <code>--port</code>。",
          "Full listen address host:port or [IPv6]:port. Takes precedence over --host and --port.",
          { env: "ASHELL_BIND", group: "listen" }),
        opt("web-token", "--web-token <TOKEN>", "string",
          "服务端全局访问令牌。优先级：<code>--web-token</code>（或环境变量 <code>ASHELL_WEB_TOKEN</code>） &gt; <code>~/.ashell/web-token</code>。若文件不存在或为空，自动生成 32 字节随机数的 64 位十六进制令牌写入文件（Unix 权限 <code>0600</code>）；日志只记录保存路径、不回显令牌明文，用 <code>cat ~/.ashell/web-token</code> 查看。",
          "Server-wide access token. Precedence: --web-token (or ASHELL_WEB_TOKEN) > ~/.ashell/web-token. If missing or empty, a random 32-byte (64 hex char) token is generated and written with Unix mode 0600; logs record only the file path, not the secret — read it with cat ~/.ashell/web-token.",
          { env: "ASHELL_WEB_TOKEN", group: "security" }),
        opt("force-key-file", "--force-key-file", "bool",
          "跳过操作系统钥匙串，强制使用 <code>~/.ashell/secret.key</code> 文件作为加密主密钥（无头 Linux / 容器环境推荐）。实现上由 <code>serve</code> 自动设置内部环境变量；若手动设环境变量，源码读取的键名是 <code>ASHHELL_FORCE_KEY_FILE</code>（源码里多一个 H 的拼写现状），直接用本开关最稳妥。",
          "Skip the OS keyring and use ~/.ashell/secret.key as the master encryption key (recommended for headless Linux / containers). serve sets the internal env var for you when this flag is passed; if setting it manually, the source currently reads ASHHELL_FORCE_KEY_FILE (a three-H spelling typo in source), so prefer this flag.",
          { default: "false", group: "security" }),
        opt("dist", "--dist <DIR>", "path",
          "前端构建产物 <code>dist</code> 目录；指定后由本服务直接托管静态文件，浏览器打开 <code>http://&lt;bind&gt;/</code> 即可使用 Web 版 AShell（同源 API）。",
          "Path to a built frontend dist directory. When set, the server hosts static assets directly so browsers can open the AShell web UI from the same origin.",
          { group: "web", envByVersion: { dev: "ASHELL_DIST" } })
      ],
      examples: [
        ex("本机固定 127.0.0.1:8090 无头运行（推荐同时加文件密钥）", "Run locally on 127.0.0.1:8090 (file key recommended)", "ashell-cli serve --host 127.0.0.1 --port 8090 --force-key-file\n# 另开终端读取自动生成的长期全局令牌：\ncat ~/.ashell/web-token"),
        ex("同时托管 Web 前端到局域网（谨慎开放）", "Serve the web UI to LAN (expose deliberately)", "ashell-cli serve --bind 0.0.0.0:8090 --web-token \"$STRONG_TOKEN\" --force-key-file --dist ./dist")
      ]
    },
    {
      name: "completions",
      group: "integration",
      usage: "ashell-cli completions <SHELL>",
      perm: bi("无需令牌、无需运行 AShell（纯本地生成并立即退出）", "No token and no running AShell needed (generated locally, then exits immediately)"),
      summary: bi(
        "向标准输出打印指定 shell 的补全脚本。覆盖所有子命令与选项（以当前二进制编译进去的命令集为准），因此升级二进制后建议重新生成一次补全文件。",
        "Print a shell completion script to stdout. Covers the subcommands and options compiled into that binary, so regenerate completions after upgrading ashell-cli."
      ),
      positionals: [
        p("<SHELL>", "enum", true, "目标 shell 类型（位置参数，直接跟名称，无横线）。", "Target shell (positional argument, plain name without dashes).", {
          choices: ["bash", "zsh", "fish", "powershell", "elvish"]
        })
      ],
      options: [],
      examples: [
        ex("临时在当前 zsh 会话加载", "Load into the current zsh session", "source <(ashell-cli completions zsh)"),
        ex("安装到 bash 用户补全目录", "Install for bash per-user completions", "mkdir -p ~/.local/share/bash-completion/completions\nashell-cli completions bash > ~/.local/share/bash-completion/completions/ashell-cli")
      ]
    }
  ];

  /* ---------------- MCP 工具（21 个，7 个在 v0.12.1 已有） ---------------- */
  var commonDangerDesc = bi(
    "请求放行危险命令护栏，默认 <code>false</code>。仅全局访问令牌会采纳 <code>true</code>；Agent 令牌始终看自身开关。只有在对话中向用户说明风险并获得明确同意后才传 <code>true</code>。",
    "Request dangerous-command bypass (default false). Only honored for global access tokens; Agent tokens always follow their own switch. Pass true only after explaining risk and receiving explicit user consent in the conversation."
  );

  var mcpTools = [
    {
      name: "list_hosts",
      cli: "hosts",
      capability: "all tokens",
      summary: bi(
        "列出当前令牌有权访问的主机（id、名称、地址、端口、协议、用户名、目录等）。",
        "List hosts this token is authorized to access (id, name, address, port, protocol, username, folder). "
      ),
      params: []
    },
    {
      name: "connect",
      cli: null,
      mcpOnly: true,
      capability: "cap: exec",
      summary: bi(
        "可选的预热操作：为某台主机建立或复用一个会话并返回 <code>sid</code>。普通执行不必先调它——dev 版 <code>exec</code> 可直接传 <code>host</code>（但在 v0.12.1 中 <code>exec</code> 必须传 <code>sid</code>，需先 connect）。",
        "Optional pre-warming: open or reuse a session to a host and return its sid. Not needed before dev's exec (which accepts host directly), but REQUIRED before exec on v0.12.1 (whose exec only accepts sid)."
      ),
      params: [
        p("host", "string", true, "主机 ID（数字转字符串）或精确主机名。", "Host ID (number as string) or exact host name."),
        p("fresh", "boolean", false, "是否强制新建全新会话而不是复用同主机的存活会话。", "Force a brand-new session instead of reusing a live one for the same host.", { default: "false" })
      ]
    },
    {
      name: "exec",
      cli: "exec",
      capability: "cap: exec",
      summary: bi(
        "在主机上执行一条命令并等待结束。直接传 <code>host</code>（自动建连/复用，无需先 connect）或传 <code>sid</code>；两者都传时 <strong><code>host</code> 优先</strong>，都不传或空字符串则报错。返回文本含首行状态（<code>exit_code: N</code> 或超时提示）与 stdout / stderr。",
        "Run a command on a host and wait. Pass host (auto session open/reuse, no connect required) or sid; host wins if both are given, and at least one non-empty value is required at runtime. Returns text with a leading status line (exit_code: N or timeout note) plus stdout / stderr."
      ),
      params: [
        p("host", "string", false, "主机 ID 或精确主机名。传入时自动打开或复用会话。", "Host ID or exact name; automatically opens or reuses a session."),
        p("sid", "string", false, "已有会话的 sid（来自 connect）。与 host 同传时 host 优先。", "Existing session ID from connect. host takes precedence when both are passed."),
        p("cmd", "string", true, "要执行的远端命令。无状态 shell：用绝对路径或 <code>cd /dir &amp;&amp; cmd</code>；不要跑 vim/top/less/tail -f 等交互程序。", "Remote command to run. Stateless shell: use absolute paths or cd /dir && cmd; never run interactive programs like vim/top/less/tail -f."),
        p("timeout_ms", "integer", false, "等待的硬上限毫秒数，别名 <code>wait_ms</code>。", "Hard cap in milliseconds to wait; alias wait_ms.", { default: "30000", aliases: ["wait_ms"] }),
        p("allow_dangerous", "boolean", false, commonDangerDesc.zh, commonDangerDesc.en, { default: "false" })
      ],
      byVersion: {
        stable: {
          summary: bi(
            "<strong>v0.12.1 版本</strong>：在指定 <code>sid</code> 上执行命令（必须先用 <code>connect</code> 获取 sid；不支持传 <code>host</code>）。返回文本包含 exit_code 与 stdout/stderr。",
            "v0.12.1 version: runs a command on the given sid (you MUST call connect first to obtain a sid; host is not supported). Returns text containing exit_code and stdout/stderr."
          ),
          params: [
            p("sid", "string", true, "会话 ID（必须先调用 <code>connect</code> 获取）。传 <code>host</code> 在 v0.12.1 无效（未知字段被静默忽略）。", "Session ID (must call connect first). Passing host does nothing in v0.12.1 (unknown fields are silently ignored)."),
            p("cmd", "string", true, "要执行的远端命令（字符串）。", "Command string to run on the remote host."),
            p("timeout_ms", "integer", false, "等待毫秒数（默认 30000，夹紧范围 1–120000）。<strong>v0.12.1 不支持别名 <code>wait_ms</code></strong>。", "Milliseconds to wait (default 30000, clamped to 1–120000). Alias wait_ms is NOT supported in v0.12.1.", { default: "30000" }),
            p("allow_dangerous", "boolean", false, "仅全局令牌生效的按次放行开关。", "Per-call guardrail bypass (global tokens only).", { default: "false" })
          ]
        }
      }
    },
    {
      name: "disconnect",
      cli: "disconnect",
      capability: "cap: exec",
      summary: bi(
        "关闭一个由 <code>connect</code>（或 agent 会话）创建的会话。",
        "Close a session opened with connect (or an existing agent session)."
      ),
      params: [
        p("sid", "string", true, "要关闭的会话 ID。", "Session ID to close.")
      ]
    },
    {
      name: "list_sessions",
      cli: "sessions",
      capability: "cap: exec",
      summary: bi(
        "列出当前令牌名下已打开的会话（sid、主机、空闲秒数）。空闲 30 分钟的会话会被自动关闭。",
        "List sessions currently open for this token (sid, host, idle seconds). Idle sessions are reaped after 30 minutes."
      ),
      params: []
    },
    {
      name: "list_terminal_sessions",
      cli: "terminal-sessions",
      capability: "allow_terminal",
      summary: bi(
        "列出用户在 AShell 打开的、当前令牌可复用的终端（含 <code>kind</code>、<code>host</code>、<code>completion</code>）。能力位过滤只检查 <code>allow_terminal</code>（不要求 <code>exec</code>）；全局令牌可见所有终端含本地终端。",
        "List user terminals open in AShell that this token may reuse (kind, host, completion). Visibility filtering checks allow_terminal only (not exec); global tokens see all terminals including local ones."
      ),
      params: []
    },
    {
      name: "terminal_exec",
      cli: "terminal-exec",
      capability: "exec + allow_terminal",
      summary: bi(
        "往用户已打开的可见终端注入命令并收集输出。shell 有状态、有 TTY；命令对用户可见。<strong>绝不发送密码、确认输入或全屏交互程序</strong>。<code>completion=none</code> 时退出码为 null。超时参数规范名为 <code>timeout_ms</code>（兼容 <code>wait_ms</code>）。",
        "Inject a command into a visible user terminal and collect output. Stateful shell with TTY; visible to the user. Never send passwords, confirmations, or full-screen programs. exit_code is null when completion=none. Canonical timeout parameter is timeout_ms (alias wait_ms)."
      ),
      params: [
        p("sid", "string", true, "来自 <code>list_terminal_sessions</code> 的终端会话 ID。", "Terminal session ID from list_terminal_sessions."),
        p("cmd", "string", true, "要注入的命令（允许多行，自动追加末尾换行）。", "Command to inject (multi-line allowed; trailing newline added automatically)."),
        p("timeout_ms", "integer", false, "等待输出的硬上限毫秒数（夹紧 1–120000）。", "Hard cap in milliseconds for waiting on output (clamped to 1–120000).", { default: "30000", aliases: ["wait_ms"] }),
        p("allow_dangerous", "boolean", false, "放行危险命令护栏（仅全局令牌生效）。", "Guardrail bypass (global tokens only).", { default: "false" })
      ],
      byVersion: {
        stable: {
          summary: bi(
            "<strong>v0.12.1 版本</strong>：往用户终端注入命令。注意此版本规范参数名是 <code>wait_ms</code>（不是 <code>timeout_ms</code>），且未知字段会被静默忽略——传错参数名会悄悄退回默认 30000ms！",
            "v0.12.1 version: injects into a user terminal. The canonical timeout parameter is wait_ms (NOT timeout_ms), and unknown fields are silently ignored — a wrong parameter name silently falls back to 30000ms!"
          ),
          params: [
            p("sid", "string", true, "终端会话 ID（来自 <code>list_terminal_sessions</code>）。", "Terminal session ID from list_terminal_sessions."),
            p("cmd", "string", true, "要注入终端的命令字符串。", "Command string to inject into the terminal."),
            p("wait_ms", "integer", false, "等待毫秒数（默认 30000，夹紧 1–120000）。v0.12.1 请直接用 <code>wait_ms</code>，传 <code>timeout_ms</code> 会被当未知字段忽略。", "Milliseconds to wait (default 30000, clamped 1–120000). Use wait_ms on v0.12.1 — timeout_ms is treated as an unknown field and ignored.", { default: "30000" }),
            p("allow_dangerous", "boolean", false, "放行危险命令护栏（仅全局令牌生效）。", "Guardrail bypass (global tokens only).", { default: "false" })
          ]
        }
      }
    },
    {
      name: "add_host",
      cli: "add-host",
      since: "dev",
      capability: "cap: host_write",
      summary: bi(
        "新增一台 SSH 主机。Agent 令牌只能建在授权目录内（根目录 gid=0 不可写），跳板机也须在范围内。密码加密存储且不回显；新主机密钥需在 AShell UI 中先信任。",
        "Register a new SSH host. Agent tokens can only create hosts inside granted folders (gid=0 root is never writable) and jump hosts must be in scope. Passwords are stored encrypted and never returned; trust the new host key in the UI first."
      ),
      params: [
        p("name", "string", true, "主机显示名称。", "Host display name."),
        p("addr", "string", true, "主机域名或 IP。", "Hostname or IP address."),
        p("username", "string", true, "登录用户名（兼容别名 <code>user</code>）。", "Login username (alias user).", { aliases: ["user"] }),
        p("port", "integer", false, "SSH 端口（u32，默认 22，服务端校验 1–65535）。", "SSH port (u32, default 22; validated server-side to 1–65535).", { default: "22" }),
        p("password", "string", false, "登录密码（加密存储）。密钥登录可不传。", "Login password (stored encrypted). Omit for key-based auth."),
        p("private_key_path", "string", false, "私钥文件路径（<strong>AShell 服务端所在机器</strong>上的路径）。", "Private key file path on the AShell server machine."),
        p("gid", "integer", false, "目标目录 ID（Agent 令牌不能写根目录 0）。", "Target folder ID (Agent tokens cannot write to root 0).", { default: "0" }),
        p("desc", "string", false, "自由备注。", "Free-form note."),
        p("jump_host_id", "integer", false, "跳板机主机 ID（须在令牌范围内）。", "Jump host ID (must be in token scope).")
      ]
    },
    {
      name: "delete_host",
      cli: "delete-host",
      since: "dev",
      capability: "cap: host_delete",
      summary: bi(
        "软删除一台主机（保留凭证可恢复）。被其他主机当作跳板机引用时拒绝。<code>confirm</code> 在 schema 中必填；传 <code>false</code> 时不删除，只返回目标信息并以 <code>isError</code> 结果提示需要确认。",
        "Soft-delete a host (credentials kept, restorable). Refused if referenced as a jump host. confirm is required by schema; confirm=false deletes nothing and returns a tool result with isError explaining confirmation is needed."
      ),
      params: [
        p("host", "string", true, "主机 ID（数字）或精确主机名。", "Host ID (number) or exact host name."),
        p("confirm", "boolean", true, "必须为 <code>true</code> 才真正删除，且只能在用户明确同意删除该主机后设置。", "Must be true to actually delete, set only after the user explicitly approves deleting this specific host.")
      ]
    },
    {
      name: "restore_host",
      cli: "restore-host",
      since: "dev",
      capability: "cap: host_delete",
      summary: bi(
        "恢复被软删除的主机。只接受数值 <code>id</code>。所属目录已删或跳板机仍删除态时返回 409。",
        "Restore a soft-deleted host. Takes numeric id only. Fails with 409 if its folder is deleted or its jump host is still deleted."
      ),
      params: [
        p("id", "integer", true, "被软删主机的数值 ID。", "Numeric ID of the soft-deleted host.")
      ]
    },
    {
      name: "list_groups",
      cli: "groups",
      since: "dev",
      capability: "all tokens",
      summary: bi(
        "列出当前令牌被授权的目录（id、parent_id、name、level），用于给 <code>add_host</code> / <code>update_host</code> 选择合法的 <code>gid</code>。",
        "List folders this token is authorized for (id, parent_id, name, level), for choosing valid gid values for add_host / update_host."
      ),
      params: []
    },
    {
      name: "whoami",
      cli: "whoami",
      since: "dev",
      capability: "all tokens",
      summary: bi(
        "返回当前凭据的名称、前缀、能力位、授权范围、危险命令/终端复用开关与过期时间（不含令牌明文）。遇到 403 时调用它自查。",
        "Describe the active credential's name, prefix, capabilities, scopes, dangerous-command and terminal switches, and expiry (never the token secret). Call it when a tool is refused with 403."
      ),
      params: []
    },
    {
      name: "update_host",
      cli: "update-host",
      since: "dev",
      capability: "cap: host_write",
      summary: bi(
        "修改已有 SSH 主机，未传字段保持不变。设值与清除开关不要同时传（如 <code>password</code> 与 <code>clear_password</code>、<code>jump_host_id</code> 与 <code>clear_jump_host</code>）。与 CLI 不同，MCP 工具层面未强制要求至少一个字段，但服务端仍会拒绝非法/空修改。",
        "Update an existing SSH host; omitted fields stay unchanged. Never pass a value together with its clear flag (password + clear_password, jump_host_id + clear_jump_host). Unlike the CLI, the MCP wrapper itself does not pre-check 'at least one field' locally — behavior of empty updates is up to server-side validation."
      ),
      params: [
        p("host", "string", true, "主机 ID 或精确名称。", "Host ID or exact name."),
        p("name", "string", false, "新名称。", "New display name."),
        p("addr", "string", false, "新地址。", "New address."),
        p("username", "string", false, "新登录用户名（别名 <code>user</code>）。", "New username (alias user).", { aliases: ["user"] }),
        p("port", "integer", false, "新 SSH 端口（u32）。", "New SSH port (u32)."),
        p("password", "string", false, "新密码（加密存储，不回显）。", "New password (stored encrypted, never returned)."),
        p("clear_password", "boolean", false, "设为 <code>true</code> 清除密码；与 <code>password</code> 互斥。", "Set true to remove stored password; mutually exclusive with password.", { default: "false" }),
        p("private_key_path", "string", false, "新私钥路径（AShell 服务端机器上的路径）。", "New private key path (on the AShell server machine)."),
        p("gid", "integer", false, "移动到目录 ID（须在范围内）。", "Move to folder ID (must be in scope)."),
        p("desc", "string", false, "新备注。", "New note."),
        p("jump_host_id", "integer", false, "新跳板机 ID（与 <code>clear_jump_host</code> 互斥）。", "New jump host ID (mutually exclusive with clear_jump_host)."),
        p("clear_jump_host", "boolean", false, "设为 <code>true</code> 清除跳板机（与 <code>jump_host_id</code> 互斥）。", "Set true to remove the jump host (mutually exclusive with jump_host_id).", { default: "false" })
      ]
    },
    {
      name: "sftp_list",
      cli: "sftp-ls",
      since: "dev",
      capability: "cap: sftp",
      summary: bi(
        "通过 SFTP 列目录（名称、类型、大小、链接目标）。规范路径参数名为 <code>path</code>，别名 <code>remote</code>；省略时列家目录，传入时须为绝对路径。",
        "List a remote directory over SFTP (name, type, size, symlink target). Canonical path parameter is path, alias remote; omit for home directory, or pass an absolute path."
      ),
      params: [
        p("host", "string", true, "主机 ID 或精确名称。", "Host ID or exact name."),
        p("path", "string", false, "远端绝对路径；默认列家目录。别名 <code>remote</code>。", "Absolute remote path; defaults to home directory. Alias remote.", { aliases: ["remote"] })
      ]
    },
    {
      name: "sftp_download",
      cli: "sftp-get",
      since: "dev",
      capability: "cap: sftp",
      summary: bi(
        "读取远端文件并作为<strong>文本</strong>返回（UTF-8 有损转换），流式读到 <code>max_bytes</code> 即停止。规范路径参数名为 <code>remote</code>，别名 <code>path</code>。<strong>不要用于二进制文件</strong>；二进制/大文件改用 CLI <code>sftp-get</code>。",
        "Read a remote file and return it as text (UTF-8 lossy), streaming up to max_bytes. Canonical path parameter is remote, alias path. Do not use for binary files — use the ashell-cli sftp-get CLI command for binary or large files."
      ),
      params: [
        p("host", "string", true, "主机 ID 或精确名称。", "Host ID or exact name."),
        p("remote", "string", true, "远端文件绝对路径（别名 <code>path</code>）。", "Absolute remote file path (alias path).", { aliases: ["path"] }),
        p("max_bytes", "integer", false, "返回字节上限（默认 200,000，最大 1,000,000）；超出部分截断并标记 <code>truncated</code>。", "Byte cap for returned content (default 200,000, max 1,000,000); beyond the cap is cut and reported as truncated.", { default: "200000" })
      ]
    },
    {
      name: "sftp_upload",
      cli: "sftp-put",
      since: "dev",
      capability: "cap: sftp",
      summary: bi(
        "把 UTF-8 文本内容写入远端文件（规范路径参数 <code>remote</code>，别名 <code>path</code>）。默认<strong>不覆盖</strong>已存在文件，覆盖前先问用户并传 <code>force: true</code>。二进制或大文件请用 CLI <code>sftp-put</code>。",
        "Write UTF-8 text content to a remote file (canonical path parameter remote, alias path). Never overwrites by default; ask the user and pass force: true to overwrite. Use CLI sftp-put for binary or large files."
      ),
      params: [
        p("host", "string", true, "主机 ID 或精确名称。", "Host ID or exact name."),
        p("remote", "string", true, "远端文件绝对路径（别名 <code>path</code>）。", "Absolute remote file path (alias path).", { aliases: ["path"] }),
        p("content", "string", true, "要写入的 UTF-8 文本内容。", "UTF-8 text content to write."),
        p("force", "boolean", false, "是否允许覆盖已存在目标。", "Allow overwriting an existing target.", { default: "false" })
      ]
    },
    {
      name: "job_start",
      cli: "job-start",
      since: "dev",
      capability: "cap: exec",
      summary: bi(
        "启动后台长任务（&gt;120s 任务用它），返回 <code>job_id</code> 与远端文件路径。服务端不存状态——务必记住 <code>job_id</code>，后续始终传同一 <code>host</code> 和 <code>workdir</code>。护栏同样检查包装后的命令行。",
        "Start a long-running background job (>120s commands) and return job_id plus remote file paths. The server keeps no state — remember job_id and always reuse the same host and workdir. Guardrails inspect the full wrapped command too."
      ),
      params: [
        p("host", "string", true, "主机 ID 或精确名称。", "Host ID or exact name."),
        p("cmd", "string", true, "要在后台运行的命令。", "Command to run in the background."),
        p("workdir", "string", false, "远端日志/退出码/pid 文件目录（绝对路径或 <code>~/...</code>）。", "Remote directory for log/exit/pid files (absolute or ~/...).", { default: "~/.ashell-jobs" }),
        p("allow_dangerous", "boolean", false, "放行危险命令护栏（仅全局令牌按次生效）。", "Guardrail bypass (per-call for global tokens only).", { default: "false" })
      ]
    },
    {
      name: "list_jobs",
      cli: "jobs",
      since: "dev",
      capability: "cap: exec",
      summary: bi(
        "列出远端目录下的后台任务文件。<code>finished=true</code> 表示退出码文件已存在；任务在 AShell 重启后依然存在。",
        "List background jobs in a remote workdir. finished=true means the exit-code file exists; jobs survive AShell restarts."
      ),
      params: [
        p("host", "string", true, "主机 ID 或精确名称。", "Host ID or exact name."),
        p("workdir", "string", false, "远端任务目录。", "Remote workdir.", { default: "~/.ashell-jobs" })
      ]
    },
    {
      name: "job_status",
      cli: "job-status",
      since: "dev",
      capability: "cap: exec",
      summary: bi(
        "查询后台任务状态：<code>running</code> / <code>done</code>（含退出码）/ <code>gone</code>（pid 已死且无退出码，可能被杀死或主机重启）。",
        "Check a background job: running / done (with exit code) / gone (pid dead and no exit file — may have been killed or host rebooted)."
      ),
      params: [
        p("host", "string", true, "主机 ID 或精确名称。", "Host ID or exact name."),
        p("job", "string", true, "<code>job_start</code> 返回的任务 ID。", "Job ID returned by job_start."),
        p("workdir", "string", false, "启动时使用的远端目录。", "Remote workdir used at startup.", { default: "~/.ashell-jobs" })
      ]
    },
    {
      name: "job_logs",
      cli: "job-logs",
      since: "dev",
      capability: "cap: exec",
      summary: bi(
        "读取后台任务日志末尾（最后 <code>bytes</code> 字节），返回输出、总大小与截断标志。需要更多进展时轮询它，而不是重跑任务。",
        "Read the tail of a background job's log (last bytes bytes), returning output, total size, and truncation flag. Poll this for progress instead of re-running the job."
      ),
      params: [
        p("host", "string", true, "主机 ID 或精确名称。", "Host ID or exact name."),
        p("job", "string", true, "任务 ID。", "Job ID."),
        p("workdir", "string", false, "启动时使用的远端目录。", "Remote workdir used at startup.", { default: "~/.ashell-jobs" }),
        p("bytes", "integer", false, "本次读取字节上限（服务端夹紧至 1–1,000,000）。", "Byte cap for this read (clamped server-side to 1–1,000,000).", { default: "200000" })
      ]
    },
    {
      name: "job_kill",
      cli: "job-kill",
      since: "dev",
      capability: "cap: exec",
      summary: bi(
        "向记录的任务 shell pid 发送 SIGKILL，之后状态变 <code>gone</code>（无退出码）。<strong>子进程可能存活</strong>；只终止你启动的或用户明确要求停止的任务。",
        "Send SIGKILL to the recorded shell pid, after which the job reports gone (no exit code). Child processes may survive. Only kill jobs you started or the user explicitly asked to stop."
      ),
      params: [
        p("host", "string", true, "主机 ID 或精确名称。", "Host ID or exact name."),
        p("job", "string", true, "任务 ID。", "Job ID."),
        p("workdir", "string", false, "启动时使用的远端目录。", "Remote workdir used at startup.", { default: "~/.ashell-jobs" })
      ]
    }
  ];

  // MCP 参数构造复用 p()（其 flag 字段即参数名），这里统一补齐 name 字段供参数表读取
  for (var ti = 0; ti < mcpTools.length; ti++) {
    var tparams = mcpTools[ti].params || [];
    for (var pi = 0; pi < tparams.length; pi++) {
      if (!tparams[pi].name) tparams[pi].name = tparams[pi].flag;
    }
    if (mcpTools[ti].byVersion) {
      for (var vk in mcpTools[ti].byVersion) {
        if (!Object.prototype.hasOwnProperty.call(mcpTools[ti].byVersion, vk)) continue;
        var vparams = mcpTools[ti].byVersion[vk].params || [];
        for (var vp = 0; vp < vparams.length; vp++) {
          if (!vparams[vp].name) vparams[vp].name = vparams[vp].flag;
        }
      }
    }
  }

  window.ASHELL_CLI_DATA = {
    meta: {
      stableTag: "v0.12.1",
      stableCommit: "4627fec",
      devBranch: "dev",
      stableCommands: 10,
      stableMcpTools: 7
    },
    groups: groups,
    globalOptions: globalOptions,
    commands: commands,
    mcpTools: mcpTools
  };
})();
