AShell CLI (ashell-cli) v{{VERSION}}

Agent 授权接口的命令行客户端，同时可作为 MCP（stdio）服务端供 AI Agent 调用。
权限由传给它的凭据决定：
  - Agent 令牌（「设置 → Agent 访问令牌」签发）：只能访问被显式授权的目录（含子树）
    与主机，且只能执行命令；
  - 全局访问令牌（「设置 → Agent 访问令牌 → 全局令牌」查看）：不限主机范围，还能复用
    界面上已打开的终端（含本地终端）。
所有命令都会记审计。

用法
  ashell-cli hosts                          列出授权范围内的主机
  ashell-cli exec <host> -- <command>       执行一条命令（默认复用该主机会话并保留）
  ashell-cli sessions                       列出本令牌名下的会话
  ashell-cli disconnect <sid>               断开会话
  ashell-cli terminal-sessions              列出可复用的已激活终端会话
  ashell-cli terminal-exec <sid> -- <cmd>   往已激活的终端会话注入命令
  ashell-cli mcp                            以 stdio 方式启动 MCP 服务端
  ashell-cli completions <shell>            输出 shell 补全脚本（bash/zsh/fish/powershell/elvish）
  ashell-cli serve [--host H] [--port P]    以 headless 方式启动本机服务（也可 --bind ADDR；无需桌面端，勿与桌面端同时运行）

  主机可写 id 或名称；`--` 之后的内容原样作为命令执行。
  exec 的退出码透传远端命令退出码，超时为 124。

凭据
  --token <TOKEN>          Agent 令牌
  --global-token <TOKEN>   全局访问令牌（与 --token 互斥）
  优先级：命令行参数 > 环境变量 ASHELL_TOKEN / ASHELL_GLOBAL_TOKEN >
  ~/.ashell/cli-token（仅 Agent 令牌）。全局令牌只认参数，不会读本机的令牌文件。
  桌面端的服务端口每次启动随机分配，服务地址与令牌在同一个「查看」弹窗里给出。

会话复用
  同一台主机已有会话时默认直接复用连接（复用前先探活，连接已断自动重建），
  多轮命令不必每次重新 SSH 握手。会话 30 分钟空闲自动回收，每个令牌最多同时 16 条。
  --fresh  强制新建会话
  --close  执行完立即断开（即用即断）

复用已打开的终端
  terminal-exec 借用的是用户屏幕上的那条 shell：有状态、有 TTY，命令对用户可见。
  不要注入密码，不要跑全屏或交互式程序。
  - bash / zsh 的 SSH 终端有完成信号（completion: hooked），退出码可信；
  - 本地终端、Telnet、串口、csh / fish 没有完成信号（none）：exit_code 为 null，
    CLI 退出码为 0 并在 stderr 提示，请以输出内容判断结果。
  - Agent 令牌只看得到授权范围内主机的终端；本地终端与范围外终端不可见（404）。

选项
  --server <URL>        服务地址（默认 ASHELL_SERVER，再默认 http://127.0.0.1:8090）
  --token <TOKEN>       Agent 令牌（环境变量 ASHELL_TOKEN）
  --global-token <TOK>  全局访问令牌（环境变量 ASHELL_GLOBAL_TOKEN）
  --timeout <SEC>       exec / terminal-exec 等待上限秒数（默认 30，上限 120）
  --allow-dangerous     放行危险命令护栏（仅全局访问令牌生效；Agent 令牌以其自身开关为准）
  --fresh               exec：强制新建会话，不复用
  --close               exec：执行完立即断开会话
  --json                输出 JSON

MCP 客户端配置示例
  {
    "mcpServers": {
      "ashell": {
        "command": "/path/to/ashell-cli",
        "args": ["mcp"],
        "env": {
          "ASHELL_SERVER": "http://127.0.0.1:8090",
          "ASHELL_TOKEN": "ash_..."
        }
      }
    }
  }
  以全局访问令牌运行时把 ASHELL_TOKEN 换成 ASHELL_GLOBAL_TOKEN。

工具：list_hosts / connect / exec / disconnect / list_sessions /
      list_terminal_sessions / terminal_exec。
connect 同样默认复用该主机已有会话（探活后复用），传 fresh=true 强制新建。
前提：目标主机的 SSH 主机密钥需已在 AShell 界面里信任（Agent 侧不会自动信任）。

注意
  - 给 AI Agent 的技能文档见随包 SKILL.md：复制到 ~/.zcode/skills/ashell-cli/（ZCode）
    或 ~/.claude/skills/ashell-cli/（Claude Code），Agent 即可自动学会使用本工具。
  - exec 走 exec 通道：无 TTY、shell 无状态（cd/export 不跨调用保留）。
  - rm -rf、关机重启、写块设备等高危命令默认被服务端拦截。全局访问令牌需在调用时
    显式放行（--allow-dangerous / allow_dangerous: true），只对当前这一条命令有效。
  - Agent 令牌明文只在创建时显示一次，请妥善保存。
  - 全局令牌定位是临时协作：桌面形态重启即失效；服务器 / serve 形态的 web-token 是长期凭据，
    不要当临时令牌发放。需要可观测让 agent 走 terminal-exec（屏幕可见）；exec 是静默通道
    （Agent 令牌需在创建时开启「允许终端复用」，默认关）。
