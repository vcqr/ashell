AShell CLI (ashell-cli) v{{VERSION}}

Agent 授权接口的命令行客户端，同时可作为 MCP（stdio）服务端供 AI Agent 调用。
权限由传给它的凭据决定：
  - Agent 令牌（「设置 → Agent 集成」签发）：只能访问被显式授权的目录（含子树）
    与主机，默认只能执行命令；主机写操作（添加 / 删除 / 恢复）需创建令牌时单独开启；
  - 全局访问令牌（「设置 → Agent 集成 → 全局令牌」查看）：不限主机范围，还能复用
    界面上已打开的终端（含本地终端）。
所有命令都会记审计。

用法
  ashell-cli hosts                          列出授权范围内的主机
  ashell-cli exec <host> -- <command>       执行一条命令（默认复用该主机会话并保留）
  ashell-cli sessions                       列出本令牌名下的会话
  ashell-cli disconnect <sid>               断开会话
  ashell-cli terminal-sessions              列出可复用的已激活终端会话
  ashell-cli terminal-exec <sid> -- <cmd>   往已激活的终端会话注入命令
  ashell-cli add-host --name N --addr A --user U [--gid G]
                                             新增 SSH 主机（需 host_write 能力位或全局令牌）
  ashell-cli delete-host <host> --yes        软删除主机（需 host_delete；不加 --yes 只回显目标）
  ashell-cli restore-host <id>               恢复被软删的主机（需 host_delete；只接受 id）
  ashell-cli update-host <host> [--port ...] 修改主机（需 host_write；未传的字段保持不变）
  ashell-cli groups                          列出授权目录（add-host / update-host 的 --gid 用）
  ashell-cli whoami                          当前凭据是谁、能做什么
  ashell-cli sftp-ls <host> [path]           列远端目录（需 sftp 能力位）
  ashell-cli sftp-put <host> <local> <remote> [--force]
                                             上传文件（--from-local 改读 AShell 所在机器的路径）
  ashell-cli sftp-get <host> <remote> [--out F|--to-local DIR] [--force]
                                             下载文件（默认落到 CLI 所在机器；--to-local 落到 AShell 机器）
  ashell-cli job-start <host> [--workdir D] -- <cmd>
                                             后台长任务（>120s 用这个；日志在远端 workdir）
  ashell-cli jobs|job-status|job-logs|job-kill <host> <job>
                                             管理后台任务（每次都要带主机与 workdir）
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

主机写操作
  add-host / delete-host / restore-host 默认对 Agent 令牌关闭，需在「设置 → Agent 集成」
  创建令牌时开启「允许添加主机」（host_write）/「允许删除主机」（host_delete）；
  全局访问令牌不受限。Agent 令牌只能在授权目录内操作（根目录不可写，范围外返回 403）。
  - add-host 只建 SSH 主机：--name / --addr / --user 必填，另有 --port（默认 22）、
    --password、--private-key-path、--gid（默认 0）、--desc、--jump-host-id。
    密码加密存储且接口不回显；--password 会进 shell 历史与进程列表。新主机密钥不自动信任。
  - delete-host 是软删除（凭证保留），必须加 --yes；被其他主机当作跳板机引用时拒绝（400）。
  - restore-host 只接受 id；所属目录已删或跳板机仍是删除态时返回 409。

文件传输（sftp 能力位）
  需在「设置 → Agent 集成」创建令牌时开启「允许文件传输」（全局令牌不受限）；
  只能操作授权范围内的主机，远端路径必须是绝对路径。目标已存在默认拒绝（409），
  加 --force 才覆盖。每次操作记审计。
  - 默认流式：字节在调用方与远端之间流动，落盘位置是 CLI 所在机器；
  - --from-local / --to-local 读写的是 **AShell 所在机器**的文件——授予 sftp 能力位
    等于允许 agent 读写该机器上运行用户可访问的文件，只给可信 agent。

后台长任务
  exec / terminal-exec 有 120s 硬上限；更长的命令用 job-start：命令在远端
  nohup 脱离会话，日志 / 退出码 / pid 落在远端 workdir（缺省 ~/.ashell-jobs）。
  服务端不存状态：job 由「主机 + workdir + job id」定位，每次控制都要带同一台主机，
  job id 只在启动时返回一次。AShell 重启不影响远端进程；远端文件不自动清理。
  危险命令护栏对后台任务同样生效，nohup / setsid / sh -c 包装不会绕过检测。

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
      list_terminal_sessions / terminal_exec / add_host / delete_host / restore_host /
      list_groups / whoami / update_host / sftp_list / sftp_download / sftp_upload /
      job_start / list_jobs / job_status / job_logs / job_kill。
connect 同样默认复用该主机已有会话（探活后复用），传 fresh=true 强制新建。
delete_host 需 confirm=true 才会真正删除（语义同 CLI 的 --yes）。
sftp_download / sftp_upload 只走文本（下载封顶截断、上传写文本内容、默认不覆盖）；
二进制 / 大文件用 CLI 的 sftp-get / sftp-put。job_* 管理后台长任务，
服务端不存状态——记住 job_start 返回的 job_id，控制时始终带同一 host 与 workdir。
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
