<h1 align="center"><img src="./public/icon.png" width="48" height="48" align="absmiddle" alt=""> AShell</h1>

<p align="center">
  <strong>AShell 是现代化、跨平台的终端 / SSH 客户端，免费、开源。</strong>
</p>

<p align="center">
  把本地终端、远程 SSH、SFTP、主机监控、端口转发与 AI 助手整合到一个桌面应用里，<br>
  SSH 凭证本地加密存储，AI sidecar 在本机运行；也提供 Docker 一键部署的 Web 服务器形态。
</p>

<p align="center">
  <a href="https://github.com/vcqr/ashell/releases"><img src="https://img.shields.io/github/v/release/vcqr/ashell?style=flat-square&amp;label=release&amp;color=ea7233" alt="已发布版本"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-68707a?style=flat-square" alt="Windows、macOS 与 Linux">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/license-MIT-2f7d6f?style=flat-square" alt="MIT 许可证"></a>
  <a href="#功能特性"><img src="https://img.shields.io/badge/stack-Tauri%202%20%7C%20Vue%203-1685d1?style=flat-square" alt="Tauri 2 与 Vue 3"></a>
  <a href="https://github.com/vcqr/ashell/stargazers"><img src="https://img.shields.io/github/stars/vcqr/ashell?style=flat-square&amp;label=GitHub%20Stars&amp;color=ffb800" alt="GitHub Stars"></a>
</p>

<p align="center">
  <a href="https://vcqr.github.io/ashell/"><strong>官方网站</strong></a> ·
  <a href="https://github.com/vcqr/ashell/releases">下载 AShell</a> ·
  <a href="#web-服务器模式浏览器访问">Web 版</a> ·
  <a href="#agent-接口cli--mcp">Agent 接口</a> ·
  <a href="./README.en.md">English</a>
</p>

<p align="center">
  <img src="./ui.png" width="900" alt="AShell 终端、SSH 与 AI 助手界面">
</p>

<p align="center">
  <a href="#功能特性">功能特性</a> ·
  <a href="#从源码构建">从源码构建</a>
</p>

---

## 功能特性

### 🖥 终端
- **跨平台**：macOS / Windows / Linux，覆盖 x86_64 与 ARM64。
- **多 Tab 多窗口与分屏**：Tab 拖拽重排、左右 / 上下 / 网格分屏、右键菜单（重连 / 断开 / 复制连接 / 新窗口 / 复制 SSH 地址 / 重命名 / 导出会话），跨窗口无缝操作。
- **本地终端**：Windows ConPTY（老系统 winpty 回退）/ Unix forkpty，支持 PowerShell、cmd、Git Bash、Bash、Zsh、Fish。
- **远程 SSH**：PTY + 二进制安全帧透传，颜色控制码完整保留；支持跳板机，以及 Telnet / 串口连接。
- **渲染加速**：WebGL 渲染 + 连字（ligatures）+ 网页链接可点 + Unicode 11 + 搜索 + 序列化 + 可选时间戳。
- **进度条识别**：自动识别 `cargo` / `brew` / `wget` / `curl` / `git` / `rsync` / `docker` 等命令的文本进度，同步到任务栏与终端顶部。
- **命令输入建议**：Trie 前缀匹配 + 历史关键字搜索，可清空历史；密码提示输入与内嵌密码/密钥的命令不记入历史。
- **sudo 自动填充**：识别 sudo 密码提示并自动填充。
- **ZMODEM 传输**：识别 `rz` / `sz` 会话，提供带进度的上传 / 下载面板。
- **tmux 集成**：列出 / 终止远端 tmux 会话，连接 tmux 主机时自动 attach。
- **可配置操作**：Ctrl + 滚轮调字号、左键 / 中键 / 右键行为可配（选中即复制、智能粘贴等）、光标样式 / 闪烁 / 粗细、滚动缓冲区、Ctrl + F 搜索浮层、自定义快捷键与全局热键。
- **断连与重连**：断连行为可选保持标签页 / 自动关闭标签页 / 关闭窗口；保持标签页时支持指数退避自动重连（1s 起步、30s 封顶）与手动「重新连接」浮层按钮；失焦时 SSH 断连系统通知。
- **终端显示增强**：OSC 9;4 任务栏进度条（`winget` / `pip` 等）、逐行时间戳（自定义格式与颜色）、网页链接识别与 Unicode 11 宽度修正。

