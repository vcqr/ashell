---
name: ashell-cli
description: 通过本机 AShell 的授权接口在远程主机上执行命令（ashell-cli）。列出主机、建立会话、exec 执行命令、复用用户已打开的终端。Use when the user asks to run commands on, inspect, or operate SSH hosts managed by AShell, or asks what ashell-cli can do.
---

# ashell-cli — 通过 AShell 操作主机

AShell（桌面应用或 ashell-server）暴露一组面向 AI Agent 的授权接口，ashell-cli 是它的
命令行客户端，也能作为 MCP（stdio）服务端。能做什么完全由传入的凭据决定：

- **全局访问令牌**：不限主机范围，还能复用用户在 AShell 界面里打开的终端（含本地终端）。
- **Agent 令牌**：只能访问令牌授权的目录（含子树）与主机。

所有命令都写审计；`rm -rf`、关机重启、写块设备等高危命令默认被服务端拦截。

## 前提

1. AShell 正在运行（桌面端或 ashell-server），且 CLI 能访问其服务地址。
2. 凭据：`ashell-cli --global-token <令牌>`，或环境变量 `ASHELL_GLOBAL_TOKEN`。令牌在
   AShell「设置 → 安全 → 当前访问令牌 → 查看」获取，需要操作密码；同一弹窗会给出服务地址
   （桌面端的服务端口每次启动随机分配，令牌也每次启动重新生成；服务器形态两者都固定）。
3. 目标主机的 SSH 主机密钥已在 AShell 界面里信任过。Agent 侧不会自动信任：未信任时返回
   409 `hostkey_verify`，让用户在 AShell 里手动连一次该主机即可。
4. 全局令牌只认参数 / 环境变量，CLI 不会读任何本机文件获取它。不要去翻
   `~/.ashell/web-token` 之类的文件找令牌。

## 命令速查

```bash
ashell-cli hosts                        # 列出可操作的主机（id / 名称 / 地址）
ashell-cli exec 12 -- uptime            # 在主机 12 上执行命令（默认入口）
ashell-cli exec prod-web -- 'cd /srv/app && git pull'
ashell-cli sessions                     # 本凭据名下的会话
ashell-cli disconnect <sid>             # 断开会话
ashell-cli terminal-sessions            # 用户已打开的终端（sid / 类型 / 主机 / 完成信号）
ashell-cli terminal-exec <sid> -- 'git status'
ashell-cli --json exec 12 -- df -h      # 机器可读输出（含 sid / reused / kept_alive）
```

主机可写 id 或名称；`--` 之后的内容原样作为命令执行。同一主机默认复用已有连接
（复用前先探活，连接已断自动重建），多轮命令不必重复 SSH 握手；会话 30 分钟空闲
自动回收，每个令牌最多同时 16 条。

## exec 与 terminal-exec 怎么选

- **默认用 `exec`**：独立通道、退出码可靠、stdout / stderr 分离。但 shell 无状态、无 TTY：
  `cd` / `export` 不跨调用保留（需要时 `cd /dir && cmd`），sudo 需要 `-n` 或 NOPASSWD。
- **只在需要用户那条 shell 的现场状态时用 `terminal-exec`**（已经 cd 到某个目录、已经
  `sudo -s`、环境变量已就位）。那条 shell 有状态、有 TTY，命令会原样出现在用户屏幕上：
  - 绝不注入密码或确认输入，绝不跑全屏 / 交互式程序（vim、top、less、tail -f）。
  - 完成信号为 `hooked`（bash / zsh 的 SSH 终端）时退出码可信；为 `none`（本地终端、
    Telnet、串口、csh / fish）时 `exit_code` 为 null，按输出内容判断结果。

## 退出码与错误处理

- 进程退出码 = 远端命令退出码；超时为 124（命令可能仍在远端运行，不要盲目重跑）。
- HTTP 401：令牌无效 / 已撤销 / 已过期 → 停下让用户检查凭据，不要重试。
- HTTP 403 `not in this token's scope`：主机不在授权范围 → 换范围内主机，或让用户调整授权。
- HTTP 403 `blocked by safety check`：命中危险命令护栏。仅当用户明确要求该操作且使用的是
  全局令牌时，加 `--allow-dangerous` 显式放行（只对这一条命令生效）；Agent 令牌以令牌
  自身的放行开关为准。不要尝试拼接、转义等方式绕过护栏。
- HTTP 409 `hostkey_verify`：主机密钥未信任 → 让用户在 AShell 界面信任后重试。

## 作为 MCP 服务端

`ashell-cli mcp` 以 stdio 提供 MCP 工具：`list_hosts` / `connect` / `exec` / `disconnect` /
`list_sessions` / `list_terminal_sessions` / `terminal_exec`，语义与 CLI 一致。客户端配置
示例见随包 `README.txt`。
