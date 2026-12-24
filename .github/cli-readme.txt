AShell CLI (ashell-cli) v{{VERSION}}

Agent 授权接口的命令行客户端，同时可作为 MCP（stdio）服务端供 AI Agent 调用。
权限由传给它的凭据决定：
  - Agent 令牌（「设置 → Agent 集成」签发）：只能访问被显式授权的目录（含子树）
    与主机，默认只能执行命令；文件传输、终端复用、主机写操作（添加 / 修改 / 删除 /
    恢复）需在令牌上单独开启对应能力位；
  - 全局访问令牌（「设置 → Agent 集成 → 全局令牌」查看）：不限主机范围，还能复用
    界面上已打开的终端（含本地终端）。
所有命令都会记审计。

用法
  ashell-cli hosts                          列出授权范围内的主机（含 desc / jump_host_id）
  ashell-cli groups                         列出授权目录（add-host / update-host 的 --gid 用）
  ashell-cli whoami                         当前凭据的范围、能力位与开关
  ashell-cli exec <host> -- '<command>'     执行一条命令（默认复用该主机会话并保留）
  ashell-cli sessions                       列出本令牌名下的会话
  ashell-cli disconnect <sid>               断开 agent 会话（不是 terminal-sessions 的 sid）
  ashell-cli terminal-sessions              列出可复用的已激活终端会话
  ashell-cli terminal-exec <sid> -- '<cmd>' 往已激活的终端会话注入命令
  ashell-cli add-host --name N --addr A --user U [--gid G] [--password-stdin]
                                             新增 SSH 主机（需 host_write 能力位或全局令牌）
  ashell-cli update-host <host> [--port ...] [--password-stdin]
                                             修改主机（需 host_write；未传的字段保持不变）
  ashell-cli delete-host <host> --yes        软删除主机（需 host_delete；不加 --yes 只回显目标）
  ashell-cli restore-host <id>               恢复被软删的主机（需 host_delete；只接受 id）
  ashell-cli sftp-ls <host> [path]           列远端目录（需 sftp 能力位；缺省列家目录）
  ashell-cli sftp-put <host> <local> <remote> [--force]
                                             上传文件（--from-local 改读 AShell 所在机器的路径）
  ashell-cli sftp-get <host> <remote> [--out F|--to-local DIR] [--force]
                                             下载文件（默认落到 CLI 所在机器当前目录；--to-local 落到 AShell 机器）
  ashell-cli job-start <host> [--workdir D] [--allow-dangerous] -- '<cmd>'
                                             启动后台长任务（>120s 用这个；日志在远端 workdir）
  ashell-cli jobs <host> [--workdir D]       列出 workdir 下的后台任务（jobs 不带 <job> 参数）
  ashell-cli job-status <host> <job> [--workdir D]   查任务状态（running / done / gone）
  ashell-cli job-logs <host> <job> [--workdir D] [--bytes N]
                                             读任务日志末尾（默认 200KB）
  ashell-cli job-kill <host> <job> [--workdir D]     终止任务 shell（SIGKILL；派生子进程可能存活）
  ashell-cli --global-token <token> audit [--token-id N] [--host-id N] [--limit N] [-f]
                                             查看 / 跟随操作审计（仅全局令牌）
  ashell-cli mcp                            以 stdio 方式启动 MCP 服务端
  ashell-cli completions <shell>            输出 shell 补全脚本（bash/zsh/fish/powershell/elvish）
  ashell-cli serve [--host H] [--port P] [--web-token T] [--bind ADDR]
                                             以 headless 方式启动本机服务（等价 ashell-server；无需桌面端）

通用规则
  - 主机可写 id 或名称（restore-host 例外，只接受 id）。
  - `--` 后的多个参数以空格拼接：含引号 / 管道 / 多空格的命令请整体用一个单引号包住，
    例如 `ashell-cli exec 12 -- 'python3 -c "print(1+2)"'`。
  - exec / terminal-exec 退出码透传远端命令退出码，超时为 124；拿不到退出码的终端返回 0
    并在 stderr 说明。job-status 的进程退出码是「查询本身」的退出码（成功查到即 0），
    远端任务退出码看输出里的 exit N 或 --json 的 exit_code。

