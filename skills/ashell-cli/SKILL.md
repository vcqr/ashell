---
name: ashell-cli
description: 通过本机 AShell 的授权接口在远程主机上执行命令（ashell-cli）。列出主机、建立会话、exec 执行命令、复用用户已打开的终端、传输文件、跑后台长任务，以及在授权目录内添加 / 修改 / 删除 / 恢复主机（需对应能力位）。Use when the user asks to run commands on, inspect, or operate SSH hosts managed by AShell, or asks what ashell-cli can do.
---

# ashell-cli — 通过 AShell 操作主机

AShell（桌面应用或 ashell-server）提供面向 AI Agent 的授权接口，ashell-cli 是其命令行客户端。
能做什么由凭据决定：**全局访问令牌**不限主机，还能复用用户已打开的终端（含本地终端）；
**Agent 令牌**只限授权的目录（含子树）与主机。所有命令写审计，高危命令默认被服务端拦截。

适用场景：凭证由 AShell 托管（不必自己找密码 / 私钥）、全程审计、危险命令有护栏。AShell 未运行
或拿不到令牌时本技能不可用，如实告知用户而不是另想办法登录主机。

## 前提

1. AShell 正在运行且 CLI 能访问其服务地址：桌面端、`ashell-server`，或
   `ashell-cli serve --bind 127.0.0.1:8090`（headless：固定端口、令牌持久化，与桌面端共用
   `~/.ashell` 数据目录，勿同时运行）。
2. CLI 位置：面板一键安装的 ashell-cli 在 `~/.ashell/bin/ashell-cli`。不在 PATH 里时改用
   全路径调用（或让用户把该目录加入 PATH）；`command -v ashell-cli` 探测不到就试这个位置。
3. 凭据：`ashell-cli --global-token <令牌>` 或环境变量 `ASHELL_GLOBAL_TOKEN`。桌面端在
   「设置 → Agent 集成 → 全局令牌 → 查看」获取（需操作密码，同一弹窗给出服务地址——桌面端端口
   每次启动随机，重启即失效，适合临时授权）；服务器形态 / serve 用 `cat ~/.ashell/web-token`
   （**长期凭据**，按正式凭据管理，不要当临时令牌发放）。CLI 本身不会自动读令牌文件。
4. 目标主机的 SSH 主机密钥需已在 AShell 界面里信任（未信任时的表现见下方 409）。

## 命令速查

```bash
ashell-cli hosts                        # 可操作的主机（id / 名称 / 地址）
ashell-cli exec 12 -- uptime            # 在主机 12 上执行命令（默认入口）
ashell-cli exec prod-web -- 'cd /srv/app && git pull'
ashell-cli terminal-sessions            # 用户已打开的终端（sid / 类型 / 主机 / 完成信号）
ashell-cli terminal-exec <sid> -- 'git status'
ashell-cli sessions                     # 本凭据名下的会话
ashell-cli disconnect <sid>             # 断开会话
ashell-cli audit                        # 操作审计（需全局令牌；Agent 令牌无权读取，不必尝试）
ashell-cli audit --host-id 12 -f        # 只看主机 12 并持续跟随新记录（Ctrl-C 退出）
ashell-cli --json exec 12 -- df -h      # 机器可读输出（含 sid / reused / kept_alive）
ashell-cli add-host --name web-1 --addr 10.0.0.5 --user root --gid 3   # 新增主机（需 host_write）
ashell-cli update-host 12 --port 2222   # 修改主机（需 host_write；未传的字段保持不变）
ashell-cli delete-host 12 --yes         # 软删除主机 12（需 host_delete；不加 --yes 只回显目标）
ashell-cli restore-host 12              # 恢复被软删的主机 12（需 host_delete；只接受 id）
ashell-cli groups                       # 授权目录（add-host / update-host 的 --gid 用）
ashell-cli whoami                       # 当前凭据是谁、能做什么
ashell-cli sftp-put 12 ./app.conf /etc/app.conf     # 传文件（需 sftp 能力位）
ashell-cli sftp-get 12 /var/log/app.log          # 取文件回 CLI 所在机器
ashell-cli sftp-ls 12 /srv                       # 列远端目录
ashell-cli job-start 12 -- ./deploy.sh           # 后台长任务（>120s 用这个）
ashell-cli job-logs 12 <job-id>                  # 跟进度；job-status / job-kill / jobs
```

