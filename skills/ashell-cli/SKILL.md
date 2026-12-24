---
name: ashell-cli
description: 通过本机 AShell 的授权接口在远程主机上执行命令（ashell-cli）。列出主机、执行命令（支持 2FA/TOTP 参数与交互读码）、复用用户已打开的终端、传输文件、跑后台长任务，以及在授权目录内添加 / 修改 / 删除 / 恢复主机（需对应能力位）。Use when the user asks to run commands on, inspect, or operate SSH hosts managed by AShell (including 2FA hosts), or asks what ashell-cli can do.
---

# ashell-cli — 通过 AShell 操作主机

AShell（桌面应用、`ashell-server` 或 `ashell-cli serve`）提供面向 AI Agent 的授权接口，
ashell-cli 是其命令行客户端（同时可内嵌启动 MCP stdio 服务端）。
能做什么由凭据决定：**全局访问令牌**不限主机，还能复用用户已打开的终端（含本地终端）；
**Agent 令牌**只限授权的目录（含子树）与单台主机白名单，能力位（`exec` / `sftp` /
`host_write` / `host_delete` / 终端复用 / 危险命令放行）由令牌设置决定。所有命令写审计，
高危命令默认被服务端拦截。

适用场景：凭证由 AShell 托管（不必自己找密码 / 私钥）、全程审计、危险命令有护栏。
AShell 未运行或拿不到令牌时本技能不可用，如实告知用户而不是另想办法登录主机。

## 前提

1. AShell 正在运行且 CLI 能访问其服务地址：桌面端、`ashell-server`，或
   `ashell-cli serve --bind 127.0.0.1:8090`（headless：固定端口、令牌持久化，与桌面端共用
   `~/.ashell` 数据目录，勿同时运行）。
2. CLI 位置：面板一键安装的 ashell-cli 在 `~/.ashell/bin/ashell-cli`。不在 PATH 里时改用
   全路径调用（或让用户把该目录加入 PATH）；`command -v ashell-cli` 探测不到就试这个位置。
3. 凭据：
   - Agent 令牌：`--token <ash_...>`、环境变量 `ASHELL_TOKEN`，或写入 `~/.ashell/cli-token`
     （**Agent 令牌会自动回退读这个文件**）。
   - 全局令牌：`--global-token <令牌>` 或环境变量 `ASHELL_GLOBAL_TOKEN`。**全局令牌只认参数和
     环境变量，绝不会读 `cli-token` / `web-token` 文件**。桌面端在「设置 → Agent 集成 →
     全局令牌 → 查看」获取（需操作密码，弹窗同时给出服务地址——桌面端端口与令牌每次启动
     随机生成，重启即失效，适合临时授权）；服务器形态 / serve 用 `cat ~/.ashell/web-token`
     （**长期凭据**，按正式凭据管理，不要当临时令牌发放）。
4. 目标主机的 SSH 主机密钥需已在 AShell 界面里信任（未信任返回 409，见错误表）。

## 命令速查