### 📁 主机管理
- **三种主机视图**：无限层级目录树（拖拽移动子树、级联删除、跨目录复制、批量移动 / 删除、删除后 6 秒内撤销恢复），以及平铺 / 卡片视图；支持按名称或地址排序、主机置顶与搜索过滤。
- **凭证加密**：密码 / 私钥用 AES-256-GCM 加密落盘，不经 Agent 接口外泄；查看明文需操作密码。
- **主机元信息与自定义图标**：名称、地址、端口、用户名、图标、颜色、描述，自由归类；把 svg / png / jpg 放进 `~/.ashell/icons/` 即可在编辑表单中选用。
- **SSH Config 导入**：解析 `~/.ssh/config`（跳过通配符条目）批量导入主机。
- **快捷连接**：按名称 / 地址搜索全部与最近连接的主机，快速打开会话。
- **可调宽侧面板**：边缘拖拽调宽，宽度持久化记忆。
- **左右分栏表单**：基本信息与连接配置分栏，编辑更清晰。

### 📂 SFTP 文件管理
- **完整 CRUD**：列出（含属主 / 权限 / 时间戳）、新建目录 / 文件、删除、重命名、复制、移动、属性查看。
- **流式传输**：上传带进度与可取消、下载走原生"另存为"对话框、支持文件夹整传与本地文件面板双向拖拽。
- **更多操作**：chmod、权限提升（sudo）、目录大小统计（du）、远端压缩 / 解压。
- **路径导航**：可点击 + 可编辑的面包屑、前进 / 后退、书签与最近访问、当前目录过滤。
- **连接复用**：与终端共享同一 SSH 连接，无需重新认证。
- **在线预览与编辑**：图片等浏览器支持的格式可直接预览；内置 CodeMirror 编辑器，支持查找 / 替换、自动换行、字号调节、行列状态栏，无写权限时自动切只读。
- **布局与列宽**：抽屉支持右 / 左 / 底三向停靠，本地文件面板可固定到右侧，表格列宽可拖动调整。
- **权限着色**：权限列按属主 / 属组 / 其他三段独立着色。

### 📊 主机监控
- **实时资源**：CPU / 内存 / 交换 / 磁盘 / 累计网络字节，1.5s 节流轮询；分层采集并补齐 macOS 机型、CPU 与显卡等硬件明细。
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
- **多引擎 sidecar**：统一 sidecar（sidecar-ai）内嵌 Claude Agent SDK 与 Pi coding agent 双引擎（工厂模式按需动态加载）；会话凭证经内部工具注入，不写入对话历史。
- **供应商与模型**：多供应商管理，按 API 类型配置 API Key / Base URL，支持拉取模型列表后勾选启用 / 禁用与搜索，兼容代理与自托管端点。
- **引擎参数**：思考等级、上下文窗口、单次输出上限、上下文保留轮数（pi 滑窗裁剪 / claude 摘要压缩）、流式输出开关；可检测本机 Claude Code CLI 路径，也可整体关闭 AI 入口。
- **发送给 AI**：终端选中文本与 SFTP 右键菜单支持发送给 AI 助手。
- **执行过程可折叠**：工具调用与返回聚合成可折叠块，支持流式输出与思考分段显示。
- **破坏性操作确认**：执行前弹 y/n 确认条；敏感信息（SSH 会话凭证）不直接透露，审批 / 提问事件可推送到 Webhook 或微信。
- **远程命令执行**：AI 自动复用当前 SSH 会话，在你授权后执行远程命令，支持后台任务执行与轮询。
- **会话管理**：AI 常用语、会话历史 MD / JSON 导出与粘贴导入、历史自动归档回放，导入历史可作为上下文注入。