主机可写 id 或名称；`--` 之后原样作为命令。同一主机默认复用已有连接，多轮命令不重复握手；
会话 30 分钟空闲自动回收（每令牌上限 16 条）。

## 主机写操作（添加 / 删除 / 恢复）

主机库默认只读，两个能力位都要用户在「设置 → Agent 集成」创建令牌时显式开启
（全局访问令牌不受限）；所有写操作都记审计。

- **`add-host`**（能力位 `host_write`）：只建 SSH 主机，字段为 `--name` / `--addr` / `--user`
  （必填）、`--port`（默认 22）、`--password`、`--private-key-path`、`--gid`（默认 0 = 根目录）、
  `--desc`、`--jump-host-id`。Agent 令牌**只能落在授权目录内**（根目录恒不可写，范围外目录
  返回 403）；跳板机也必须在范围内。密码由 AShell 加密存储、接口不回显——**不要把密码回显给
  用户**；`--password` 会进 shell 历史与进程列表，能用私钥路径就用私钥路径。新主机的 SSH 主机
  密钥不会自动信任，首次 `exec` 会返回 409，需用户在界面里信任。
- **`delete-host`**（能力位 `host_delete`）：软删除（凭证保留），**必须加 `--yes`**；不加时只
  回显目标并以退出码 2 结束。删除前先向用户确认是哪一台；被其他主机当作跳板机引用时拒绝（400）。
- **`update-host`**（能力位 `host_write`）：修改已有主机，**未传的字段保持不变**。可改
  `--name` / `--addr` / `--port` / `--user` / `--password` / `--private-key-path` / `--gid` /
  `--desc` / `--jump-host-id`；`--clear-password` 与 `--no-jump-host` 是显式清除开关。
  只能改 SSH 主机；换目录 / 换跳板机同样受范围校验。
- **`restore-host <id>`**（能力位 `host_delete`）：恢复软删主机，只接受 id（软删主机不在
  `hosts` 列表里，无法按名称指定）；所属目录已删或跳板机仍是删除态时返回 409。

拿 `--gid`：先 `ashell-cli groups` 看授权目录 id——`hosts` 输出里只有目录名，空目录看不见。
`ashell-cli whoami` 能看清当前令牌的能力位与范围，被 403 挡住时先看它。

## exec 与 terminal-exec 怎么选

- **默认 `exec`**：退出码可靠、stdout / stderr 分离；shell 无状态、无 TTY——`cd` / `export`
  不跨调用（用 `cd /dir && cmd`），sudo 需 `-n` 或 NOPASSWD。
- **明知高危的操作先问再做**：关机重启、批量删除、写块设备、清空目录等会被护栏拦截——
  先向用户说明操作内容与影响，得到明确同意再执行（含放行参数），不要先斩后奏。
- **仅当需要用户那条 shell 的现场状态（已 cd、已 `sudo -s`）才用 `terminal-exec`**：有状态、有
  TTY，命令原样出现在用户屏幕上。绝不注入密码或确认输入，绝不跑全屏 / 交互程序（vim、top、
  less、tail -f）。`hooked`（bash / zsh 的 SSH 终端）退出码可信；`none`（本地 / Telnet /
  串口 / csh·fish）时 `exit_code` 为 null，按输出判断结果。
- **可观测性只属于 `terminal-exec`**：`exec` 是静默通道——输出只回给调用方，用户屏幕上看不到，
  事后只能查操作审计。需要用户亲眼确认操作过程时，明确选择 terminal-exec 而不是 exec。
  终端复用按令牌 opt-in：Agent 令牌默认看不到任何终端，创建时需开启「允许终端复用」
  （allow_terminal）；全局令牌始终可复用。

## 文件传输（sftp 能力位）

能力位 `sftp`（创建令牌时显式开启；全局令牌不受限），只能在授权范围内的主机上操作：

```bash
ashell-cli sftp-ls 12 /srv                 # 列目录
ashell-cli sftp-put 12 ./app.conf /etc/app.conf          # 上传（CLI 所在机器 -> 远端）
ashell-cli sftp-put 12 /srv/backup.tgz /tmp/b.tgz --from-local   # 改为读 AShell 所在机器的文件
ashell-cli sftp-get 12 /etc/app.conf --out ./app.conf    # 下载（远端 -> CLI 所在机器）
ashell-cli sftp-get 12 /etc/app.conf --to-local /tmp/    # 改为落到 AShell 所在机器的目录
```