```bash
ashell-cli hosts                        # 可操作的主机（id / 名称 / 地址 / gid / 目录名 / desc / jump_host_id）
ashell-cli groups                       # 授权目录 id（add-host / update-host 的 --gid 用）
ashell-cli whoami                       # 当前凭据是谁、有哪些能力位和开关
ashell-cli exec 12 -- 'uptime'          # 在主机 12 上执行命令（默认入口）
ashell-cli exec prod-web -- 'cd /srv/app && git pull'
ashell-cli terminal-sessions            # 用户已打开的终端（sid / 类型 / 主机 / 完成信号）
ashell-cli terminal-exec <sid> -- 'git status'
ashell-cli sessions                     # 本凭据名下的 agent 会话（不含用户终端）
ashell-cli disconnect <sid>             # 断开 agent 会话（不能用来断 terminal-sessions 的 sid）
ashell-cli audit                        # 操作审计（仅全局令牌；Agent 令牌无权读取，不必尝试）
ashell-cli audit --host-id 12 -f        # 只看主机 12 并持续跟随新记录（Ctrl-C 退出；不支持与 --json 同用）
ashell-cli --json exec 12 -- df -h      # 机器可读输出（含 sid / reused / kept_alive）
ashell-cli add-host --name web-1 --addr 10.0.0.5 --user root --gid 3   # 新增主机（需 host_write）
ashell-cli update-host 12 --port 2222   # 修改主机（需 host_write；未传的字段保持不变）
ashell-cli delete-host 12 --yes         # 软删除主机 12（需 host_delete；不加 --yes 只回显目标并以退出码 2 结束）
ashell-cli restore-host 12              # 恢复被软删的主机 12（需 host_delete；只接受 id）
ashell-cli sftp-put 12 ./app.conf /etc/app.conf     # 传文件（需 sftp 能力位）
ashell-cli sftp-get 12 /var/log/app.log             # 取文件回 CLI 所在机器
ashell-cli sftp-ls 12 /srv                          # 列远端目录（缺省路径列家目录）
ashell-cli job-start 12 -- './deploy.sh'             # 启动后台长任务（>120s 用这个）
ashell-cli job-logs 12 <job-id>                     # 看日志末尾（默认 200KB；另有 --bytes）
ashell-cli job-status 12 <job-id>                   # running / done (exit N) / gone
ashell-cli job-kill 12 <job-id>                     # KILL 任务 shell
ashell-cli jobs 12                                  # 列 workdir 下的任务（jobs 不带 job-id 参数）
```

- 主机参数可写 id 或精确名称（重名会报错让你用 id；`restore-host` 只接受 id）。
- **`--` 后多个参数以空格拼接**：含引号、管道、`$()` 或连续空格的命令请整体用**一个单引号**包住
  （例如 `ashell-cli exec 12 -- 'python3 -c "print(1+2)"'`），不要拆成多个裸参数以免丢失引号边界。
- 只有 `--server` / `--token` / `--global-token` / `--json` 是全局选项；`--timeout`、`--fresh`、
  `--close`、`--allow-dangerous` 都是子命令参数，放在子命令后面。
- 同一主机默认复用已有连接（复用前探活），会话 30 分钟空闲自动回收（每令牌上限 16 条）。

## 主机写操作（添加 / 修改 / 删除 / 恢复）

主机库对 Agent 令牌默认只读，`host_write`（添加 / 修改）与 `host_delete`（删除 / 恢复）都要
用户在「设置 → Agent 集成」创建或编辑令牌时显式开启（全局访问令牌不受限）；写操作都记审计。

- **`add-host`**（`host_write`）：只建 SSH 主机，`--name` / `--addr` / `--user` 必填，可选
  `--port`（默认 22）、`--password`、`--password-stdin`、`--private-key-path`、`--gid`
  （默认 0 = 根目录）、`--desc`、`--jump-host-id`。Agent 令牌**只能落在授权目录内**（根目录
  恒不可写）；跳板机也必须在范围内。
  - 密码加密存储、接口不回显——**不要把密码回显给用户**。给密码优先用
    `printf '%s\n' "$PW" | ashell-cli add-host ... --password-stdin`：避免明文进 shell 历史
    和 `ps` 进程列表；`--password` 明文入参会暴露在这两处，慎用。
  - `--private-key-path` 是 **AShell 服务端所在机器**上的私钥文件路径（接口不直接收 PEM 文本，
    也不支持 passphrase）。新主机 SSH 主机密钥不会自动信任，首次 `exec` 返回 409，需用户在
    界面里信任。
- **`update-host`**（`host_write`）：修改已有 SSH 主机，**未传的字段保持不变**。可改字段同
  上面的可选项（`--password-stdin` 也可用）；`--clear-password` 与 `--no-jump-host` 是显式清除
  开关（与对应设值参数互斥）。换目录 / 换跳板机同样受范围校验。响应里带 `desc` /
  `jump_host_id` 等脱敏字段，可直接核对结果。
