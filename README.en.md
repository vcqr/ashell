# AShell

English | [简体中文](./README.md)

> A modern, cross-platform terminal / SSH client — bundling a local terminal, remote SSH, SFTP, host monitoring, port forwarding, and an AI assistant into a single desktop app.

AShell focuses on performance, privacy, and customizability. All SSH credentials are encrypted at rest locally; the AI assistant runs on your own machine - your keys never leave your device.

![AShell](./ui.png)

---

## Features

### 🖥 Terminal
- **Cross-platform**: macOS / Windows / Linux, covering x86_64 and ARM64.
- **Multi-tab, multi-window**: draggable tab reordering, rich right-click menu (reconnect / disconnect / clone connection / new window / copy SSH address / rename / export session), seamless cross-window operations.
- **Local terminal**: Windows ConPTY / Unix forkpty, supports PowerShell, cmd, Git Bash, Bash, Zsh, Fish.
- **Remote SSH**: PTY + binary-safe frame passthrough, full preservation of color control codes.
- **Telnet / Serial**: besides SSH, supports Telnet and serial terminal connections.
- **Hardware-accelerated rendering**: WebGL + ligatures + clickable web links + Unicode 11 + search + serialization.
- **Progress bar detection**: automatically recognizes text-style progress from `cargo` / `brew` / `wget` / `curl` / `git` / `rsync` / `docker`, mirrored to the taskbar and terminal top bar.
- **Command suggestions**: Trie prefix matching + history keyword search, with clearable history.
- **sudo auto-fill**: recognizes sudo password prompts and auto-fills.
- **Configurable actions**: Ctrl + scroll to resize font, right/middle mouse button behavior configurable, Ctrl + F search overlay.
- **Reconnect**: offline recovery shows a "reconnect" floating button; local terminal auto-closes its tab on exit.

### 📁 Host Management
- **Infinite-nested tree**: drag-to-move subtrees, cascading delete, cross-directory copy — organize your hosts by folder.
- **Credential encryption**: password / private key encrypted at rest with AES-256-GCM, never exposed through any API.
- **Host metadata**: name, address, port, username, icon, color, description — categorize freely.
- **Resizable side panel**: edge-drag to resize, width persisted across sessions.
- **Split-layout form**: basic info and connection config in separate panes for cleaner editing.

### 📂 SFTP File Management
- **Full CRUD**: list (with owner / permissions / timestamps), mkdir/touch, delete, rename, attribute inspection.
- **Streaming transfer**: upload with progress and cancellation, download via native "save as" dialog, folder upload supported.
- **Breadcrumb path**: clickable + editable for quick navigation.
- **Connection reuse**: shares the same SSH connection with the terminal - no re-auth needed.
- **Inline editor**: built-in CodeMirror editor with find / replace, font-size adjustment, and a row/column status bar.
- **Resizable columns**: table column widths are drag-adjustable.
- **Permission coloring**: permission column colored independently across owner / group / other.

### 📊 Host Monitoring
- **Real-time resources**: CPU / memory / swap / disk / cumulative network bytes, 1.5s throttled polling.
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
- **Multi-agent**: unified sidecar (sidecar-ai) embedding both the Claude Agent SDK and the Pi coding agent engines (factory-selected), one independent process per terminal session.
- **Send to AI**: terminal selection and SFTP right-click menu support sending content to the AI assistant.
- **Collapsible execution trace**: tool calls and returns aggregated into foldable blocks for a clean conversation.
- **Destructive-operation confirmation**: y/n approval bar before execution; sensitive info (SSH session credentials) never revealed directly.
- **Remote command execution**: AI reuses the current SSH session and runs remote commands after you authorize.
- **Configurable model**: custom API key, base URL, and model name, displayed per sidecar type - compatible with proxies and self-hosted endpoints.

### 🎨 Window & Appearance
- **Opacity slider**: real-time window opacity adjustment.
- **Acrylic blur**: native blur on macOS / Windows 11.
- **Background wallpaper**: independent opacity, wallpaper and window transparency decoupled.
- **System font enumeration**: auto-lists installed fonts, deduplicated + sorted.
- **Themes**: dark / light, colors derived uniformly from theme variables.

### 🌐 i18n & Startup
- **Bilingual**: Simplified Chinese / English fully covered, UI language switches on demand.
- **Session restore**: remembers your last tab list, skeleton-restored on startup.
- **Auto-connect**: automatically reconnects remembered tabs on startup.
- **Default shell**: Auto / PowerShell / cmd / Git Bash / Bash / Zsh / Fish selectable, auto-opens a local terminal on startup.

---

## Download

