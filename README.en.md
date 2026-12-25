<h1 align="center"><img src="./public/icon.png" width="48" height="48" align="absmiddle" alt=""> AShell</h1>

<p align="center">
  <strong>AShell is a modern, cross-platform terminal / SSH client — free and open source.</strong>
</p>

<p align="center">
  Local terminal, remote SSH, SFTP, host monitoring, port forwarding and an AI assistant in one desktop app.<br>
  SSH credentials are encrypted at rest locally, the AI sidecar runs on your own machine, and a Docker-deployed Web server mode is also available.
</p>

<p align="center">
  <a href="https://github.com/vcqr/ashell/releases"><img src="https://img.shields.io/github/v/release/vcqr/ashell?style=flat-square&amp;label=release&amp;color=ea7233" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-68707a?style=flat-square" alt="Windows, macOS and Linux">
  <a href="./LICENSE"><img src="https://img.shields.io/badge/license-MIT-2f7d6f?style=flat-square" alt="MIT license"></a>
  <a href="#features"><img src="https://img.shields.io/badge/stack-Tauri%202%20%7C%20Vue%203-1685d1?style=flat-square" alt="Tauri 2 and Vue 3"></a>
  <a href="https://github.com/vcqr/ashell/stargazers"><img src="https://img.shields.io/github/stars/vcqr/ashell?style=flat-square&amp;label=GitHub%20Stars&amp;color=ffb800" alt="GitHub Stars"></a>
</p>

<p align="center">
  <a href="https://vcqr.github.io/ashell/"><strong>Official Website</strong></a> ·
  <a href="https://github.com/vcqr/ashell/releases">Download</a> ·
  <a href="#web-server-mode-browser-access">Web Server Mode</a> ·
  <a href="#agent-api-cli--mcp">Agent API</a> ·
  <a href="./README.md">简体中文</a>
</p>

<p align="center">
  <img src="./ui.png" width="900" alt="AShell terminal, SSH and AI assistant UI">
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#build-from-source">Build from Source</a>
</p>

---

## Features

### 🖥 Terminal
- **Cross-platform**: macOS / Windows / Linux, covering x86_64 and ARM64.
- **Multi-tab, multi-window & split panes**: draggable tab reordering, side-by-side / stacked / grid splits, rich right-click menu (reconnect / disconnect / clone connection / new window / copy SSH address / rename / export session), seamless cross-window operations.
- **Local terminal**: Windows ConPTY (winpty fallback on legacy systems) / Unix forkpty, supports PowerShell, cmd, Git Bash, Bash, Zsh, Fish.
- **Remote SSH**: PTY + binary-safe frame passthrough, full preservation of color control codes; jump hosts, plus Telnet and serial connections.
- **Hardware-accelerated rendering**: WebGL + ligatures + clickable web links + Unicode 11 + search + serialization + optional timestamps.
- **Progress bar detection**: automatically recognizes text-style progress from `cargo` / `brew` / `wget` / `curl` / `git` / `rsync` / `docker`, mirrored to the taskbar and terminal top bar.
- **Command suggestions**: Trie prefix matching + history keyword search, with clearable history; password prompts and commands with inline secrets are excluded.
- **sudo auto-fill**: recognizes sudo password prompts and auto-fills.
- **ZMODEM transfer**: detects `rz` / `sz` sessions with a progress-tracked upload / download panel.
- **tmux integration**: list / kill remote tmux sessions, auto-attach when connecting to a tmux host.
- **Configurable actions**: Ctrl + scroll to resize font, left / middle / right mouse behavior (copy on select, smart paste, etc.), cursor style / blink / width, scrollback buffer, Ctrl + F search overlay, custom keybindings and global hotkeys.
- **Disconnect & reconnect**: disconnect behavior configurable (keep tab / close tab / close window); with "keep tab", exponential-backoff auto-reconnect (1s start, 30s cap) plus a manual "reconnect" floating button; system notification when an SSH session drops while unfocused.
- **Display enhancements**: OSC 9;4 taskbar progress (`winget` / `pip` etc.), per-line timestamps with custom format and color, clickable web links and Unicode 11 width fixes.

### 📁 Host Management
- **Three host views**: infinite-nested tree (drag-to-move subtrees, cascading delete, cross-directory copy, batch move / delete, 6-second undo after deletion), plus flat and card views; sort by name or address, pin hosts to top, and search-filter.
- **Credential encryption**: password / private key encrypted at rest with AES-256-GCM, never exposed via Agent APIs; revealing plaintext requires the operation password.
- **Host metadata & custom icons**: name, address, port, username, icon, color, description — categorize freely; drop svg / png / jpg files into `~/.ashell/icons/` to pick them in the host form.
- **SSH Config import**: parses `~/.ssh/config` (skipping wildcard entries) to import hosts in bulk.
- **Quick connect**: search all and recently used hosts by name or address.
- **Resizable side panel**: edge-drag to resize, width persisted across sessions.
- **Split-layout form**: basic info and connection config in separate panes for cleaner editing.