- **`delete-host`**（`host_delete`）：软删除（凭证保留），**必须加 `--yes`**；不加时只回显目标
  并以退出码 2 结束。删除前先向用户确认是哪一台；被其他主机当作跳板机引用时拒绝（400）。
  **软删主机不在 `hosts` 列表里**，删除前把返回的 id 记下来。
- **`restore-host <id>`**（`host_delete`）：恢复软删主机，只接受 id（CLI/MCP 没有列出软删主机
  的接口，id 丢了只能让主人用全局令牌查 `audit` 找回）；所属目录已删或跳板机仍是删除态时返回 409。

拿 `--gid`：先 `ashell-cli groups` 看授权目录 id——`hosts` 输出里有 `gid` 但只有目录名，空目录
看不见。被 403 挡住时先 `ashell-cli whoami` 看清能力位与范围。

## exec 与 terminal-exec 怎么选

- **默认 `exec`**：退出码可靠、stdout / stderr 分离；shell 无状态、无 TTY——`cd` / `export`
  不跨调用（用 `cd /dir && cmd`），sudo 需 `-n` 或 NOPASSWD。退出码 = 远端退出码，超时 = 124。
- **明知高危的操作先问再做**：关机重启、批量删除、写块设备等会被护栏拦截——先向用户说明操作
  内容与影响，得到明确同意再执行（含放行参数），不要先斩后奏。
- **仅当需要用户那条 shell 的现场状态（已 cd、已 `sudo -s`）或需要用户亲眼看到过程时才用
  `terminal-exec`**：有状态、有 TTY，命令原样出现在用户屏幕上。绝不注入密码或确认输入，绝不跑
  全屏 / 交互程序（vim、top、less、tail -f）。`hooked`（bash / zsh 的 SSH 终端）退出码可信；
  `none`（本地 / Telnet / 串口 / csh·fish）时 `exit_code` 为 null，CLI 退出码返回 0 并在 stderr
  提示，按输出判断结果。`exec` 是静默通道，用户屏幕上看不到，只能事后查审计。
- 终端复用按令牌 opt-in：Agent 令牌默认看不到任何终端，创建时需开启「允许终端复用」
  （allow_terminal）；全局令牌始终可复用（含本地终端）。

## 2FA / keyboard-interactive 主机怎么连

主机要求 TOTP 动态码 / 键盘交互验证码时，**优先问用户希望走哪条路**（如果用户没表态，优先推荐路 A）：

### 路 A：界面过 2FA + `terminal-exec`（推荐，验证码不进 AI 对话）

用户不想把验证码发给 AI / 不想让验证码出现在模型上下文或对话记录里时走这条：

1. 让用户在 AShell 界面里连上这台主机、输验证码登录成功，**保持终端标签页开着**。
2. `ashell-cli terminal-sessions` 找到该主机的 `sid`（Agent 令牌需开 `allow_terminal` 且主机在范围内；全局令牌可直接看到）。
3. `ashell-cli terminal-exec <sid> -- '命令'` 复用这条已登录 shell（限制见上一节：屏幕上可见、用户关标签页即 404、`completion=none` 无退出码）。

### 路 B：CLI 原生 2FA 参数（用户明确愿意把验证码交给 agent）

支持子命令：`exec`、`sftp-ls` / `sftp-get` / `sftp-put`、`job-start` / `jobs` / `job-status` /
`job-logs` / `job-kill`（所有走 agent 会话的命令；`terminal-exec` 本身已登录不需要这些参数）。

- **先裸跑一次拿到提示清单**：不带码直接 `exec` 会因 2FA 以**退出码 1**失败，stderr 明确带
  `kind=keyboard_interactive` 以及待答提示列表（`answered=false` 的提示按顺序列出，已自动应答的密码不会列为待答）。
  这个 401 不是 AShell 令牌失效（报错不会是 `token invalid`），不要去改令牌。