Grab the installer for your platform from [Releases](https://github.com/vcqr/ashell/releases):

| Platform | File |
|---|---|
| macOS (Apple Silicon) | `*.dmg` |
| macOS (Intel) | `*.dmg` |
| Windows x64 | `*.msi` / `*.exe` |
| Windows ARM64 | `*.msi` / `*.exe` |
| Linux x64 | `*.deb` / `*.rpm` / `*.AppImage` |
| Linux ARM64 | `*.deb` / `*.rpm` / `*.AppImage` |

---

## Build from Source

### Prerequisites

- [Node.js](https://nodejs.org/) 18+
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

CI builds and publishes a multi-arch (`linux/amd64` + `linux/arm64`) image to GHCR on every `v*` release tag (or manual workflow dispatch), tagged `{version}`, `{major}.{minor}` and `latest`:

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

> The GHCR package is private by default: `docker login ghcr.io` before pulling, or flip the package visibility to Public on the repo's Packages page.

Open `http://<host>:8090` in a browser and sign in with the access token. Token priority (highest first):

1. `ASHELL_WEB_TOKEN` env var / `--token` argument
2. `web-token` file in the data directory (auto-generated and printed in the log when neither is set; persists across restarts)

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

- **Feature parity**: SSH / local terminals / Telnet / serial / SFTP / host management / port forwarding / AI assistant all work; desktop-only features (tray, global hotkeys, auto-update) are hidden automatically. The browser security model cannot intercept hard-reserved keys like Ctrl/Cmd+W/T/N — leaving the page shows a confirmation instead; use `chrome --app=http://<host>:8090` for a near-native experience.
- **Data & keys**: everything (SQLite, encryption key `secret.key`, AI config) lives in the mounted data directory — backing it up backs up everything. Containers always use the file key (`ASHELL_FORCE_KEY_FILE=1`, baked into the image); running on a host can use the OS keychain, or add `--force-key-file` to force the file key.
- **Security**: single-user model; put the server behind an HTTPS reverse proxy for external access.
- **Caution**: don't run the server and the desktop app at the same time when they share a data directory (SQLite).

---

## Agent API (CLI / MCP)

AShell exposes an interface for AI agents and scripts: list the hosts you are authorized for → open a
session → run a command → disconnect. Access is governed by tokens issued under
*Settings → Data & Security → Agent Access Tokens* (authorized folders including their subtrees, plus a
per-host allowlist). A token can only run commands — never host credentials, files or backups — every
command is audited, and tokens can expire and be revoked.

### Getting ashell-cli

> The desktop installer does not bundle ashell-cli (to avoid shipping the same server stack twice and
> inflating the package size). Get it through the channels below.

- **One-click install from the desktop app**: *Settings → Agent Access Tokens → Command-line tool* → installs to `~/.ashell/bin` (same version as the app)
- **Standalone release archive**: `ashell-cli_<version>_<os>_<arch>.tar.gz` / `.zip` (binary + README + SKILL.md)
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
ashell-cli sessions                       # sessions owned by this token
ashell-cli disconnect <sid>               # close a session explicitly
```

Sessions are **reused by default**: when a live session for the same host exists, the connection is
reused (probed first, rebuilt if dead), so multi-turn commands don't re-handshake SSH every time.
Idle sessions are reaped after 30 minutes, and a token holds at most 16 at once.
`--fresh` forces a new session, `--close` disconnects right after the command (one-shot).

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
credential setup, `exec` vs `terminal-exec`, exit-code and error-handling conventions); the release
archive ships the same file alongside `README.txt`. Copy it to `~/.zcode/skills/ashell-cli/`
(ZCode) or `~/.claude/skills/ashell-cli/` (Claude Code) and the agent picks it up automatically.

### Using the global access token

The global access token is the login password. Handed to the CLI / MCP it is not scope-limited, and it
can also reuse the terminals you already have open in the UI:

```bash
ashell-cli --global-token <token> hosts
export ASHELL_GLOBAL_TOKEN=<token>        # or via environment variable
```

Get it under *Settings → Agent Access Tokens → Global Token → Reveal* (requires the operation password).
The same dialog shows the server address: the desktop app picks a random port and a fresh token on every
start, while the server form keeps both fixed.

- Credential precedence: `--global-token` / `--token` on the command line > `ASHELL_GLOBAL_TOKEN` /
  `ASHELL_TOKEN` > `~/.ashell/cli-token` (agent tokens only). The two command-line flags are mutually
  exclusive. The global token is accepted from arguments only — the CLI never reads it from a file on disk.
- The dangerous-command guard applies to the global token as well and must be lifted per call: pass
  `--allow-dangerous` to the CLI, or `allow_dangerous: true` over MCP. The lift covers that one command only;
  an agent token is governed by its own allow switch and cannot be lifted per request.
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

Replace `ASHELL_TOKEN` with `ASHELL_GLOBAL_TOKEN` to run with the global access token.

**ZCode user-level config** (`~/.zcode/cli/config.json`) must set the protocol version explicitly for
this server — it implements the stateless MCP 2026-07-28 protocol (no `initialize` handshake). ZCode's
`protocolVersion` option accepts `legacy` / `auto` / `2026-07-28`:

```json
"ashell": {
  "command": "ashell-cli",
  "args": ["mcp"],
  "protocolVersion": "2026-07-28",
  "env": { "ASHELL_SERVER": "…", "ASHELL_GLOBAL_TOKEN": "…" }
}
```

Tools: `list_hosts` / `connect` / `exec` / `disconnect` / `list_sessions` / `list_terminal_sessions` / `terminal_exec`.

### Notes

- The target host's SSH host key must already be trusted in the AShell UI (agents have no confirmation step and never auto-trust).
- `exec` uses an exec channel: no TTY, and the shell is not stateful (`cd` / `export` do not persist across calls).
- Dangerous commands (`rm -rf`, shutdown/reboot, raw block-device writes, …) are blocked server-side by default; an agent token can opt out.
- Every command — including blocked ones — is audited under *Agent Access Tokens → Audit*; actions done with the global access token are recorded as “全局令牌”.
- `ashell-cli mcp` is built on rust-mcp-sdk 2.x (MCP 2026-07-28, stateless, no `initialize` handshake); clients that only speak the older handshake get `-32601` and need rust-mcp-sdk 1.x.

---
## License

MIT