凭据
  --token <TOKEN>          顶层全局参数：Agent 令牌
  --global-token <TOKEN>   顶层全局参数：全局访问令牌（与 --token 互斥）
  优先级：命令行参数 > 环境变量 ASHELL_GLOBAL_TOKEN / ASHELL_TOKEN >
  ~/.ashell/cli-token（仅 Agent 令牌）。全局令牌只认参数，不会读 cli-token 文件；
  服务端 web-token 文件也不会被自动当作客户端凭据读取。
  桌面端的服务端口每次启动随机分配，服务地址与令牌在同一个「查看」弹窗里给出。

选项作用范围（注意不是全部全局）
  真正全局（可放在子命令前后）：--server、--token、--global-token、--json。
  子命令专属：
  - exec：--timeout <SEC>（1-120，默认 30）、--fresh、--close、--allow-dangerous、2FA 参数
  - terminal-exec：--timeout <SEC>（1-120，默认 30）、--allow-dangerous（无 2FA 参数）
  - job-start：--workdir D、--allow-dangerous（没有 --close）、2FA 参数
  - sftp-ls / sftp-get / sftp-put / jobs / job-status / job-logs / job-kill：--close、2FA 参数
  2FA 参数（三者两两互斥）：--totp <CODE>、--kbd-answer <VALUE>（可重复）、--kbd-stdin。
  --allow-dangerous 仅全局令牌生效；Agent 令牌以令牌自身的 allow_dangerous 开关为准。

2FA / keyboard-interactive 主机
  纯键盘交互收密码（提示 Password:）且已存密码的主机会自动应答，可直接执行。
  需要 TOTP / 验证码时，两条路径：
  1) 不让验证码进 AI 对话（隐私优先）：用户在 AShell 界面登录并完成 2FA、保持标签页开着，
     CLI 用 `terminal-sessions` 找 sid，再 `terminal-exec <sid> -- '<cmd>'`（Agent 令牌需开
     allow_terminal 且主机在范围内；全局令牌可复用全部已开终端）。注意终端须保持打开、
     命令对用户屏幕可见、completion=none 时无退出码。
  2) 用户愿意提供验证码给 CLI/agent：在 exec / sftp-* / job* 上使用 2FA 参数。
     - 首次不带码裸跑返回退出码 1，stderr 带 `kind=keyboard_interactive` 与按顺序列出的
       待答提示（只列 prompts 中 answered=false 的项）。这是 401 但不是令牌失效，不要换令牌。
     - `--totp <CODE>`：单个动态码快捷写法（已存密码的「密码+TOTP」主机也能一条命令直连；
       首连盲发若误填密码槽，在只剩 1 个未答提示时自动按服务端缓存位置重试一次）。
     - `--kbd-answer <VALUE>`：可重复传多个，严格按报错里 answered=false 提示的顺序对应。
     - `--kbd-stdin`：提示打印到 stderr，从标准输入逐行读取答案；错码会自动重问最多 3 轮，
       stdin 提前 EOF 明确报错；在真实 TTY 上输入字符不会被隐藏（管道喂入不存在屏幕回显）。
     - 会话复用免码：2FA 只在新建会话时验一次。同一令牌在该主机已有活会话时默认直接复用
       （30 分钟空闲回收），后续 exec / sftp-* / job-* 无需再传码；`exec --fresh` 重新建连需再给码。
     - 安全：已存密码由服务端本地拼回密码位置，密码明文绝不下发（401 响应不含 given）；
       验证码不写审计；待应答挑战仅在服务端内存保留 5 分钟。绝不猜码、绝不循环重试 401。
     - 私钥 passphrase 未存/口令错返回 401 `ssh private key passphrase required`：CLI 不支持
       输入 passphrase，用界面配置口令或「界面登录 + terminal-exec」。