- **按剩余提示顺序给码重试**（三种方式两两互斥）：
  ```bash
  # 1) 只问一个动态验证码：--totp 快捷参数（已存密码的「密码+TOTP」主机也能一条命令直连）
  ashell-cli exec 12 --totp 483920 -- 'uptime'

  # 2) 报错里列出多个 answered=false 提示：按列表顺序传多个 --kbd-answer（例如先要键盘交互密码再要验证码）
  ashell-cli exec 12 --kbd-answer '<密码>' --kbd-answer '<验证码>' -- 'uptime'

  # 3) 现场从 stdin 逐行读码（可交互输入，也可管道喂入）：提示打印到 stderr，输错会自动重问最多 3 轮
  ashell-cli exec 12 --kbd-stdin -- 'uptime'
  printf '%s\n' "$CODE" | ashell-cli sftp-get 12 /var/log/a.log --kbd-stdin
  ```
- **会话复用免重复验证码**：2FA 只在**新建会话**时验一次。同一令牌在同一主机上已有活会话时默认直接复用
  （30 分钟空闲自动回收），后续 `exec` / `sftp-*` / `job-*` 不带码也能直接执行；`exec --fresh` 强制新建连接会重新要码。
  若跨多次 CLI 调用给码（先裸跑拿 401、下一次 `--kbd-answer` 补码），服务端会在内存里暂存 5 分钟待应答挑战用于对齐提示位置。
- **安全纪律**：
  - 已存密码的自动应答值由**服务端本地**按位置回填，密码明文绝不下发给 CLI/MCP（401 响应不含 `given`）；验证码本身不写入审计。
  - **绝不猜码、绝不循环重试 401**：TOTP 是一次性短时有效的，输错或报错后就向用户要新码，不要自己枚举（会触发 fail2ban / 账号锁定）。
  - `--kbd-stdin` 在真实 TTY 上输入字符不会被隐藏（终端回显由 shell 控制），脚本/管道用 `printf ... | ... --kbd-stdin` 或 `--totp` / `--kbd-answer` 传参（注意明文码会出现在命令行参数里——已登录过的会话不要再传码）。
  - 纯「键盘交互收密码」（`Password:` 提示，服务器关 `PasswordAuthentication`）且主机已存密码时 CLI 本来就自动应答、直接可连，不算需要用户给码的场景。
  - 私钥需要 passphrase 且未在 AShell 保存时返回 401 `ssh private key passphrase required`：CLI 不支持输入 passphrase，走「路 A 界面登录 + `terminal-exec`」或让用户在界面里配好口令。

## 文件传输（sftp 能力位）

能力位 `sftp`（创建令牌时显式开启；全局令牌不受限），只能在授权范围内的 SSH 主机上操作：

```bash
ashell-cli sftp-ls 12 /srv                 # 列目录（缺省路径列家目录）
ashell-cli sftp-put 12 ./app.conf /etc/app.conf          # 上传（CLI 所在机器 -> 远端）
ashell-cli sftp-put 12 /srv/backup.tgz /tmp/b.tgz --from-local   # 改为读 AShell 所在机器的文件
ashell-cli sftp-get 12 /etc/app.conf --out ./app.conf    # 下载（远端 -> CLI 所在机器指定路径）
ashell-cli sftp-get 12 /etc/app.conf --to-local /tmp/    # 改为落到 AShell 所在机器的目录
```

- 远端路径必须绝对路径（`sftp-ls` 省略 `path` 时列家目录）。
- **目标已存在一律默认拒绝覆盖**（`sftp-get` 本地已存在时报错并以非零退出；`sftp-put` /
  `--to-local` 返回 409），确认用户允许覆盖后才加 `--force`。流式下载先写同目录
  `.part-<pid>` 临时文件，传完再改名，失败不留下半截目标文件；流式传输没有 180s 总超时限制。
- `--from-local` / `--to-local` 读写的是 **AShell 所在机器**的文件——授予 `sftp` 能力位等于允许
  agent 读写该机器上运行用户可访问的文件，只给可信 agent。默认流式模式落盘在调用方机器。

## 后台长任务（超过 120 秒）

`exec` / `terminal-exec` 有 120s 硬上限，超时后命令还在远端跑但输出接不回来。长任务用
`job-start`：命令在远端 `nohup` 脱离会话，日志 / 退出码 / pid 落在远端 workdir
（缺省 `~/.ashell-jobs`），**服务端不存状态**——每次控制都要带同一台主机和同一 workdir：