### 💾 备份与恢复
- **加密打包**：密码经 PBKDF2 派生密钥，用 AES-256-GCM 加密备份；主机密码与私钥以本机加密形式备份，仅限当前机器恢复。
- **备份范围**：主机与分组、AI 供应商与引擎、应用设置、常用短语、命令模板、命令历史，以及键位、终端配置、主题、面板布局等界面偏好。
- **本地与远端**：支持本地加密文件导出 / 导入，以及 S3 兼容对象存储、SFTP、WebDAV 三种远端备份与恢复、连接测试与备份历史管理（恢复 / 删除）。

### 🔔 通知与微信远程
- **Webhook 通知**：AI 审批 / 提问事件推送到飞书（interactive 卡片）、企业微信、钉钉或自定义 Webhook（模板可配，支持钉钉加签与飞书签名）。
- **微信远程**：扫码登录微信机器人，长轮询保活；AI 审批 / 提问以 `@<会话ID>` 推送到微信，在微信回复 `@<会话ID> 序号或答案` 即可远程答复（仅绑定账号可操作；提供审批问答通道，不提供远程命令执行）。

### 🔐 安全与网络
- **操作密码**：查看主机明文凭证、清空审计等敏感操作需先验证操作密码。
- **主机指纹**：TOFU 信任管理，首次连接需确认并保存 SSH 主机密钥。
- **系统代理**：跟随系统 / 直连 / 自定义 HTTP 与 SOCKS5 代理（作用于模型列表拉取、S3 备份与 AI sidecar，SSH 原始 TCP 不受影响）。
- **Agent 授权**：作用域令牌 + 操作审计，详见 [Agent 接口](#agent-接口cli--mcp)。

### ⌨️ 效率与无障碍
- **命令模板**：常用命令片段分类管理、搜索与一键插入。
- **自定义快捷键**：键位绑定可视化录制与冲突提示，菜单显示对应快捷键；Windows 支持资源管理器右键「在 AShell 中打开」。
- **系统托盘与全局唤起**：最小化到托盘保持 SSH 会话、退出前活动连接确认、开机自启、全局快捷键（quake 式显示 / 隐藏主窗口）、托盘展示活动连接数。
- **无障碍**：终端读屏模式（输出同步到 aria-live）、按钮可访问名称与键盘可达、焦点环与对比度优化。
- **设置搜索与开发者选项**：按分区搜索设置项并高亮命中片段、跳转定位；可开启 WebView 开发者工具（F12 / ⌘⌥I 切换）。

### 🎨 窗口与外观
- **透明度滑块**：实时调整窗口不透明度。
- **Acrylic 毛玻璃**：macOS / Windows 11 原生模糊效果，可选浓郁 / 轻盈风格与磨砂浓度（浓郁风格需 macOS 26+，旧系统自动降级）。
- **背景壁纸**：独立透明度，壁纸与窗口透明分离。
- **字体与界面缩放**：系统字体枚举（去重 + 字典序）、界面字号与整体缩放、等宽字体（代码 / diff / 预览）、十余种强调色与自定义颜色。
- **主题**：暗色 / 亮色两套终端配色可分别编辑；内置 iterm2colorschemes.com 流行预设，支持 `.itermcolors` 与 Windows Terminal / xterm JSON 导入导出、自定义主题管理与一键恢复默认。

### 🌐 国际化与启动
- **双语**：简体中文 / English 完整覆盖，UI 语言随选随切。
- **会话恢复**：记住上次的 Tab 列表，启动时骨架恢复。
- **自动连接**：启动时自动连接记住的 Tab。
- **默认 Shell 与自定义启动项**：可选 Auto / PowerShell / cmd / Git Bash / Bash / Zsh / Fish，支持自定义启动命令与「+」菜单中的自定义启动项（命令行 + 工作目录 + 图标）；新建本地终端可配置初始命令。
- **目录跟随**：本地文件抽屉跟随本地终端 cwd，SFTP 远程栏跟随 SSH 终端上报的工作目录，并均可固定显示。

### 🔄 自动更新
- **启动自动检查**：应用启动后自动检查 GitHub Releases 是否有新版本，发现时弹出通知。
- **一键更新**：通知或「设置 > 关于」中点击「下载并安装」，下载完成后自动重启。
- **更新日志**：检查到新版本时展示 Release Notes（Markdown 渲染）。

---

## 下载安装

前往 [Releases](https://github.com/vcqr/ashell/releases) 或对[官方网站](https://vcqr.github.io/ashell/)下载对应平台的安装包（均提供 x86_64 与 ARM64）：

| 平台 | 文件 |
|---|---|
| macOS (Apple Silicon / Intel) | `*.dmg` / `*.app` |
| Windows x64 / ARM64 | `*.exe`（NSIS 安装包）· `*_portable.zip`（免安装便携版） |
| Linux x64 / ARM64 | `*.deb` / `*.rpm` |

Agent 命令行 / MCP 服务端另提供独立压缩包 `ashell-cli_<版本>_<os>_<arch>.tar.gz` / `.zip`。

---

## 从源码构建

### 环境要求

- [Node.js](https://nodejs.org/) 20.19+、22.12+ 或 24+（推荐 24 LTS，Vite 8 要求 `^20.19.0 || >=22.12.0`）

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

CI 在推送稳定版 `v*` 标签（或手动触发 workflow）时自动构建 `linux/amd64` + `linux/arm64` 双架构镜像发布到 GHCR（标签：`{版本}`、`{主}.{次}`、`latest`；含 `-` 的预发布标签不发布镜像）：

```bash
# 拉取并运行（数据目录 ~/.ashell 挂载进容器，首次启动自动生成登录令牌）
docker run -d --name ashell-server \
  -p 8090:8090 \
  -v ~/.ashell:/data/.ashell \
  ghcr.io/vcqr/ashell-server:latest

# 或用 compose（仓库内 docker-compose.yml，注释含各项可配项）
docker compose up -d
```

> 仓库内的 `docker-compose.yml` 默认使用独立命名卷 `ashell-data` 并挂载本地 `./docker/dist`，与上面 `-v ~/.ashell:/data/.ashell` 的数据目录不同；要与桌面版共用数据请按 compose 注释改挂宿主目录，且勿同时运行。

> GHCR 包首次发布默认为私有：拉取需 `docker login ghcr.io`，或到仓库 Packages 页把包可见性改为 Public。

浏览器打开 `http://<主机IP>:8090`，输入访问令牌登录。令牌获取（优先级从高到低）：

1. `--token` 参数
2. `ASHELL_WEB_TOKEN` 环境变量
3. 数据目录下的 `web-token` 文件（无前两者时自动生成，启动日志会打印；重启不变）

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

- **能力对齐**：SSH / 本地终端 / Telnet / 串口 / SFTP / 主机管理 / 端口转发 / 监控 / tmux / Zmodem / AI 助手 / 备份 / 通知 / Agent 集成等核心能力均由同一套业务层提供；托盘、全局热键、自动更新、CLI 与 SKILL 一键安装等桌面能力自动隐藏。浏览器安全模型无法拦截 Ctrl/Cmd+W/T/N 等硬保留键，离开页面有确认兜底，推荐 `chrome --app=http://<主机>:8090` 应用模式获得近原生体验。
- **数据与密钥**：所有数据（SQLite、加密密钥 `secret.key`、AI 配置）都在挂载的数据目录里，备份该目录即备份一切；容器内强制文件密钥（`ASHELL_FORCE_KEY_FILE=1`，镜像内置），本机直接运行时可用钥匙串（macOS Keychain 等），加 `--force-key-file` 可强制文件密钥。
- **安全提示**：单用户模型，对外暴露请置于 HTTPS 反代之后。
- **注意**：与桌面版共用数据目录时（含 SQLite），请避免两者同时运行。

---

## Agent 接口（CLI / MCP）

AShell 提供一组面向 AI Agent / 脚本的接口：列出授权范围内的主机 → 建立会话 → 执行命令 → 断连。
权限由「设置 → 数据与安全 → Agent 集成」签发的令牌决定（授权目录含整棵子树 + 单台主机白名单）：
令牌默认只能执行命令，拿不到主机凭证、文件、备份等能力；主机写操作（添加 / 删除 / 恢复）需创建令牌时
单独开启对应能力位，且只能在授权目录内进行；每条命令都记审计，令牌可过期、可撤销。

### 获取 ashell-cli

> 桌面安装包不随带 ashell-cli（避免重复打包同一套 server 栈导致体积膨胀），通过下面渠道获取。

- **桌面端一键安装**：「设置 → Agent 集成 → 命令行工具」→ 安装到 `~/.ashell/bin`（与本应用同版本）
- **Release 独立压缩包**：`ashell-cli_<版本>_<os>_<arch>.tar.gz` / `.zip`（解压出 `ashell-cli/` 目录，内含二进制、`README.txt` 与 `SKILL.md`）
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
ashell-cli --json exec 12 -- df -h        # 机器可读输出（含 sid / reused / kept_alive）
ashell-cli sessions                       # 本令牌名下的会话
ashell-cli disconnect <sid>               # 主动断开会话
ashell-cli --global-token <令牌> audit -f  # 跟随操作审计日志（仅全局令牌可用）
ashell-cli update-host 12 --port 2222     # 修改主机（需 host_write；未传的字段保持不变）
ashell-cli delete-host 12 --yes           # 软删除主机（需 host_delete）
ashell-cli restore-host 12                # 恢复被软删的主机（需 host_delete）
ashell-cli groups                         # 授权目录（--gid 用）
ashell-cli whoami                         # 当前凭据的范围与能力位
ashell-cli sftp-put 12 ./app.conf /etc/app.conf   # 传文件（需 sftp 能力位）
ashell-cli job-start 12 -- './deploy.sh' # 后台长任务（>120s）
```

会话**默认复用**：同一台主机已有会话时直接复用连接（复用前先探活，连接已断自动重建），
多轮命令不必每次重新 SSH 握手；会话 30 分钟空闲自动回收，每个令牌最多同时 16 条。
`--fresh` 强制新建会话，`--close` 执行完立即断开（即用即断）。

`--` 之后的多个参数以空格拼接：含引号 / 管道 / `$()` 的命令请整体用一个单引号包住
（如 `ashell-cli exec 12 -- 'python3 -c "print(1+2)"'`）。另外只有 `--server` / `--token` /
`--global-token` / `--json` 是全局选项，`--timeout` / `--close` / `--allow-dangerous` 等均为
子命令专属参数，需放在子命令名之后。

### 2FA / 键盘交互认证（keyboard-interactive）

对要求 TOTP 动态码 / keyboard-interactive 密码提示的主机：

- **纯键盘交互收密码**（提示 `Password:`，服务器禁用 `PasswordAuthentication`）：只要主机在 AShell 里已存密码，
  会自动应答，CLI 无需任何额外参数即可直连。
- **需要 TOTP / 验证码**时有两条路：
  1. **不让验证码进入 AI 对话（隐私优先）**：用户在 AShell 界面登录并完成 2FA、保持终端标签页开着，CLI 走
     `terminal-sessions` + `terminal-exec` 复用已登录 shell（Agent 令牌需开启 `allow_terminal` 且主机在范围内）。
  2. **CLI 原生 2FA 参数**：`exec`、`sftp-ls`/`get`/`put` 及全部 `job*` 子命令均支持
     `--totp <CODE>`、`--kbd-answer <VALUE>`（可重复）、`--kbd-stdin`（三者两两互斥）：
     - 不带码首跑以退出码 1 失败，stderr 带 `kind=keyboard_interactive` 和按顺序列出的待答提示
       （只列 `answered=false` 的项，已自动应答的密码不列入、也不下发密码明文）。
     - 单个验证码用 `--totp`（已存密码的「密码 + TOTP」主机也能一条命令直连）；多个未答提示按报错顺序传多个
       `--kbd-answer`；现场输入或管道喂入用 `--kbd-stdin`（提示打到 stderr，错码自动重问最多 3 轮，stdin EOF 报错）。
     - **会话复用免码**：2FA 只在新建会话时验证一次；同一令牌在该主机的活会话存续期内（30 分钟空闲回收），
       后续 `exec` / `sftp-*` / `job-*` 不带码直接复用（`exec --fresh` 强制新建除外）。
     - **安全边界**：已存密码由服务端本地按提示位置回填，密码明文绝不下发；验证码不写入审计；待应答挑战仅在服务端
       内存暂存 5 分钟。绝不猜码或循环重试 401。
- 私钥 passphrase 未保存时返回 401 `ssh private key passphrase required`：CLI 不支持输入 passphrase，
  请在界面里配置口令或走「界面登录 + `terminal-exec`」。

### 主机写操作（添加 / 修改 / 删除 / 恢复）

主机库对 Agent 令牌默认只读，`host_write`（添加 / 修改）与 `host_delete`（删除 / 恢复）需在
「设置 → Agent 集成」创建令牌时显式开启（全局访问令牌不受限），所有写操作都记审计：

- `add-host`（`host_write`）：只建 SSH 主机，`--name` / `--addr` / `--user` 必填，另有 `--port`
  （默认 22）、`--password`、`--password-stdin`、`--private-key-path`、`--gid`（默认 0 = 根目录）、
  `--desc`、`--jump-host-id`。Agent 令牌**只能落在授权目录内**（根目录恒不可写）；跳板机也必须在范围内。
  密码加密存储、接口不回显（`--password` 会进 shell 历史与进程列表，脚本里优先用
  `--password-stdin` 从标准输入读一行，或改用私钥路径）；新主机的 SSH 主机密钥不自动信任，
  首次 `exec` 返回 409，需在界面里信任。
- `update-host`（`host_write`）：修改已有主机，未传的字段保持不变（同样支持 `--password-stdin`；
  `--clear-password` / `--no-jump-host` 显式清除）；只能改 SSH 主机，换目录 / 换跳板机同样受范围校验。
- `hosts` 与主机写接口返回的脱敏主机对象包含 `id / name / addr / port / protocol / username /
  gid / group_name / desc / jump_host_id`，写后可直接读回核对备注与跳板机（不含任何密码与密钥）。
- `groups` / `whoami`：授权目录 id 与当前令牌的范围、能力位（无需能力位，只读自身范围）。
- `delete-host <host> --yes`（`host_delete`）：软删除，凭证保留；**不加 `--yes` 只回显目标并以
  退出码 2 结束**。被其他主机当作跳板机引用时拒绝（400）。
- `restore-host <id>`（`host_delete`）：恢复软删主机，只接受 id；所属目录已删或跳板机仍是
  删除态时返回 409。
- 对应接口：`POST /api/agent/hosts`、`PUT /api/agent/hosts/{id}`、`DELETE /api/agent/hosts/{id}`、
  `POST /api/agent/hosts/{id}/restore`、`GET /api/agent/groups`、`GET /api/agent/whoami`；
  MCP 工具 `add_host` / `update_host` / `delete_host`（需 `confirm: true`）/ `restore_host` /
  `list_groups` / `whoami`。

### 文件传输（sftp 能力位）

`sftp` 能力位（默认关，创建令牌时开启）开放授权范围内主机的列目录 / 上传 / 下载：

- `sftp-put` / `sftp-get` 默认流式：字节在调用方与远端之间流动，落盘位置是 CLI 所在机器；
  `--from-local` / `--to-local` 改为读写 **AShell 所在机器**的绝对路径——授予 `sftp` 能力位
  等于允许 agent 读写该机器上运行用户可访问的文件，只给可信 agent。
- 远端路径必须绝对路径（`sftp-ls` 省略路径时列家目录）；目标已存在默认拒绝覆盖（远端返回 409，
  `sftp-get` 本地已存在时报错退出非零），加 `--force` 才覆盖（流式与 `--to-local` 一致）。每次操作记审计。
- 流式下载先写同目录 `.part-<pid>` 临时文件、传完再原子改名，中途失败不留半截文件；文件传输走独立
  HTTP 客户端（只设连接超时，不设 exec 的 180s 总超时）。下载流结束后按实际写出字节记审计。
- 接口：`GET /api/agent/sftp/list`、`GET /api/agent/sftp/download`、`POST /api/agent/sftp/upload`
  （multipart 流式）、`POST /api/agent/sftp/download-to-local`、`POST /api/agent/sftp/upload-from-local`；
  MCP 工具 `sftp_list` / `sftp_download` / `sftp_upload` 只走文本（`sftp_download` 流式读到
  `max_bytes` 即停，不把整个文件读入内存）。

### 后台长任务（超过 120 秒）

`exec` / `terminal-exec` 有 120s 硬上限；`job-start` 把命令包成 `nohup` 在远端脱离会话，
日志 / 退出码 / pid 落在远端 workdir（缺省 `~/.ashell-jobs`）：

- `job-start <host> -- '<cmd>'` 返回 job id 与日志路径；`job-logs`（远端 `tail -c`，默认 200KB）、
  `job-status`（running / done / gone）、`job-kill`（SIGKILL 任务 shell，被杀即 gone）、`jobs` 列表
  （`jobs <host>` 不带 `<job>` 参数）。
- **服务端不存状态**：job 由「主机 + workdir + job id」定位，每次控制都带同一台主机与同一 workdir；
  AShell 重启不影响远端进程，远端文件不自动清理。`job-status` 的进程退出码是查询动作的退出码（成功
  查到为 0），任务退出码看 `done (exit N)` 或 `--json` 的 `exit_code`。
- 危险命令护栏同样生效，且 `nohup` / `setsid` / `sh -c '…'` 包装不会绕过检测（原始命令与
  包装后的完整命令行各查一次）。放行口径与 `exec` 一致：Agent 令牌看令牌自身 `allow_dangerous`
  开关；全局令牌经用户同意后可给 `job-start` 加 `--allow-dangerous`（MCP `job_start` 传
  `allow_dangerous: true`）按次放行。
- 接口：`POST /api/agent/jobs`、`GET /api/agent/jobs`、`GET /api/agent/jobs/status`、
  `GET /api/agent/jobs/logs`、`POST /api/agent/jobs/kill`；MCP 工具 `job_start` / `list_jobs` /
  `job_status` / `job_logs` / `job_kill`。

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
`exec` 与 `terminal-exec` 的取舍、退出码与错误处理约定）。桌面端「设置 → Agent 集成」支持
一键安装到全局技能目录 `~/.agents/skills/ashell-cli/SKILL.md`，或选择任意目录按
`<目录>/ashell-cli/SKILL.md` 布局安装；也可手动复制到 `~/.zcode/skills/ashell-cli/`
（ZCode）或 `~/.claude/skills/ashell-cli/`（Claude Code）。

### 使用全局访问令牌

全局访问令牌就是登录密码。交给 CLI / MCP 时不限主机范围，还能复用你在界面上已经打开的终端：

```bash
ashell-cli --global-token <令牌> hosts
export ASHELL_GLOBAL_TOKEN=<令牌>        # 或用环境变量
```

令牌在「设置 → Agent 集成 → 全局令牌 → 查看」获取，需要操作密码；同一弹窗会给出服务地址——
桌面端的服务端口每次启动随机分配，令牌也是每次启动重新生成（服务器形态两者都固定）。

- 凭据优先级：命令行 `--global-token` / `--token` > 环境变量 `ASHELL_GLOBAL_TOKEN` / `ASHELL_TOKEN` >
  `~/.ashell/cli-token`（仅 Agent 令牌）。两个命令行参数互斥；全局令牌只认参数，CLI 不会去读本机的令牌文件。
- 危险命令护栏对全局令牌同样生效，需在调用时显式放行：CLI 给 `exec` / `terminal-exec` / `job-start`
  加 `--allow-dangerous`，MCP 传 `allow_dangerous: true`。放行只对当前这一条命令有效；Agent 令牌
  以令牌自身的放行开关为准，不接受按请求放行。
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
- `ashell-server` 与 `ashell-cli serve` 共用同一套参数解析与启动入口（`--host` / `--port` / `--bind` /
  `--web-token` / `--force-key-file` / `--dist`）；独立 `ashell-server` 额外支持 `--token` 作为
  `--web-token` 的兼容别名。注意 `ashell-cli serve` 后请写 `--web-token`（写在 `serve` 前面的
  `--token` 是客户端 Agent 令牌参数，会被忽略并打印告警）。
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

`ashell-cli mcp`（stdio）同时支持**传统握手协议**（`initialize` / `ping` / `notifications/initialized`，
2024-11-05 ~ 2025-11-25）与 **2026-07-28 无状态协议**：

- Claude Code、Cursor 等默认走 `initialize` 握手的客户端可直接使用下面的通用配置，无需额外字段：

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

- **ZCode 用户级配置**（`~/.zcode/cli/config.json`）：默认配置即可通过握手兼容层工作；若想锁定
  2026-07-28 无状态协议，显式指定 `"protocolVersion": "2026-07-28"`（支持 `legacy` / `auto` /
  `2026-07-28`）：

  ```json
  "ashell": {
    "command": "ashell-cli",
    "args": ["mcp"],
    "protocolVersion": "2026-07-28",
    "env": { "ASHELL_SERVER": "…", "ASHELL_GLOBAL_TOKEN": "…" }
  }
  ```

把 `ASHELL_TOKEN` 换成 `ASHELL_GLOBAL_TOKEN` 即以全局访问令牌运行。

工具（共 21 个，`tools/list` 会按当前令牌能力位过滤，只返回有权使用的工具）：
`list_hosts` / `connect` / `exec` / `disconnect` / `list_sessions` / `list_terminal_sessions` /
`terminal_exec` / `add_host` / `update_host` / `delete_host` / `restore_host` / `list_groups` /
`whoami` / `sftp_list` / `sftp_download` / `sftp_upload` / `job_start` / `list_jobs` / `job_status` /
`job_logs` / `job_kill`。

MCP 侧约定：

- `exec` 直接传 `host`（id 或名称）即可，无需先 `connect`；也可传 `sid`（两者都给时 `host` 优先）。
  默认复用会话，不必每轮 `disconnect`；`connect` 仅用于预热连接或显式要 sid。
- **2FA**：`connect` 与 `exec`（传 `host` 建新会话时）支持可选 `kbd_answers: string[]`，值为 401
  `keyboard_interactive` 报错文本中 `answered=false` 提示按序对应的答案。首次不带码返回 `isError` 并列出
  待答提示——向用户要码后只重试一次，绝不猜码循环；建连成功后后续 `sftp_*` / `job_*` 复用该会话免码。
- `exec` 与 `terminal_exec` 超时参数统一为 `timeout_ms`（毫秒，1..120000；兼容别名 `wait_ms`）。
  `username` 兼容别名 `user`，`remote` / `path` 互为别名；拼错的未知参数会明确报错，不会被静默忽略。
- `delete_host` 需 `confirm: true`；`job_start` / `exec` / `terminal_exec` 支持 `allow_dangerous`（规则同 CLI）；
  `sftp_download` / `sftp_upload` 只走文本（下载流式截断返回），二进制 / 大文件用 CLI 的 `sftp-get` / `sftp-put`。

### 说明

- 目标主机的 SSH 主机密钥需先在 AShell 界面里信任（Agent 侧没有确认环节，不会自动信任）。
- `exec` 走 exec 通道：无 TTY、shell 无状态（`cd` / `export` 不跨调用保留）。
- `rm -rf`、关机重启、写块设备等高危命令默认被服务端拦截（Agent 令牌可单独放行）。
- 每条命令（含被拦截的）都写审计：保留 90 天 / 最多 1 万条，同步追加到数据目录的 `agent-audit.jsonl` 便于 `tail -f` 与日志采集，可在「Agent 集成 → 操作审计」筛选与导出 CSV；令牌支持 7 / 30 / 90 天或永不过期，全局访问令牌的操作记为「全局令牌」。
- `ashell-cli mcp` 基于 rust-mcp-sdk 2.x：原生讲 2026-07-28 无状态协议，并在服务端 handler 层内置了
  传统 `initialize` 握手与无 `_meta` 请求的兼容应答（两种协议客户端均可接入）。

---

## 自动更新签名（Fork 维护者）

主仓库已在 `src-tauri/tauri.conf.json` 配好 `plugins.updater` 公钥与 GitHub Releases `latest.json` 端点，CI 通过 `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` Secrets 自动签名并上传更新包。自行 fork 分发时需执行 `npx @tauri-apps/cli signer generate -w ~/.tauri/ashell.key` 生成新密钥，替换配置中的 `pubkey` 并配置同名 Secrets。

---

## 许可证

MIT
