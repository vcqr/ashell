# AShell

[English](./README.en.md) | 简体中文

> 一个现代化、跨平台的终端 / SSH 客户端 —— 把本地终端、远程 SSH、SFTP、主机监控、端口转发与 AI 助手整合到一个桌面应用里。

AShell 注重性能、隐私与可定制性。所有 SSH 凭证本地加密存储，AI 助手在你自己的机器上运行，密钥不离开你的设备。

> 💡 同一套核心也提供 **Web 服务器形态**：Docker 一键部署，浏览器远程使用 SSH / SFTP / 终端与 AI 助手，详见 [Web 服务器模式](#web-服务器模式浏览器访问)。

![AShell](./ui.png)

---

## 功能特性

### 🖥 终端
- **跨平台**：macOS / Windows / Linux，覆盖 x86_64 与 ARM64。
- **多 Tab 多窗口**：Tab 拖拽重排、右键菜单（重连 / 断开 / 复制连接 / 新窗口 / 复制 SSH 地址 / 重命名 / 导出会话），跨窗口无缝操作。
- **本地终端**：Windows ConPTY / Unix forkpty，支持 PowerShell、cmd、Git Bash、Bash、Zsh、Fish。
- **远程 SSH**：PTY + 二进制安全帧透传，颜色控制码完整保留。
- **Telnet / 串口**：除 SSH 外，支持 Telnet 与串口终端连接。
- **渲染加速**：WebGL 渲染 + 连字（ligatures）+ 网页链接可点 + Unicode 11 + 搜索 + 序列化。
- **进度条识别**：自动识别 `cargo` / `brew` / `wget` / `curl` / `git` / `rsync` / `docker` 等命令的文本进度，同步到任务栏与终端顶部。
- **命令输入建议**：Trie 前缀匹配 + 历史关键字搜索，可清空历史。
- **sudo 自动填充**：识别 sudo 密码提示并自动填充。
- **可配置操作**：Ctrl + 滚轮调字号、鼠标右键 / 中键行为可配、Ctrl + F 搜索浮层。
- **断连重连**：离线恢复显示"重新连接"浮层按钮，本地终端退出后自动关闭 Tab。

### 📁 主机管理
- **无限层级目录树**：拖拽移动子树、级联删除、跨目录复制，按目录组织你的主机。
- **凭证加密**：密码 / 私钥用 AES-256-GCM 加密落盘，永不通过接口外泄。
- **主机元信息**：名称、地址、端口、用户名、图标、颜色、描述，自由归类。
- **可调宽侧面板**：边缘拖拽调宽，宽度持久化记忆。
- **左右分栏表单**：基本信息与连接配置分栏，编辑更清晰。

### 📂 SFTP 文件管理
- **完整 CRUD**：列出（含属主 / 权限 / 时间戳）、新建目录 / 文件、删除、重命名、属性查看。
- **流式传输**：上传带进度与可取消、下载走原生"另存为"对话框、支持文件夹整传。
- **路径面包屑**：可点击 + 可编辑，快速跳转。
- **连接复用**：与终端共享同一 SSH 连接，无需重新认证。
- **在线编辑**：内置 CodeMirror 编辑器，支持查找 / 替换、字号调节、行列状态栏。
- **列宽可调**：表格列宽可拖动调整。
- **权限着色**：权限列按属主 / 属组 / 其他三段独立着色。

### 📊 主机监控
- **实时资源**：CPU / 内存 / 交换 / 磁盘 / 累计网络字节，1.5s 节流轮询。
- **Top 5 进程**：兼容 procps 与 BusyBox。
- **网络流量**：纯 SVG 双线（rx/tx）环形缓冲图，网卡可切换。
- **磁盘折叠**：根挂载主显示，其余挂载点折叠收起。

### 🔌 端口转发
- **三种模式**：本地（`-L`）、远程（`-R`）、动态（`-D`）。
- **可视化规则表**：规则列表 + 流量 / 状态实时刷新。
- **图形化创建**：表单填空即可新增转发规则，无需手敲命令。

### 📡 广播输入
- **多 Tab 同步**：按键级实时转发到多个终端，目标 Tab 可勾选。
- **跨窗口支持**：源 Tab 可选、自动追加回车，跨窗口广播无障碍。

### 🤖 AI 助手
- **多 Agent 驱动**：统一 sidecar（sidecar-ai）内嵌 Claude Agent SDK 与 Pi coding agent 双引擎（工厂模式按需选择），每个终端会话独立进程。
- **发送给 AI**：终端选中文本与 SFTP 右键菜单支持发送给 AI 助手。
- **执行过程可折叠**：工具调用与返回聚合成可折叠块，对话整洁可读。
- **破坏性操作确认**：执行前弹 y/n 确认条，敏感信息（SSH 会话凭证）不直接透露。
- **远程命令执行**：AI 自动复用当前 SSH 会话，在你授权后执行远程命令。
- **模型可配**：支持自定义 API Key、Base URL、模型名，按 sidecar 类型区分显示，兼容代理与自托管端点。

### 🎨 窗口与外观
- **透明度滑块**：实时调整窗口不透明度。
- **Acrylic 毛玻璃**：macOS / Windows 11 原生模糊效果。
- **背景壁纸**：独立透明度，壁纸与窗口透明分离。
- **系统字体枚举**：自动列出已安装字体，去重 + 字典序。
- **主题**：暗色 / 亮色，配色统一从主题变量派生。

### 🌐 国际化与启动
- **双语**：简体中文 / English 完整覆盖，UI 语言随选随切。
- **会话恢复**：记住上次的 Tab 列表，启动时骨架恢复。
- **自动连接**：启动时自动连接记住的 Tab。
- **默认 Shell**：可选 Auto / PowerShell / cmd / Git Bash / Bash / Zsh / Fish，启动自动打开本地终端。

### 🔄 自动更新
- **启动自动检查**：应用启动后自动检查 GitHub Releases 是否有新版本，发现时弹出通知。
- **一键更新**：通知或「设置 > 关于」中点击「下载并安装」，下载完成后自动重启。
- **更新日志**：检查到新版本时展示 Release Notes（Markdown 渲染）。

---

## 下载安装

前往 [Releases](https://github.com/vcqr/ashell/releases) 下载对应平台的安装包：

| 平台 | 文件 |
|---|---|
| macOS (Apple Silicon) | `*.dmg` |
| macOS (Intel) | `*.dmg` |
| Windows x64 | `*.msi` / `*.exe` |
| Windows ARM64 | `*.msi` / `*.exe` |
| Linux x64 | `*.deb` / `*.rpm` / `*.AppImage` |
| Linux ARM64 | `*.deb` / `*.rpm` / `*.AppImage` |

---

## 从源码构建

### 环境要求

- [Node.js](https://nodejs.org/) 18+
- [Rust](https://www.rust-lang.org/)（stable）
- [Bun](https://bun.sh/)（编译 sidecar 二进制）
- 平台依赖：macOS 需 Xcode CLT；Windows 需 MSVC；Linux 需 webkit2gtk 等

### 步骤

```bash
# 1. 安装前端依赖
npm install

# 2. 安装 sidecar 依赖
cd sidecar-ai && npm install && cd ..

# 3. 开发模式（Vite + Rust 热重载）
npm run tauri dev
#    dev 不会自动编译 sidecar，如需 AI 助手请先手动执行：
npm run sidecar:build

# 4. 生产构建（自动编译 sidecar + 前端 + 打包）
npm run tauri build
```

> `npm run tauri build` 会先自动执行 `npm run sidecar:build`（编译统一 AI sidecar 二进制），再执行 `npm run build`（前端类型检查 + Vite 构建），无需手动编译 sidecar。

> **macOS 隐私授权**：本地网络等系统授权按「二进制签名标识」匹配，未固定签名时每次重新构建标识都会变，导致已点过的授权失效。构建流程已通过 `beforeBundleCommand` 把主程序与 sidecar 的签名标识钉死为 `com.vcqr.ashell`（`tauri build` 自动执行）。`tauri dev` 不走该钩子，cargo 重新编译后如遇本地网络连不通，执行 `npm run sign:mac` 再重启 dev 即可。

---

## Web 服务器模式（浏览器访问）

除桌面应用外，AShell 可作为 Web 服务器运行，在浏览器中远程使用 SSH / SFTP / 终端与 AI 助手（同一套核心业务层，双目标构建）。

### 方式一：Docker 部署（推荐）

CI 在推送 `v*` 版本标签（或手动触发 workflow）时自动构建 `linux/amd64` + `linux/arm64` 双架构镜像发布到 GHCR（标签：`{版本}`、`{主}.{次}`、`latest`）：

```bash
# 拉取并运行（数据目录 ~/.ashell 挂载进容器，首次启动自动生成登录令牌）
docker run -d --name ashell-server \
  -p 8090:8090 \
  -v ~/.ashell:/data/.ashell \
  ghcr.io/vcqr/ashell-server:latest

# 或用 compose（仓库内 docker-compose.yml，注释含各项可配项）
docker compose up -d
```

> GHCR 包首次发布默认为私有：拉取需 `docker login ghcr.io`，或到仓库 Packages 页把包可见性改为 Public。

浏览器打开 `http://<主机IP>:8090`，输入访问令牌登录。令牌获取（优先级从高到低）：

1. `ASHELL_WEB_TOKEN` 环境变量 / `--token` 参数
2. 数据目录下的 `web-token` 文件（无前两者时自动生成，启动日志会打印；重启不变）

```bash
docker exec ashell-server cat /data/.ashell/web-token
```

### 方式二：本地构建镜像

```bash
# 交叉编译 musl 静态二进制（ashell-server + AI sidecar）+ 组装极简镜像
# 首次依赖 cross 工具：cargo install --git https://github.com/cross-rs/cross --locked cross
# x86_64 服务器：TARGET=x86_64-unknown-linux-musl ./scripts/build-server-image.sh
./scripts/build-server-image.sh

docker compose up -d
```

镜像为极简 COPY 式（alpine + 静态二进制 + 前端产物，容器内零编译），内置 bash、
terminfo、AI sidecar（app-ai）；数据目录默认非 root（uid 1000）运行。

### 方式三：本机直接运行二进制

```bash
npm install && npm run build                        # 前端产物
cd src-tauri && cargo build --release --bin ashell-server --no-default-features --features server
./target/release/ashell-server --bind 0.0.0.0:8090 --dist ../dist
```

### 开发迭代

```bash
./scripts/sync-frontend.sh        # 只改前端：构建 + 同步，刷新浏览器即生效
./scripts/build-server-image.sh   # 改了 Rust / sidecar：完整重建镜像
docker compose up -d --build
```

### 说明

- **能力对齐**：SSH / 本地终端 / Telnet / 串口 / SFTP / 主机管理 / 端口转发 / AI 助手全部可用；托盘、全局热键、自动更新等桌面能力自动隐藏。浏览器安全模型无法拦截 Ctrl/Cmd+W/T/N 等硬保留键，离开页面有确认兜底，推荐 `chrome --app=http://<主机>:8090` 应用模式获得近原生体验。
- **数据与密钥**：所有数据（SQLite、加密密钥 `secret.key`、AI 配置）都在挂载的数据目录里，备份该目录即备份一切；容器内强制文件密钥（`ASHELL_FORCE_KEY_FILE=1`，镜像内置），本机直接运行时可用钥匙串（macOS Keychain 等），加 `--force-key-file` 可强制文件密钥。
- **安全提示**：单用户模型，对外暴露请置于 HTTPS 反代之后。
- **注意**：与桌面版共用数据目录时（含 SQLite），请避免两者同时运行。

---

## Agent 接口（CLI / MCP）

AShell 提供一组面向 AI Agent / 脚本的接口：列出授权范围内的主机 → 建立会话 → 执行命令 → 断连。
权限由「设置 → 数据与安全 → Agent 访问令牌」签发的令牌决定（授权目录含整棵子树 + 单台主机白名单）：
令牌只能执行命令，拿不到主机凭证、文件、备份等能力；每条命令都记审计，令牌可过期、可撤销。

### 获取 ashell-cli

> 桌面安装包不随带 ashell-cli（避免重复打包同一套 server 栈导致体积膨胀），通过下面渠道获取。

- **桌面端一键安装**：「设置 → Agent 访问令牌 → 命令行工具」→ 安装到 `~/.ashell/bin`（与本应用同版本）
- **Release 独立压缩包**：`ashell-cli_<版本>_<os>_<arch>.tar.gz` / `.zip`（二进制 + README + SKILL.md）
- **Docker 镜像**：镜像内已内置 `/usr/local/bin/ashell-cli`
- **源码安装**：

  ```bash
  cargo install --path src-tauri --bin ashell-cli --no-default-features --features server
  ```

### 用法

```bash
export ASHELL_SERVER=http://127.0.0.1:8090
export ASHELL_TOKEN=ash_xxx        # 或写进 ~/.ashell/cli-token

ashell-cli hosts                          # 授权范围内的主机
ashell-cli exec 12 -- uptime              # 执行一条命令，退出码透传远端
ashell-cli exec prod-web -- 'cd /srv/app && git pull'
ashell-cli sessions                       # 本令牌名下的会话
ashell-cli disconnect <sid>               # 主动断开会话
```

会话**默认复用**：同一台主机已有会话时直接复用连接（复用前先探活，连接已断自动重建），
多轮命令不必每次重新 SSH 握手；会话 30 分钟空闲自动回收，每个令牌最多同时 16 条。
`--fresh` 强制新建会话，`--close` 执行完立即断开（即用即断）。

### Shell 补全

```bash
# bash
mkdir -p ~/.local/share/bash-completion/completions
ashell-cli completions bash > ~/.local/share/bash-completion/completions/ashell-cli

# zsh（确保 fpath 含 ~/.zfunc，且 .zshrc 里有 autoload -Uz compinit && compinit）
mkdir -p ~/.zfunc
ashell-cli completions zsh > ~/.zfunc/_ashell-cli

# fish
mkdir -p ~/.config/fish/completions
ashell-cli completions fish > ~/.config/fish/completions/ashell-cli.fish

# Windows PowerShell（追加到当前用户的 profile）
ashell-cli completions powershell >> $PROFILE
```

### 给 AI Agent 的技能文档

仓库内 `skills/ashell-cli/SKILL.md` 是面向 AI Agent 的使用说明（何时用、凭据配置、
`exec` 与 `terminal-exec` 的取舍、退出码与错误处理约定），Release 压缩包随包附带同路径的
`SKILL.md`。把它复制到 `~/.zcode/skills/ashell-cli/`（ZCode）或 `~/.claude/skills/ashell-cli/`
（Claude Code），Agent 即可自动学会使用 ashell-cli。

### 使用全局访问令牌

全局访问令牌就是登录密码。交给 CLI / MCP 时不限主机范围，还能复用你在界面上已经打开的终端：

```bash
ashell-cli --global-token <令牌> hosts
export ASHELL_GLOBAL_TOKEN=<令牌>        # 或用环境变量
```

令牌在「设置 → Agent 访问令牌 → 全局令牌 → 查看」获取，需要操作密码；同一弹窗会给出服务地址——
桌面端的服务端口每次启动随机分配，令牌也是每次启动重新生成（服务器形态两者都固定）。

- 凭据优先级：命令行 `--global-token` / `--token` > 环境变量 `ASHELL_GLOBAL_TOKEN` / `ASHELL_TOKEN` >
  `~/.ashell/cli-token`（仅 Agent 令牌）。两个命令行参数互斥；全局令牌只认参数，CLI 不会去读本机的令牌文件。
- 危险命令护栏对全局令牌同样生效，需在调用时显式放行：CLI 加 `--allow-dangerous`，MCP 传
  `allow_dangerous: true`。放行只对当前这一条命令有效；Agent 令牌以令牌自身的放行开关为准，不接受按请求放行。
- **定位**：全局令牌适合临时交给 agent 做需要可观测的协作——桌面形态的令牌每次启动重新生成，
  重启即失效，天然适合临时授权；服务器 / serve 形态的 `~/.ashell/web-token` 是持久化的长期凭据，
  不要当临时令牌发放。常态自动化请用 Agent 令牌（headless：`ashell-cli serve`）。
- **可观测走 `terminal-exec`**：命令原样出现在你的屏幕上；`exec` 是静默通道，只有事后审计。
  Agent 令牌默认不能复用已开终端——创建令牌时需开启「允许终端复用」（默认关）；全局令牌始终可复用。

### 无桌面端：headless 服务

`ashell-cli serve` 直接以 headless 方式拉起本机 AShell 服务（与 `ashell-server` 同一入口）：
固定端口、令牌持久化，配合 CLI 即成完整闭环，无需启动桌面端：

```bash
ashell-cli serve --port 8090                  # 也可 --host 0.0.0.0 对外暴露；首次生成 ~/.ashell/web-token 并打印，重启不变

export ASHELL_SERVER=http://127.0.0.1:8090
export ASHELL_GLOBAL_TOKEN=$(cat ~/.ashell/web-token)
ashell-cli hosts                               # 之后所有子命令都连这个固定地址
```

- 数据目录与桌面版相同（`~/.ashell/`），**请勿与桌面端同时运行**（SQLite 争用）；
  确需并行时给 serve 换一个 `HOME`（如 `HOME=~/.ashell-headless ashell-cli serve`）。
- 无头环境（CI / 容器）加 `--force-key-file` 跳过 OS 钥匙串。
- 提前在桌面端创建的 Agent 令牌直接可用（同一数据库），或用全局令牌经 `POST /api/agent-tokens` 签发。

### 复用已打开的终端

`exec` 走的是自己开的无状态通道。需要**界面上那条 shell 本身**时（已经在某个目录、已经 `sudo -s`、
环境变量都已就位），可以列出并复用已激活的终端会话：

```bash
ashell-cli terminal-sessions                    # sid / 类型 / 主机 / 完成信号
ashell-cli terminal-exec <sid> -- 'git status'  # 命令会原样出现在用户的屏幕上
```

- 终端里的 shell **有状态、有 TTY**：`cd` / `export` / `sudo -s` 的效果在多次调用间保留，也会改变
  用户接下来看到的内容。调用方应假设用户正看着这个终端——不要注入密码，不要跑全屏或交互式程序。
- 退出码：bash / zsh 的 SSH 终端装有完成信号（`completion: hooked`），退出码可信；本地终端、
  Telnet、串口和 csh / fish 没有完成信号（`none`），靠输出静默判断结束，`exit_code` 为 null，
  CLI 此时退出码为 0 并在 stderr 提示，请以输出内容判断结果。
- 可见性：全局访问令牌能看到全部已打开的终端（含本地终端）；Agent 令牌只看得到授权范围内主机的
  终端，本地终端与范围外主机的终端不可见，注入它们返回 404。
- 对应接口：`GET /api/agent/terminal-sessions`、`POST /api/agent/terminal-sessions/{sid}/exec`。

### 作为 MCP 服务端

```json
{
  "mcpServers": {
    "ashell": {
      "command": "ashell-cli",
      "args": ["mcp"],
      "env": {
        "ASHELL_SERVER": "http://127.0.0.1:8090",
        "ASHELL_TOKEN": "ash_xxx"
      }
    }
  }
}
```

把 `ASHELL_TOKEN` 换成 `ASHELL_GLOBAL_TOKEN` 即以全局访问令牌运行。

**ZCode 用户级配置**（`~/.zcode/cli/config.json`）需要为该服务器显式指定协议版本——
本服务端实现 MCP 2026-07-28 无状态协议（无 `initialize` 握手），ZCode 的 `protocolVersion`
选项支持 `legacy` / `auto` / `2026-07-28`：

```json
"ashell": {
  "command": "ashell-cli",
  "args": ["mcp"],
  "protocolVersion": "2026-07-28",
  "env": { "ASHELL_SERVER": "…", "ASHELL_GLOBAL_TOKEN": "…" }
}
```

工具：`list_hosts` / `connect` / `exec` / `disconnect` / `list_sessions` / `list_terminal_sessions` / `terminal_exec`。

### 说明

- 目标主机的 SSH 主机密钥需先在 AShell 界面里信任（Agent 侧没有确认环节，不会自动信任）。
- `exec` 走 exec 通道：无 TTY、shell 无状态（`cd` / `export` 不跨调用保留）。
- `rm -rf`、关机重启、写块设备等高危命令默认被服务端拦截（Agent 令牌可单独放行）。
- 每条命令（含被拦截的）都写审计，可在「Agent 访问令牌 → 操作审计」查看；全局访问令牌的操作记为「全局令牌」。
- `ashell-cli mcp` 基于 rust-mcp-sdk 2.x（MCP 2026-07-28 无状态协议，无 `initialize` 握手）；
  只支持旧协议握手的客户端会收到 `-32601`，需要改用 rust-mcp-sdk 1.x。

---

## 自动更新配置（开发者）

AShell 集成了 Tauri 2 Updater，通过 GitHub Releases 分发更新。首次启用需要完成以下一次性配置：

### 1. 生成签名密钥

```bash
npx @tauri-apps/cli signer generate -w ~/.tauri/ashell.key
```

按提示设置密码，命令会输出 Public Key 并将私钥写入指定文件。

### 2. 配置公钥

将上一步输出的 Public Key 填入 `src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey` 字段（替换占位符 `REPLACE_WITH_YOUR_PUBLIC_KEY`）。

### 3. 添加 GitHub Secrets

在仓库 **Settings → Secrets and variables → Actions** 中添加：

| Secret 名 | 值 |
|---|---|
| `TAURI_SIGNING_PRIVATE_KEY` | 私钥文件完整内容 |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 生成密钥时设置的密码 |

配置完成后，每次推送 `v*` 标签触发 `tauri-action` 时会自动签名更新包并生成 `latest.json` 上传到 Release，应用内的检查更新即可正常工作。

---

## 许可证

MIT