```bash
ashell-cli job-start 12 -- './deploy.sh'     # 返回 job id 与日志路径（把 job id 记下来）
ashell-cli job-logs 12 <job-id>              # 看日志末尾（tail，默认 200KB，--bytes 调整）
ashell-cli job-status 12 <job-id>            # running / done (exit N) / gone
ashell-cli job-kill 12 <job-id>              # SIGKILL 任务 shell
ashell-cli jobs 12                           # 列 workdir 下的任务（没有 <job-id> 参数）
```

- 危险命令护栏对后台任务同样生效，且 `nohup` / `setsid` / `sh -c '…'` 包装**不会**绕过检测
  （原始命令与包装后的完整命令行各查一次）。拦截后的放行规则与 `exec` 一致：Agent 令牌看令牌
  自身 `allow_dangerous` 开关；全局令牌经用户同意后对这一条命令加 `--allow-dangerous`
  （MCP `job_start` 传 `allow_dangerous: true`）。
- **退出码口径**：`job-status` 的进程退出码是「查询动作」的退出码（查到状态就是 0），不是任务的
  退出码——任务退出码看输出里的 `done (exit N)` 或 `--json` 的 `exit_code`。
- `job-logs` 只返回末尾 N 字节（无增量 offset），高频轮询大日志时注意重叠；`jobs` 的
  `finished=false` 只代表还没落退出码文件（可能是 running 也可能是 gone，打印为 `running?`），
  确认存活用 `job-status`。
- `job-kill` 向记录的 wrapper shell pid 发 SIGKILL：不触发退出码 trap，状态变为 `gone`，但
  **脚本及其子进程大概率继续存活**（即使已结束的任务也会回 killed=true）。杀后请用 `exec` 检查
  实际残留进程。远端任务文件不自动清理，需要清理由用户同意后自行 `exec` 删除（危险命令需放行）。

## 退出码与错误处理

`exec` / `terminal-exec`：进程退出码 = 远端退出码；**超时为 124**（命令可能仍在远端运行，
勿盲目重跑）；`terminal-exec` 在无完成信号的终端拿不到退出码时返回 0 并看 stderr 提示。

| 现象 | 处置 |
| --- | --- |
| HTTP 401 且提示 `token invalid, expired or revoked` | AShell 令牌无效 / 已撤销 / 已过期：停下让用户检查凭据，勿重试 |
| HTTP 401 且含 `kind=keyboard_interactive` / `2FA/TOTP` | 主机需要 2FA / 键盘交互（**不是令牌失效，不要改密码**）。按上面「2FA / keyboard-interactive 主机怎么连」流程：向用户要新码后按报错中 `answered=false` 提示顺序用 `--kbd-answer`（多个按序）/`--totp`/`--kbd-stdin` 重试；或走路 A（界面过 2FA + `terminal-exec`）。绝不猜码循环 |
| MCP 工具 `isError` 且文本含 `keyboard_interactive` | 同上：文本里已列出待答提示。向用户要码后只重试一次 `connect(host, kbd_answers=[...])` 或 `exec(host, cmd, kbd_answers=[...])`（顺序对应 `answered=false`）；成功后 `sftp_*` / `job_*` 复用该会话免码 |
| HTTP 401 `ssh private key passphrase required` | 私钥 passphrase 未保存或口令错误：CLI 不支持输入 passphrase，让用户在界面里配好口令，或用户在界面登录后用 `terminal-exec` |
| HTTP 401 `ssh authentication failed` | 目标主机认证失败（密码错 / 私钥不匹配 / 刚给的 2FA 码错或已过期），不是 AShell 令牌失效：向用户核实凭据，2FA 场景要一个新验证码再试一次 |
| HTTP 403 `not in this token's scope` | 主机不在授权范围：换范围内主机，或让用户调整授权 |
| HTTP 403 `blocked by safety check` | 危险命令护栏。流程：把拦截原因与风险如实告诉用户并征求同意 → 用户同意后才对**这一条**命令加 `--allow-dangerous` 重试（`exec` / `terminal-exec` / `job-start` 均支持；仅全局令牌按次放行生效，Agent 令牌需用户在设置里开启令牌的放行开关）。用户未同意就不执行，也不要拼接 / 转义绕过 |
| HTTP 409 `hostkey_verify` | 主机密钥未信任：让用户在 AShell 里连一次该主机，再重试 |
| HTTP 403 `does not grant the host_write / host_delete capability` | 令牌没有主机写权限：停下让用户在「设置 → Agent 集成」开启对应开关，不要绕路 |
| HTTP 403 `folder … is not in this token's scope` | 目标目录不在授权范围：换授权目录内的 gid，或让用户调整授权 |
| HTTP 403 `does not grant the sftp capability` | 令牌没有文件传输权限：停下让用户在设置里开启「允许文件传输」 |
| HTTP 409 `already exists; retry with force=true` 或本地 `already exists` | 传输目标已存在：确认用户允许覆盖后再加 `--force` |
| HTTP 409 `folder … / cannot be restored` | 恢复目录或跳板机仍处于删除态：先恢复依赖项再恢复主机 |

