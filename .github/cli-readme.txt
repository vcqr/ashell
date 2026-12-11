AShell CLI (ashell-cli) v{{VERSION}}

Agent 授权接口的命令行客户端，同时可作为 MCP（stdio）服务端供 AI Agent 调用。
权限完全由「设置 → Agent 访问令牌」里签发的令牌作用域决定：只能访问被显式
授权的目录（含子树）与主机，且只能执行命令；所有命令都会记审计。

用法
  ashell-cli hosts                          列出令牌授权范围内的主机
  ashell-cli exec <host> -- <command>       执行一条命令（默认复用该主机会话并保留）
  ashell-cli sessions                       列出本令牌名下的会话
  ashell-cli disconnect <sid>               断开会话
  ashell-cli mcp                            以 stdio 方式启动 MCP 服务端

  主机可写 id 或名称；`--` 之后的内容原样作为远端命令执行。
  exec 的退出码透传远端命令退出码，超时为 124。

会话复用
  同一台主机已有会话时默认直接复用连接（复用前先探活，连接已断自动重建），
  多轮命令不必每次重新 SSH 握手。会话 30 分钟空闲自动回收，每个令牌最多 16 条。
  --fresh  强制新建会话
  --close  执行完立即断开（即用即断）

选项
  --server <URL>     服务地址（默认 ASHELL_SERVER，再默认 http://127.0.0.1:8090）
  --token <TOKEN>    Agent 令牌（默认 ASHELL_TOKEN，再默认 ~/.ashell/cli-token）
  --timeout <SEC>    exec 超时秒数（默认 30，上限 120）
  --fresh            exec：强制新建会话，不复用
  --close            exec：执行完立即断开会话
  --json             输出 JSON（exec 额外带 sid / reused / kept_alive）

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

工具：list_hosts / connect / exec / disconnect / list_sessions。
connect 同样默认复用该主机已有会话（探活后复用），传 fresh=true 强制新建。
前提：目标主机的 SSH 主机密钥需已在 AShell 界面里信任（Agent 侧不会自动信任）。

注意
  - exec 走 exec 通道：无 TTY、shell 无状态（cd/export 不跨调用保留）。
  - rm -rf、关机重启、写块设备等高危命令默认被服务端拦截（令牌可单独放行）。
  - 令牌明文只在创建时显示一次，请妥善保存。