- 目标已存在默认拒绝，`--force` 才覆盖；远端路径必须是绝对路径。
- **本机路径模式（`--from-local` / `--to-local`）读写的是 AShell 所在机器的文件**——
  授予 `sftp` 能力位等于允许 agent 读写该机器上运行用户可访问的文件，只给可信 agent。
- 默认用流式（不指定本机路径）：字节在 agent 与远端之间流动，落盘位置是调用方自己的机器。

## 后台长任务（超过 120 秒的命令）

`exec` / `terminal-exec` 有 120s 硬上限，超时后命令还在远端跑但输出接不回来。长任务用
`job-start`：命令在远端 `nohup` 脱离会话，日志 / 退出码 / pid 落在远端 workdir
（缺省 `~/.ashell-jobs`），**服务端不存状态**——每次控制都要带同一台主机和 workdir：

```bash
ashell-cli job-start 12 -- ./deploy.sh     # 返回 job id 与日志路径
ashell-cli job-logs 12 <job-id>            # 看进度（tail，默认 200KB）
ashell-cli job-status 12 <job-id>          # running / done (exit N) / gone
ashell-cli job-kill 12 <job-id>            # SIGTERM 任务 shell（子进程可能存活）
ashell-cli jobs 12                          # 列 workdir 下的任务（AShell 重启后仍在）
```

- 危险命令护栏对后台任务同样生效，且 `nohup` / `setsid` / `sh -c '…'` 包装**不会**绕过检测
  （原始命令与包装后的完整命令行各查一次）。被拦时走同一套「先征得用户同意」流程。
- job 由「主机 + workdir + job id」定位，job id 只在启动时返回一次，记下来。
- AShell 重启不影响远端进程；远端文件不自动清理，`--workdir` 自己决定放哪。

## 退出码与错误处理

进程退出码 = 远端退出码；**超时为 124**（命令可能仍在远端运行，勿盲目重跑）。

| 现象 | 处置 |
| --- | --- |
| HTTP 401 | 令牌无效 / 已撤销 / 已过期：停下让用户检查凭据，勿重试 |
| HTTP 403 `not in this token's scope` | 主机不在授权范围：换范围内主机，或让用户调整授权 |
| HTTP 403 `blocked by safety check` | 危险命令护栏。流程：把拦截原因与风险如实告诉用户并征求同意 → 用户同意后才对**这一条**命令加 `--allow-dangerous` 重试（仅全局令牌可放行；Agent 令牌需用户在设置里开启令牌的放行开关）。用户未同意就不执行，也不要拼接 / 转义绕过 |
| HTTP 409 `hostkey_verify` | 主机密钥未信任：让用户在 AShell 里连一次该主机，再重试 |
| HTTP 403 `does not grant the host_write / host_delete capability` | 令牌没有主机写权限：停下让用户在「设置 → Agent 集成」开启对应开关，不要绕路 |
| HTTP 403 `folder … is not in this token's scope` | 目标目录不在授权范围：换授权目录内的 gid，或让用户调整授权 |
| HTTP 403 `does not grant the sftp capability` | 令牌没有文件传输权限：停下让用户在设置里开启「允许文件传输」 |
| HTTP 409 `already exists; retry with force=true` | 传输目标已存在：确认用户允许覆盖后再加 `--force` |

## 作为 MCP 服务端

`ashell-cli mcp`（stdio）提供工具 `list_hosts` / `connect` / `exec` / `disconnect` /
`list_sessions` / `list_terminal_sessions` / `terminal_exec` / `add_host` / `delete_host` /
`restore_host` / `list_groups` / `whoami` / `update_host` / `sftp_list` / `sftp_download` /
`sftp_upload` / `job_start` / `list_jobs` / `job_status` / `job_logs` / `job_kill`，语义与
CLI 一致（`delete_host` 需 `confirm: true`）。MCP 侧文件工具只走文本（下载封顶截断、上传写
文本内容）；二进制 / 大文件用 CLI 的 `sftp-get` / `sftp-put`。客户端配置示例见随包
`README.txt`。