## 作为 MCP 服务端

`ashell-cli mcp`（stdio）**同时支持**：
- 传统握手协议（`initialize` / `ping` / `notifications/initialized`，2024-11-05 ~ 2025-11-25）——
  Claude Code、Cursor 等客户端默认即可直接用，无需额外配置；
- 2026-07-28 无状态协议——ZCode 可在该服务器配置里加 `"protocolVersion": "2026-07-28"` 锁定
  无状态模式（不配或设 `legacy` / `auto` 也能通过握手兼容层正常工作）。

客户端配置示例见随包 `README.txt`（或仓库 README 的「Agent 接口 → 作为 MCP 服务端」）。

MCP 工具（共 21 个；`tools/list` 会按当前令牌能力位自动过滤掉无权使用的工具）：
`list_hosts` / `connect` / `exec` / `disconnect` / `list_sessions` / `list_terminal_sessions` /
`terminal_exec` / `add_host` / `delete_host` / `restore_host` / `list_groups` / `whoami` /
`update_host` / `sftp_list` / `sftp_download` / `sftp_upload` / `job_start` / `list_jobs` /
`job_status` / `job_logs` / `job_kill`。

MCP 侧使用要点（与 CLI 的差异）：
- `exec` 直接传 `host`（id 或名称）即可，**不需要先 `connect`**；也可传 `sid`（两者都给时 `host`
  优先）。默认复用连接，用完不必每次 `disconnect`。`connect` 只用于预热或显式要 sid。
- **2FA 支持**：`connect` 和 `exec`（传 `host` 开新会话时）都有可选 `kbd_answers: string[]`。
  首次不带 `kbd_answers` 调用遇到 401 时，工具返回 `isError` 且文本里列出 `answered=false` 的提示
  （不含已自动应答的密码明文）——把提示转述给用户要验证码，**只重试一次** `connect` / `exec` 并传
  `kbd_answers`（严格按 `answered=false` 顺序）。成功后建立的会话会被后续 `exec(sid)`、`sftp_*`、`job_*`
  自动复用，后续工具调用**无需再传验证码**（2FA 只在建会话时验一次）。绝不猜码或循环重试。
- 超时参数统一为 `timeout_ms`（毫秒，默认 30000，上限 120000；兼容别名 `wait_ms`）。`username`
  兼容别名 `user`，`remote` / `path` 路径参数互为别名。**拼错参数名会直接报错**（如 `timout_ms`），
  不会静默忽略。
- `delete_host` 需 `confirm: true` 才真正删除。
- `sftp_download` / `sftp_upload` 只走文本：下载流式读到 `max_bytes`（默认 200KB，上限 1MB）即停
  并标记截断；上传写文本内容、默认不覆盖（`force: true` 才覆盖）。二进制 / 大文件改用 CLI 的
  `sftp-get` / `sftp-put`。