会话复用
  同一台主机已有会话时默认直接复用连接（复用前先探活，连接已断自动重建），
  多轮命令不必每次重新 SSH 握手。会话 30 分钟空闲自动回收，每个令牌最多同时 16 条。
  exec 的 --fresh 强制新建会话，--close 执行完立即断开（即用即断）。

复用已打开的终端
  terminal-exec 借用的是用户屏幕上的那条 shell：有状态、有 TTY，命令对用户可见。
  不要注入密码，不要跑全屏或交互式程序。
  - bash / zsh 的 SSH 终端有完成信号（completion: hooked），退出码可信；
  - 本地终端、Telnet、串口、csh / fish 没有完成信号（none）：exit_code 为 null，
    CLI 退出码为 0 并在 stderr 提示，请以输出内容判断结果。
  - Agent 令牌需开启 allow_terminal 才能复用，且只看得到授权范围内主机的终端；
    本地终端与范围外终端不可见（404）。

主机写操作
  add-host / update-host（host_write）、delete-host / restore-host（host_delete）默认对
  Agent 令牌关闭，需在「设置 → Agent 集成」创建令牌时开启；全局访问令牌不受限。
  Agent 令牌只能在授权目录内操作（根目录 gid=0 不可写，范围外返回 403）。
  - add-host 只建 SSH 主机：--name / --addr / --user 必填，另有 --port（默认 22）、
    --password、--password-stdin（从 stdin 读一行，避免进 shell 历史与 ps，推荐脚本使用）、
    --private-key-path（服务端机器上的路径）、--gid（默认 0）、--desc、--jump-host-id。
    密码加密存储且接口不回显；新主机密钥不自动信任，首次 exec 返回 409。
  - update-host 未传字段保持不变：--name / --addr / --user / --port / --password /
    --password-stdin / --private-key-path / --gid / --desc / --jump-host-id 可改；
    --clear-password 与 --no-jump-host 显式清除；只能改 SSH 主机。
    响应的 hosts 字段包含 desc / jump_host_id，可直接确认修改结果。
  - delete-host 是软删除（凭证保留），必须加 --yes；被其他主机当作跳板机引用时拒绝（400）。
  - restore-host 只接受 id（软删主机不在 hosts 列表里，删除前先记下 id）；所属目录已删或
    跳板机仍是删除态时返回 409。

文件传输（sftp 能力位）
  需在「设置 → Agent 集成」开启「允许文件传输」（全局令牌不受限）；只能操作授权范围内的
  主机，远端路径必须是绝对路径（sftp-ls 缺省列家目录）。每次操作记审计。
  - 覆盖策略统一：目标已存在默认拒绝（sftp-get 本地报错退出非零、远端返回 409），
    加 --force 才覆盖（sftp-get 与 sftp-put 的流式/本机模式都遵守）。
  - 默认流式：字节在调用方与远端之间流动，落盘位置是 CLI 所在机器（先写 .part-<pid>
    临时文件，传完再 rename，中途失败不留半截目标文件；传输无 180s 总超时限制）。
  - --from-local / --to-local 读写的是 **AShell 所在机器**的文件——授予 sftp 能力位
    等于允许 agent 读写该机器上运行用户可访问的文件，只给可信 agent。

后台长任务
  exec / terminal-exec 有 120s 硬上限；更长的命令用 job-start：命令在远端
  nohup 脱离会话，日志 / 退出码 / pid 落在远端 workdir（缺省 ~/.ashell-jobs）。
  服务端不存状态：job 由「主机 + workdir + job id」定位，每次控制都要带同一台主机与
  同一 workdir，job id 只在启动时返回一次。AShell 重启不影响远端进程；远端文件不自动清理。
  - 危险命令护栏对后台任务同样生效（nohup / sh -c 包装不绕过检测）：Agent 令牌看自身
    allow_dangerous 开关；全局令牌可用 `job-start --allow-dangerous`（MCP job_start 传
    allow_dangerous: true）在用户同意后按次放行。
  - job-kill 发送 SIGKILL 给记录的 wrapper shell pid：不触发 EXIT trap，状态变为 gone，
    但脚本及其派生子进程可能存活；对已结束的任务也会回 killed=true（按实际状态用
    job-status 核对）。