### 📂 SFTP File Management
- **Full CRUD**: list (with owner / permissions / timestamps), mkdir/touch, delete, rename, copy, move, attribute inspection.
- **Streaming transfer**: upload with progress and cancellation, download via native "save as" dialog, folder upload and two-way drag & drop with the local file pane.
- **More actions**: chmod, privilege elevation (sudo), directory usage (`du`), remote compress / extract.
- **Path navigation**: clickable + editable breadcrumb, back / forward, bookmarks & recently visited directories, and current-directory filtering.
- **Connection reuse**: shares the same SSH connection with the terminal - no re-auth needed.
- **Inline preview & editor**: preview images and other browser-supported formats; built-in CodeMirror editor with find / replace, word wrap, font-size adjustment and a row/column status bar, auto-switching to read-only without write permission.
- **Layout & resizable columns**: drawer docks right / left / bottom, local file pane can be pinned to the right; table column widths are drag-adjustable.
- **Permission coloring**: permission column colored independently across owner / group / other.

### 📊 Host Monitoring
- **Real-time resources**: CPU / memory / swap / disk / cumulative network bytes, 1.5s throttled polling; layered collection including macOS model, CPU and GPU hardware details.
- **Top 5 processes**: compatible with both procps and BusyBox.
- **Network throughput**: pure SVG dual-line (rx/tx) ring-buffer chart, per-NIC selection.
- **Disk folding**: root mount shown prominently, other mount points collapsed.

### 🔌 Port Forwarding
- **Three modes**: local (`-L`), remote (`-R`), dynamic (`-D`).
- **Visual rule table**: rule list + live traffic / status refresh.
- **GUI creation**: fill in a form to add a forwarding rule — no CLI needed.

### 📡 Broadcast Input
- **Multi-tab sync**: keystroke-level real-time forwarding to multiple terminals, selectable target tabs.
- **Cross-window support**: source tab selectable, auto-append newline, cross-window broadcast just works.

### 🤖 AI Assistant
- **Multi-engine sidecar**: unified sidecar (sidecar-ai) embedding both the Claude Agent SDK and the Pi coding agent engines (factory-selected via dynamic import); session credentials are injected through internal tools and never written into the conversation history.
- **Providers & models**: multiple custom providers configured by API type with API key / base URL, model list fetching with per-model enable / disable toggles and search — compatible with proxies and self-hosted endpoints.
- **Engine settings**: thinking level, context window, max output tokens, conversation retention rounds (pi sliding-window trimming / claude summarization), streaming toggle; detects a local Claude Code CLI path, and the entire AI UI can be disabled.
- **Send to AI**: terminal selection and SFTP right-click menu support sending content to the AI assistant.
- **Collapsible execution trace**: tool calls and returns aggregated into foldable blocks, with streaming output and segmented thinking display.
- **Destructive-operation confirmation**: y/n approval bar before execution; sensitive info (SSH session credentials) never revealed directly; approval / question events can be pushed to Webhook or WeChat.
- **Remote command execution**: AI reuses the current SSH session and runs remote commands after you authorize, including background tasks with polling.
- **Session management**: quick phrases, MD / JSON export and paste import, automatic history archiving / replay, and imported history injected as context.

### 💾 Backup & Restore
- **Encrypted archives**: passwords derived with PBKDF2, backups encrypted with AES-256-GCM; host passwords and private keys are backed up in machine-local encrypted form and can only be restored on the same machine.
- **Backup scope**: hosts & groups, AI providers & engine settings, app settings, quick phrases, command templates, command history, plus keybindings, terminal config, themes and panel layout preferences.
- **Local & remote**: local encrypted file export / import, plus S3-compatible object storage, SFTP and WebDAV backends with connection testing, backup history management (restore / delete).

### 🔔 Notifications & WeChat Remote
- **Webhook notifications**: AI approval / question events pushed to Feishu (interactive cards), WeCom, DingTalk or custom Webhooks (configurable templates, DingTalk / Feishu signature support).
- **WeChat remote**: scan-to-login personal WeChat bot with long-polling keepalive; AI approval / question events are pushed with `@<session-id>`, and replying `@<session-id> <option or answer>` in WeChat sends the answer back (bound account only; approval Q&A channel, no remote command execution).