MCP 服务端与客户端配置
  ashell-cli mcp 支持两种 MCP 协议：
  - 传统握手协议（initialize / ping / notifications/initialized，2024-11-05 ~ 2025-11-25）：
    Claude Code、Cursor 等客户端默认即可直接使用，无需额外配置。
  - 2026-07-28 无状态协议（无 initialize 握手，或 server/discover 探测）：ZCode 支持
    protocolVersion 选项（legacy / auto / 2026-07-28）；要锁定无状态协议时显式加
    "protocolVersion": "2026-07-28"，用默认 legacy 或 auto 也能走握手兼容层连通。

  通用客户端配置示例（多数客户端直接可用）：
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

  ZCode 用户级配置（~/.zcode/cli/config.json）若想锁定 2026-07-28 无状态协议：
  "ashell": {
    "command": "/path/to/ashell-cli",
    "args": ["mcp"],
    "protocolVersion": "2026-07-28",
    "env": { "ASHELL_SERVER": "…", "ASHELL_GLOBAL_TOKEN": "…" }
  }

  以全局访问令牌运行时用 ASHELL_GLOBAL_TOKEN 替换 ASHELL_TOKEN。

MCP 工具（共 21 个；tools/list 会按当前令牌的能力位过滤，只列出有权使用的工具）：
  list_hosts / connect / exec / disconnect / list_sessions /
  list_terminal_sessions / terminal_exec / add_host / delete_host / restore_host /
  list_groups / whoami / update_host / sftp_list / sftp_download / sftp_upload /
  job_start / list_jobs / job_status / job_logs / job_kill

  - exec 直接传 host（id 或名称）即可执行，无需先 connect；也可传 connect 返回的 sid。
    默认复用会话，不必每轮 disconnect。connect 仅用于预热连接或显式要 sid。
  - exec 与 terminal_exec 的超时参数统一为 timeout_ms（毫秒，1..120000；兼容别名 wait_ms）。
    主机用户名参数为 username（兼容别名 user）；远端路径参数为 remote / path（可互作别名）。
  - 参数拼写错误会明确报 invalid arguments（不会静默忽略退回默认值）。
  - delete_host 需 confirm=true 才会真正删除（语义同 CLI 的 --yes）。
  - 2FA：connect 与 exec（传 host 建新会话时）支持可选 kbd_answers=[...]，值为上一次 401
    keyboard_interactive 文本中 answered=false 提示按序对应的答案（不含已自动应答的密码）。
    首次不带码调用返回 isError 并列出待答提示——向用户要码后只重试一次，绝不猜码循环；
    建连成功后后续 sftp_* / job_* 自动复用该会话免验证码。
  - sftp_download / sftp_upload 只走文本（下载流式读到 max_bytes 即停止、不再全量读入内存；
    上传写文本内容、默认不覆盖）；二进制 / 大文件用 CLI 的 sftp-get / sftp-put。
  - job_* 管理后台长任务，服务端不存状态——记住 job_start 返回的 job_id，控制时始终带
    同一 host 与 workdir。

前提与注意
  - 目标主机的 SSH 主机密钥需已在 AShell 界面里信任（Agent 侧不会自动信任，未信任返回 409）。
  - exec 走 exec 通道：无 TTY、shell 无状态（cd/export 不跨调用保留）。
  - 给 AI Agent 的技能文档见随包 SKILL.md：复制到 ~/.zcode/skills/ashell-cli/（ZCode）
    或 ~/.claude/skills/ashell-cli/（Claude Code），Agent 即可自动学会使用本工具。
  - Agent 令牌明文只在创建时显示一次，请妥善保存。
  - 全局令牌定位是临时协作：桌面形态重启即失效；服务器 / serve 形态的 web-token 是长期凭据，
    不要当临时令牌发放。需要可观测让 agent 走 terminal-exec（屏幕可见）；exec 是静默通道
    （Agent 令牌需在创建时开启「允许终端复用」，默认关）。