### 🔐 Security & Network
- **Operation password**: required for revealing host credentials, clearing audit logs and other sensitive actions.
- **Host keys**: TOFU trust management; SSH host fingerprints are confirmed and stored on first connect.
- **System proxy**: follow system / direct / custom HTTP and SOCKS5 proxy (applies to model list fetching, S3 backups and the AI sidecar; raw SSH TCP is unaffected).
- **Agent authorization**: scoped tokens plus operation audit, see [Agent API](#agent-api-cli--mcp).

### ⌨️ Productivity & Accessibility
- **Command templates**: categorize, search and insert frequently used command snippets.
- **Custom shortcuts**: visual keybinding recorder with conflict detection and shortcut hints in menus; Windows Explorer "Open in AShell" context menu.
- **System tray & global hotkey**: minimize to tray keeping SSH sessions alive, pre-quit confirmation when connections are active, launch at login, global hotkey to show / hide the main window (quake style), and active connection count in the tray.
- **Accessibility**: terminal screen-reader mode (output mirrored to aria-live), accessible button names and keyboard reachability, focus rings and contrast tuning.
- **Settings search & developer options**: section-scoped search with highlighted matches and jump-to-setting; toggle WebView DevTools (F12 / ⌘⌥I).

### 🎨 Window & Appearance
- **Opacity slider**: real-time window opacity adjustment.
- **Acrylic blur**: native blur on macOS / Windows 11, with Rich / Light styles and tint density (Rich requires macOS 26+, falling back automatically on older systems).
- **Background wallpaper**: independent opacity, wallpaper and window transparency decoupled.
- **Fonts & UI scaling**: system font enumeration (deduplicated + sorted), UI font size and overall zoom, monospace font (code / diff / previews), a dozen accent colors plus custom colors.
- **Themes**: separate dark / light terminal palettes editable independently; popular presets from iterm2colorschemes.com, `.itermcolors` and Windows Terminal / xterm JSON import & export, custom theme management and one-click reset.

### 🌐 i18n & Startup
- **Bilingual**: Simplified Chinese / English fully covered, UI language switches on demand.
- **Session restore**: remembers your last tab list, skeleton-restored on startup.
- **Auto-connect**: automatically reconnects remembered tabs on startup.
- **Default shell & custom profiles**: Auto / PowerShell / cmd / Git Bash / Bash / Zsh / Fish selectable, custom startup command and custom profiles in the "+" menu (command line + working directory + icon), plus an optional init command for every new local terminal.
- **Directory follow**: the local file pane follows the active local terminal cwd and the SFTP remote pane follows the cwd reported by the SSH terminal; both can be pinned.

### 🔄 Auto-Update
- **Startup check**: automatically checks GitHub Releases for new versions on launch and shows a notification.
- **One-click update**: click "Download and Install" in the notification or *Settings → About*; the app restarts after installation.
- **Release notes**: new versions display their Release Notes (rendered Markdown).

---

## Download

Grab the installer for your platform from [Releases](https://github.com/vcqr/ashell/releases) or the [Official Website](https://vcqr.github.io/ashell/) (x86_64 and ARM64 builds available):

| Platform | File |
|---|---|
| macOS (Apple Silicon / Intel) | `*.dmg` / `*.app` |
| Windows x64 / ARM64 | `*.exe` (NSIS installer) · `*_portable.zip` (portable) |
| Linux x64 / ARM64 | `*.deb` / `*.rpm` |

The Agent CLI / MCP server is also shipped as a standalone archive `ashell-cli_<version>_<os>_<arch>.tar.gz` / `.zip`.

---

## Build from Source

### Prerequisites

- [Node.js](https://nodejs.org/) 20.19+, 22.12+ or 24+ (24 LTS recommended; Vite 8 requires `^20.19.0 || >=22.12.0`)
- [Rust](https://www.rust-lang.org/) (stable)
- [Bun](https://bun.sh/) (for compiling sidecar binaries)
- Platform deps: Xcode CLT on macOS; MSVC on Windows; webkit2gtk etc. on Linux

### Steps

```bash
# 1. Install frontend dependencies
npm install

# 2. Install sidecar dependencies
cd sidecar-ai && npm install && cd ..

# 3. Development mode (Vite + Rust hot reload)
npm run tauri dev
#    dev does not auto-compile the sidecar; run this first if you need the AI assistant:
npm run sidecar:build

# 4. Production build (auto-compiles sidecar + frontend + bundles)
npm run tauri build
```

> `npm run tauri build` automatically runs `npm run sidecar:build` (compiles the unified AI sidecar binary) first, then `npm run build` (frontend type-check + Vite build) - no manual sidecar compilation needed.


---

## Web Server Mode (Browser Access)

Besides the desktop app, AShell can run as a web server, bringing SSH / SFTP / terminals and the AI assistant to your browser (same core business layer, dual-target build).

### Option 1: Docker (Recommended)

CI builds and publishes a multi-arch (`linux/amd64` + `linux/arm64`) image to GHCR on stable `v*` release tags (or manual workflow dispatch), tagged `{version}`, `{major}.{minor}` and `latest` (prerelease tags containing `-` are skipped):

```bash
# Run (host ~/.ashell is mounted as the data directory; the login token is
# auto-generated on first start)
docker run -d --name ashell-server \
  -p 8090:8090 \
  -v ~/.ashell:/data/.ashell \
  ghcr.io/vcqr/ashell-server:latest

# Or use compose (see docker-compose.yml in the repo for all options)
docker compose up -d
```

> The repo's `docker-compose.yml` uses a separate named volume `ashell-data` and a local `./docker/dist` bind mount, so its data directory differs from `-v ~/.ashell:/data/.ashell` above. To share data with the desktop app, mount the host directory as noted in the compose comments (and don't run both at once).

> The GHCR package is private by default: `docker login ghcr.io` before pulling, or flip the package visibility to Public on the repo's Packages page.

Open `http://<host>:8090` in a browser and sign in with the access token. Token priority (highest first):

1. `--token` argument
2. `ASHELL_WEB_TOKEN` env var
3. `web-token` file in the data directory (auto-generated and printed in the log when neither is set; persists across restarts)

```bash
docker exec ashell-server cat /data/.ashell/web-token
```

### Option 2: Build the Image Locally

```bash
# Cross-compile musl static binaries (ashell-server + AI sidecar) and assemble
# the minimal image. One-time tool: cargo install --git https://github.com/cross-rs/cross --locked cross
# For x86_64 servers: TARGET=x86_64-unknown-linux-musl ./scripts/build-server-image.sh
./scripts/build-server-image.sh

docker compose up -d
```

The image is a minimal COPY-style build (alpine + static binaries + frontend, zero
compilation inside the container), with bash, terminfo and the AI sidecar (app-ai)
built in; the data directory runs as non-root (uid 1000).

### Option 3: Run the Binary Directly

```bash
npm install && npm run build                        # frontend
cd src-tauri && cargo build --release --bin ashell-server --no-default-features --features server
./target/release/ashell-server --bind 0.0.0.0:8090 --dist ../dist
```

### Development Iteration

```bash
./scripts/sync-frontend.sh        # frontend-only changes: build + sync, just refresh the browser
./scripts/build-server-image.sh   # Rust / sidecar changes: full image rebuild
docker compose up -d --build
```

### Notes

- **Feature parity**: SSH / local terminals / Telnet / serial / SFTP / host management / port forwarding / monitoring / tmux / ZMODEM / AI assistant / backup / notifications / Agent integration all run on the same core business layer; desktop-only features (tray, global hotkeys, auto-update, one-click CLI & SKILL install) are hidden automatically. The browser security model cannot intercept hard-reserved keys like Ctrl/Cmd+W/T/N — leaving the page shows a confirmation instead; use `chrome --app=http://<host>:8090` for a near-native experience.
- **Data & keys**: everything (SQLite, encryption key `secret.key`, AI config) lives in the mounted data directory — backing it up backs up everything. Containers always use the file key (`ASHELL_FORCE_KEY_FILE=1`, baked into the image); running on a host can use the OS keychain, or add `--force-key-file` to force the file key.
- **Security**: single-user model; put the server behind an HTTPS reverse proxy for external access.
- **Caution**: don't run the server and the desktop app at the same time when they share a data directory (SQLite).

---

## Agent API (CLI / MCP)

AShell exposes an interface for AI agents and scripts: list the hosts you are authorized for → run
commands / transfer files / manage background jobs (or reuse open terminals). Access is governed by
tokens issued under *Settings → Data & Security → Agent Integration* (authorized folders including
their subtrees, plus a per-host allowlist). An agent token can only run commands by default — never
host credentials, files or backups; SFTP, terminal reuse and host write operations (add / update /
delete / restore) must be enabled separately on the token and are limited to the authorized folders —
every command is audited, and tokens can expire and be revoked.

### Getting ashell-cli

> The desktop installer does not bundle ashell-cli (to avoid shipping the same server stack twice and
> inflating the package size). Get it through the channels below.

- **One-click install from the desktop app**: *Settings → Agent Integration → Command-line tool* → installs to `~/.ashell/bin` (same version as the app)
- **Standalone release archive**: `ashell-cli_<version>_<os>_<arch>.tar.gz` / `.zip` (extracts to an `ashell-cli/` directory containing the binary, `README.txt` and `SKILL.md`)
- **Docker image**: already installed at `/usr/local/bin/ashell-cli`
- **From source**:

  ```bash
  cargo install --path src-tauri --bin ashell-cli --no-default-features --features server
  ```

### Usage

```bash
export ASHELL_SERVER=http://127.0.0.1:8090
export ASHELL_TOKEN=ash_xxx        # or write it to ~/.ashell/cli-token

ashell-cli hosts                          # hosts in this token's scope
ashell-cli exec 12 -- uptime              # run one command; exit code is the remote one
ashell-cli exec prod-web -- 'cd /srv/app && git pull'
ashell-cli --json exec 12 -- df -h        # machine-readable output (sid / reused / kept_alive)
ashell-cli sessions                       # sessions owned by this token
ashell-cli disconnect <sid>               # close a session explicitly
ashell-cli --global-token <token> audit -f  # follow the audit log (global token only)
ashell-cli update-host 12 --port 2222     # change a host (needs host_write; omitted fields stay)
ashell-cli delete-host 12 --yes           # soft-delete a host (needs host_delete)
ashell-cli restore-host 12                # restore a soft-deleted host (needs host_delete)
ashell-cli groups                         # authorized folders (for --gid)
ashell-cli whoami                         # what this credential may do
ashell-cli sftp-put 12 ./app.conf /etc/app.conf   # upload a file (needs sftp)
ashell-cli job-start 12 -- './deploy.sh'  # long-running job (>120s)
```

Sessions are **reused by default**: when a live session for the same host exists, the connection is
reused (probed first, rebuilt if dead), so multi-turn commands don't re-handshake SSH every time.
Idle sessions are reaped after 30 minutes, and a token holds at most 16 at once.
`--fresh` forces a new session, `--close` disconnects right after the command (one-shot).

Multiple arguments after `--` are joined with spaces: wrap commands containing quotes, pipes or
`$()` in a single quoted string (e.g. `ashell-cli exec 12 -- 'python3 -c "print(1+2)"'`). Only
`--server` / `--token` / `--global-token` / `--json` are global flags; `--timeout` / `--close` /
`--allow-dangerous` belong to individual subcommands and must follow the subcommand name.

### 2FA / keyboard-interactive authentication

For hosts requiring TOTP codes or keyboard-interactive prompts:

- **Password-only keyboard-interactive** (`Password:` prompt, server disables `PasswordAuthentication`):
  if the password is already saved in AShell it is answered automatically — no extra CLI flags needed.
- **TOTP / verification code hosts** have two paths:
  1. **Keep codes out of the AI conversation (privacy first)**: log into the host in the AShell UI, complete 2FA,
     keep the terminal tab open, and let the CLI reuse it via `terminal-sessions` + `terminal-exec` (agent tokens
     need `allow_terminal` and the host in scope; global token sees all open terminals).
  2. **Native CLI 2FA flags**: `exec`, `sftp-ls`/`get`/`put` and all `job*` subcommands accept
     `--totp <CODE>`, `--kbd-answer <VALUE>` (repeatable) and `--kbd-stdin` (mutually exclusive):
     - Running without codes fails with exit code 1; stderr includes `kind=keyboard_interactive` and the
       pending prompts in order (only `answered=false` prompts are listed — auto-answered passwords are neither
       listed as pending nor sent back to you).
     - Use `--totp` for a single code (also works one-shot on "password + TOTP" hosts with a saved password);
       pass multiple `--kbd-answer` values in the exact order of `answered=false` prompts when several remain;
       or use `--kbd-stdin` to read one answer per line from stdin (prompts go to stderr, wrong codes re-prompt
       up to 3 rounds, early EOF fails cleanly). Note: on a real TTY stdin input is not hidden.
     - **Session reuse without re-prompting**: 2FA runs only when establishing a session. While a live session
       for this token on that host exists (30-minute idle TTL), later `exec` / `sftp-*` / `job-*` calls reuse it
       without codes (`exec --fresh` forces a new authenticated connection).
     - **Security**: stored passwords are spliced into password positions server-side and never sent to CLI/MCP
       (401 bodies omit `given`); codes are never written to audit logs; pending challenges stay in server memory
       for at most 5 minutes. Never guess codes or loop on 401.
- Missing/invalid private-key passphrase returns 401 `ssh private key passphrase required`: the CLI cannot prompt
  for passphrases — configure the passphrase in AShell or use "UI login + `terminal-exec`".

### Host write operations (add / update / delete / restore)

The host list is read-only for agent tokens by default; `host_write` (add / update) and `host_delete`
(delete / restore) must be enabled when the token is created in "Settings → Agent integration" (the
global access token is unrestricted), and every write is audited:

- `add-host` (`host_write`): SSH hosts only. `--name` / `--addr` / `--user` are required, plus
  `--port` (default 22), `--password`, `--password-stdin`, `--private-key-path`, `--gid` (default 0 =
  root folder), `--desc`, `--jump-host-id`. An agent token may only create hosts **inside its
  authorized folders** (the root folder is never writable), and the jump host must be in scope too.
  Passwords are stored encrypted and never returned (`--password` lands in shell history and the
  process list — prefer `--password-stdin` reading one line from stdin, or a private key path). The
  new host's SSH key is not trusted automatically: the first `exec` returns 409 until the fingerprint
  is trusted in the UI.
- `update-host` (`host_write`): change an existing host; omitted fields stay untouched (also supports
  `--password-stdin`; `--clear-password` / `--no-jump-host` remove them explicitly). SSH hosts only;
  moving to another folder or jump host is scope-checked like adding.
- Host objects returned by `hosts` and write endpoints carry `id / name / addr / port / protocol /
  username / gid / group_name / desc / jump_host_id`, so `desc` and `jump_host_id` can be verified
  after a write (never credentials).
- `groups` / `whoami`: authorized folder ids and the current token's scopes and capabilities
  (no capability needed — read-only over your own scope).
- `delete-host <host> --yes` (`host_delete`): soft delete, credentials are kept. **Without `--yes`
  the target is only reported back and the CLI exits with 2.** Deletion is refused (400) while
  another host uses this one as its jump host.
- `restore-host <id>` (`host_delete`): restores a soft-deleted host, id only; returns 409 when the
  host's folder was deleted or its jump host is still deleted.
- Backing endpoints: `POST /api/agent/hosts`, `PUT /api/agent/hosts/{id}`,
  `DELETE /api/agent/hosts/{id}`, `POST /api/agent/hosts/{id}/restore`, `GET /api/agent/groups`,
  `GET /api/agent/whoami`; MCP tools `add_host` / `update_host` / `delete_host` (requires
  `confirm: true`) / `restore_host` / `list_groups` / `whoami`.

### File transfer (sftp capability)

The `sftp` capability (off by default, enabled when the token is created) opens list / upload /
download on hosts inside the token's scope:

- `sftp-put` / `sftp-get` stream by default: bytes flow between the caller and the remote host and
  land on the machine running the CLI; `--from-local` / `--to-local` switch to reading and writing
  **absolute paths on the machine running AShell** — granting `sftp` means the agent can read and
  write files that user can access there, so grant it only to trusted agents.
- Remote paths must be absolute (`sftp-ls` without path lists the home directory); an existing target
  is refused by default (409 on remote, non-zero exit for an existing local `sftp-get` target) unless
  `--force` (applies to both streaming and `--to-local` modes). Every operation is audited.
- Streaming downloads write to a sibling `.part-<pid>` file and rename on completion (no half-written
  target on failure) and use a dedicated HTTP client with connect timeout only (no 180s total transfer
  cap). Download audit rows are written when the stream finishes, with the actual bytes written.
- Endpoints: `GET /api/agent/sftp/list`, `GET /api/agent/sftp/download`,
  `POST /api/agent/sftp/upload` (multipart streaming), `POST /api/agent/sftp/download-to-local`,
  `POST /api/agent/sftp/upload-from-local`; MCP tools `sftp_list` / `sftp_download` / `sftp_upload`
  are text-only (`sftp_download` streams up to `max_bytes` instead of buffering the whole file).

### Long-running jobs (beyond 120 seconds)

`exec` / `terminal-exec` cap at 120s; `job-start` wraps the command in `nohup` on the remote
host, with log / exit code / pid files in a remote workdir (default `~/.ashell-jobs`):

- `job-start <host> -- '<cmd>'` returns the job id and log path; `job-logs` (remote `tail -c`,
  200KB by default), `job-status` (running / done / gone), `job-kill` (SIGKILL to the job shell),
  `jobs` to list (`jobs <host>` takes no `<job>` argument).
- **The server keeps no state**: a job is located by "host + workdir + job id", every control call
  passes the same host and workdir; restarting AShell does not affect the remote process, and remote
  files are not cleaned up automatically. `job-status`'s own process exit code is 0 when the query
  succeeds — read the job's exit code from `done (exit N)` or `--json`'s `exit_code`.
- The dangerous-command guard applies to jobs too, and `nohup` / `setsid` / `sh -c '…'` wrappers do
  not bypass it (both the raw command and the final wrapped command line are checked). Lifting follows
  `exec`: agent tokens use their own `allow_dangerous` switch; with the global token, pass
  `--allow-dangerous` on `job-start` (or `allow_dangerous: true` on MCP `job_start`) per command after
  user approval.
- Endpoints: `POST /api/agent/jobs`, `GET /api/agent/jobs`, `GET /api/agent/jobs/status`,
  `GET /api/agent/jobs/logs`, `POST /api/agent/jobs/kill`; MCP tools `job_start` / `list_jobs` /
  `job_status` / `job_logs` / `job_kill`.

### Shell completions

```bash
# bash
mkdir -p ~/.local/share/bash-completion/completions
ashell-cli completions bash > ~/.local/share/bash-completion/completions/ashell-cli

# zsh (make sure ~/.zfunc is on fpath, and .zshrc has autoload -Uz compinit && compinit)
mkdir -p ~/.zfunc
ashell-cli completions zsh > ~/.zfunc/_ashell-cli

# fish
mkdir -p ~/.config/fish/completions
ashell-cli completions fish > ~/.config/fish/completions/ashell-cli.fish

# Windows PowerShell (append to the current user's profile)
ashell-cli completions powershell >> $PROFILE
```

### Skill doc for AI agents

`skills/ashell-cli/SKILL.md` in the repo is an agent-facing usage guide (when to use the CLI,
credential setup, `exec` vs `terminal-exec`, exit-code and error-handling conventions). In the
desktop app, *Settings → Agent Integration* installs it with one click to the global skills
directory `~/.agents/skills/ashell-cli/SKILL.md`, or to any chosen directory as
`<dir>/ashell-cli/SKILL.md`. You can also copy it manually to `~/.zcode/skills/ashell-cli/`
(ZCode) or `~/.claude/skills/ashell-cli/` (Claude Code).

### Using the global access token

The global access token is the login password. Handed to the CLI / MCP it is not scope-limited, and it
can also reuse the terminals you already have open in the UI:

```bash
ashell-cli --global-token <token> hosts
export ASHELL_GLOBAL_TOKEN=<token>        # or via environment variable
```

Get it under *Settings → Agent Integration → Global Token → Reveal* (requires the operation password).
The same dialog shows the server address: the desktop app picks a random port and a fresh token on every
start, while the server form keeps both fixed.

- Credential precedence: `--global-token` / `--token` on the command line > `ASHELL_GLOBAL_TOKEN` /
  `ASHELL_TOKEN` > `~/.ashell/cli-token` (agent tokens only). The two command-line flags are mutually
  exclusive. The global token is accepted from arguments only — the CLI never reads it from a file on disk.
- The dangerous-command guard applies to the global token as well and must be lifted per call: pass
  `--allow-dangerous` on `exec` / `terminal-exec` / `job-start`, or `allow_dangerous: true` over MCP. The
  lift covers that one command only; an agent token is governed by its own allow switch and cannot be
  lifted per request.
- **Positioning**: the global token is for temporary collaboration with an agent — in the desktop app
  it is regenerated on every start, so handing it out temporarily is safe by design. The
  `~/.ashell/web-token` of the server / serve form is a persisted long-lived credential; never hand it
  out as a temporary token. For unattended automation, prefer an agent token (headless: `ashell-cli serve`).
- **Observability lives in `terminal-exec`**: commands appear on your screen; `exec` is a silent channel
  with only post-hoc audit. Terminal reuse is opt-in for agent tokens (enable "Allow terminal reuse"
  when creating the token, off by default); the global token can always reuse.

### Headless: no desktop app needed

`ashell-cli serve` starts the local AShell service headlessly (same entry as `ashell-server`):
fixed port, persisted token. Together with the CLI it forms a complete loop — no desktop app required:

```bash
ashell-cli serve --port 8090                # or --host 0.0.0.0 to expose; first run generates ~/.ashell/web-token and prints it

export ASHELL_SERVER=http://127.0.0.1:8090
export ASHELL_GLOBAL_TOKEN=$(cat ~/.ashell/web-token)
ashell-cli hosts                             # every subcommand now hits this fixed address
```

- The data directory is shared with the desktop app (`~/.ashell/`): **do not run both at once**
  (SQLite contention); give serve a separate `HOME` if you need them in parallel.
- Headless environments (CI / containers): add `--force-key-file` to skip the OS keychain.
- `ashell-server` and `ashell-cli serve` share one argument definition and startup entry
  (`--host` / `--port` / `--bind` / `--web-token` / `--force-key-file` / `--dist`); standalone
  `ashell-server` additionally accepts `--token` as an alias for `--web-token`. With `ashell-cli serve`,
  write `--web-token` after `serve` (a `--token` placed before `serve` is the client Agent token flag
  and is ignored with a warning).
- Agent tokens created in the desktop app work as-is (same database), or issue one via
  `POST /api/agent-tokens` with the global token.

### Reusing an open terminal

`exec` opens its own stateless channel. When you need **the shell that is on the user's screen** (already
in a directory, already `sudo -s`, environment already in place), list and reuse the active terminal sessions:

```bash
ashell-cli terminal-sessions                    # sid / kind / host / completion signal
ashell-cli terminal-exec <sid> -- 'git status'  # the command is typed into the user's visible terminal
```

- That shell is **stateful and has a TTY**: `cd` / `export` / `sudo -s` persist between calls and change
  what the user sees next. Assume the user is watching — never inject passwords, and never run full-screen
  or interactive programs.
- Exit codes: SSH terminals running bash / zsh have a completion signal (`completion: hooked`), so the exit
  code is reliable. Local terminals, Telnet, serial and csh / fish have none (`none`): completion is inferred
  from output going quiet, `exit_code` is null, and the CLI exits 0 with a note on stderr — judge the result
  from the output.
- Visibility: the global access token sees every open terminal, local ones included. An agent token only
  sees terminals of hosts inside its scope; local and out-of-scope terminals are hidden and return 404.
- Backing endpoints: `GET /api/agent/terminal-sessions`, `POST /api/agent/terminal-sessions/{sid}/exec`.

### As an MCP server

`ashell-cli mcp` (stdio) speaks **both** the **legacy handshake protocol** (`initialize` / `ping` /
`notifications/initialized`, 2024-11-05 ~ 2025-11-25) and the **2026-07-28 stateless protocol**:

- Clients that default to `initialize` (Claude Code, Cursor, …) work out of the box with the plain
  config below — no extra fields needed:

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

- **ZCode user-level config** (`~/.zcode/cli/config.json`): the default works through the handshake
  compatibility layer; to pin the 2026-07-28 stateless protocol explicitly, set
  `"protocolVersion": "2026-07-28"` (`legacy` / `auto` / `2026-07-28` are supported):

  ```json
  "ashell": {
    "command": "ashell-cli",
    "args": ["mcp"],
    "protocolVersion": "2026-07-28",
    "env": { "ASHELL_SERVER": "…", "ASHELL_GLOBAL_TOKEN": "…" }
  }
  ```

Replace `ASHELL_TOKEN` with `ASHELL_GLOBAL_TOKEN` to run with the global access token.

Tools (21 total; `tools/list` is filtered by this token's capabilities so only permitted tools are listed):
`list_hosts` / `connect` / `exec` / `disconnect` / `list_sessions` / `list_terminal_sessions` /
`terminal_exec` / `add_host` / `update_host` / `delete_host` / `restore_host` / `list_groups` /
`whoami` / `sftp_list` / `sftp_download` / `sftp_upload` / `job_start` / `list_jobs` / `job_status` /
`job_logs` / `job_kill`.

MCP conventions:

- Pass `host` (id or name) directly to `exec` — `connect` beforehand is not required; you may pass
  `sid` instead (`host` wins if both are given). Sessions are reused by default; no need to
  `disconnect` after every call. `connect` is only for pre-warming or when you explicitly want a sid.
- **2FA**: `connect` and `exec` (when opening a session via `host`) accept optional `kbd_answers: string[]`,
  holding answers for the `answered=false` prompts from the 401 `keyboard_interactive` error text in exact order.
  The first call without codes returns `isError` listing pending prompts — ask the user for codes and retry ONCE,
  never guess or loop. Once connected, later `sftp_*` / `job_*` calls reuse that session without codes.
- Timeout parameter is `timeout_ms` on both `exec` and `terminal_exec` (milliseconds, 1..120000;
  `wait_ms` accepted as alias). `username` accepts `user`, `remote` and `path` are aliases of each
  other. Misspelled unknown parameters fail with a clear error instead of being silently ignored.
- `delete_host` needs `confirm: true`; `job_start` / `exec` / `terminal_exec` accept `allow_dangerous`
  (same rules as CLI); `sftp_download` / `sftp_upload` are text-only (`sftp_download` truncates via
  streaming) — use CLI `sftp-get` / `sftp-put` for binary or large files.

### Notes

- The target host's SSH host key must already be trusted in the AShell UI (agents have no confirmation step and never auto-trust).
- `exec` uses an exec channel: no TTY, and the shell is not stateful (`cd` / `export` do not persist across calls).
- Dangerous commands (`rm -rf`, shutdown/reboot, raw block-device writes, …) are blocked server-side by default; an agent token can opt out.
- Every command — including blocked ones — is audited (retained for 90 days / up to 10,000 rows), mirrored to `agent-audit.jsonl` in the data directory for `tail -f` and log collectors, and filterable / CSV-exportable under *Agent Integration → Audit*; tokens can be set to expire in 7 / 30 / 90 days or never, and actions done with the global access token are recorded as “全局令牌”.
- `ashell-cli mcp` is built on rust-mcp-sdk 2.x: natively stateless 2026-07-28, with a built-in
  compatibility layer in the server handler for legacy `initialize` handshakes and requests without
  `_meta`, so both legacy and stateless MCP clients connect out of the box.

---

## License

MIT
