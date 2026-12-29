//! 本地 PTY 终端：复用前端 TerminalView 的 JSON/二进制协议，实现"不连服务器、直接开本机 shell"。
//!
//! 协议（与 handlers::terminal 完全一致）：
//! - 上行 Text JSON：`{kind:"cmd", data}` / `{kind:"resize", cols, rows}` / `{kind:"ping"}`
//! - 下行 首帧 Text JSON：`{kind:"ready", sid}`，之后 Binary 帧为 PTY 输出。
//!
//! 关键平台细节：
//! - Windows ConPTY 启动时会发 `ESC[6n`（DSR-CPR）/`ESC[c`（DA）探测序列。对这些探测
//!   **不做任何代答**（见 read_task 处注释）：实测自带 OpenConsole（conpty.dll
//!   1.24.2607）对写入输入管道的应答序列不做消费，而是闪屏（`ESC[?5h ESC[?5l`）后把
//!   尾部字节当幽灵按键注入子进程（`ESC[1;1R` → 注入 `R`，`ESC[?1;2c` → 注入 `1`/`2c`），
//!   打字途中的注入会把后续输入解析撕碎，正是中文乱码的根源；而完全不应答时
//!   OpenConsole 照常工作（探测是尽力而为的能力协商）。xterm.js 前端会以真实光标
//!   位置应答，那才是唯一该进入输入管道的应答。
//! - `CommandBuilder` 默认不继承父进程环境，必须显式 `cmd.env(k, v)`，否则 PowerShell / bash
//!   常常因为缺少 PATH / SystemRoot 等关键变量直接退出。
//! - macOS/Linux 上必须以登录交互 shell（`-l -i`）启动：GUI app 从 Finder/Dock 拉起时
//!   父进程环境残缺（PATH 缺 homebrew / nvm / cargo bin），只有让 zsh/bash 跑一遍
//!   ~/.zprofile + ~/.zshrc 才能重建出和 iTerm2 / Terminal.app 一致的环境。同时不把
//!   残缺的 PATH 显式 setenv 给子进程，避免覆盖 shell 启动脚本重建的 PATH。
//! - 用户传 `\r\n` 或 `\n` 时统一规一化为 `\r`，匹配 ConPTY / 大多数 \*nix shell 的行尾期望。
//! - Windows 下非 ASCII 输入以 win32-input-mode 键事件序列
//!   （`CSI Vk;Sc;Uc;Kd;Cs;Rc_`）上报，绕开 conhost 对输入字节流的 UTF-8 解析
//!   （多字节字符跨解析块会被换成 U+FFFD 并丢续字节，表现为中文输入变乱码）。
//! - Windows 下若 ConPTY 控制台被子进程整体拆除（典型：opencode `/exit` 时会关闭整个
//!   控制台，连坐宿主 shell），本服务不结束会话，而是在同一 WebSocket 内重启一个新
//!   shell（恢复最近 cwd），前端 tab 保持打开；shell 自身正常退出（exit 信号）仍按关闭处理。

use base64::Engine as _;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};

use crate::service::ssh as ssh_svc;
use crate::util;

/// 识别出的 shell 类别，决定 cwd 上报（OSC 9;9）的注入方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShellKind {
    PowerShell,
    Cmd,
    Bash,
    Zsh,
    Other,
}

/// 进程退出后给 reader 的有界收尾窗口；ConPTY 可能永不 EOF，不能无限等待。
pub(crate) const EXIT_DRAIN_TIMEOUT: Duration = Duration::from_millis(500);

/// 探测系统是否具备 ConPTY 能力：kernel32 是否导出 CreatePseudoConsole
/// （Windows 10 1809 / Server 2019 起才有；三个 ConPTY 符号同版引入，查一个即可）。
/// 必须在 openpty 之前自己先探测：portable-pty 0.9 的 load_conpty 对缺符号
/// 直接 .expect() panic（其 win/psuedocon.rs:48，且先于侧载 conpty.dll 分支），
/// 优雅降级路径（openpty Err 分支）永远走不到，只能防在门外。
/// 结果进程内缓存（系统能力不会运行期变化）。
/// x86_64 上探测为 false 时转 winpty 回退后端（local_pty_winpty）；ARM64 上为 fatal。
#[cfg(windows)]
pub fn conpty_supported() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let module: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
        let handle = GetModuleHandleW(module.as_ptr());
        if handle.is_null() {
            return false;
        }
        GetProcAddress(handle, b"CreatePseudoConsole\0".as_ptr()).is_some()
    })
}

/// 非 Windows 走 Unix openpty（内核原生能力），恒可用
#[cfg(not(windows))]
pub fn conpty_supported() -> bool {
    true
}

/// 本地终端整体可用性（terminal_capable API / 前端置灰信号）：
/// - x86_64 Windows：winpty 回退后端随包分发（winpty.dll 是 exe 的静态导入，
///   缺它 app 本就无法启动），恒可用；
/// - ARM64 Windows：winpty 上游无 arm64 二进制（见 resources/winpty/README.md），
///   只取决于 ConPTY 探测；
/// - 非 Windows：Unix openpty 内核原生能力，恒可用。
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
pub fn local_terminal_supported() -> bool {
    true
}

#[cfg(all(target_os = "windows", not(target_arch = "x86_64")))]
pub fn local_terminal_supported() -> bool {
    conpty_supported()
}

#[cfg(not(windows))]
pub fn local_terminal_supported() -> bool {
    // Unix openpty 为内核原生能力，恒可用；经 conpty_supported() 返回
    conpty_supported()
}

fn kind_of(program: &str) -> ShellKind {
    // 自定义启动命令允许写成 Windows 风格路径（split_command_line 也是平台无关地
    // 解析这类字符串的），而 Unix 下 Path 不把 `\` 当分隔符：先按两种分隔符取末段，
    // 再交给 Path::file_stem 去掉 .exe 之类的扩展名。
    let tail = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = std::path::Path::new(tail)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match name.as_str() {
        "powershell" | "pwsh" => ShellKind::PowerShell,
        "cmd" => ShellKind::Cmd,
        "bash" => ShellKind::Bash,
        "zsh" => ShellKind::Zsh,
        _ => ShellKind::Other,
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum ClientMsg {
    Cmd {
        data: String,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    Ping,
    #[serde(rename = "sudo_fill")]
    SudoFill,
}

#[derive(Debug, Serialize)]
pub(crate) struct ReadyMsg<'a> {
    pub(crate) kind: &'a str,
    pub(crate) sid: &'a str,
}

/// 引号感知的命令行分词：按空白切分，双/单引号包裹的段落保留空白；
/// 反斜杠仅转义引号与反斜杠自身——`"C:\Program Files\Git\bin\bash.exe"`
/// 这类含空格的 Windows 路径无需双写反斜杠。面向设置里自定义启动命令的
/// 常见写法，不追求完整 POSIX / MSVC 引号规则。
fn split_command_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => {
                if in_token {
                    out.push(std::mem::take(&mut cur));
                    in_token = false;
                }
            }
            quote @ ('"' | '\'') => {
                in_token = true;
                while let Some(&n) = chars.peek() {
                    if n == quote {
                        chars.next();
                        break;
                    }
                    if n == '\\' {
                        chars.next();
                        match chars.peek() {
                            Some(&e) if e == quote || e == '\\' => {
                                cur.push(e);
                                chars.next();
                            }
                            _ => cur.push('\\'),
                        }
                    } else {
                        cur.push(n);
                        chars.next();
                    }
                }
            }
            '\\' => {
                in_token = true;
                match chars.peek() {
                    Some(&e) if e == '"' || e == '\'' || e == '\\' => {
                        cur.push(e);
                        chars.next();
                    }
                    _ => cur.push('\\'),
                }
            }
            _ => {
                in_token = true;
                cur.push(c);
            }
        }
    }
    if in_token {
        out.push(cur);
    }
    out
}

/// Windows 命令行引号拼接。winpty-rs 1.0.8 会自行前置 appname，因此普通
/// cmdline 只能包含参数；MSYS 包装的内层命令才需要完整 argv[0]。
#[cfg(any(windows, test))]
pub(crate) fn quote_windows_args(parts: &[std::ffi::OsString]) -> std::ffi::OsString {
    let mut out = std::ffi::OsString::new();
    for (i, p) in parts.iter().enumerate() {
        if i > 0 {
            out.push(" ");
        }
        let s = p.to_string_lossy();
        if s.contains(' ') || s.contains('\t') || s.contains('"') {
            out.push(format!("\"{}\"", s.replace('"', "\\\"")));
        } else {
            out.push(s.into_owned());
        }
    }
    out
}

#[cfg(any(windows, test))]
pub(crate) fn assemble_winpty_spawn(
    program: &std::ffi::OsStr,
    args: &[std::ffi::OsString],
    msys_cmd: Option<&std::ffi::OsStr>,
) -> (std::ffi::OsString, std::ffi::OsString) {
    let mut full = Vec::with_capacity(args.len() + 1);
    full.push(program.to_os_string());
    full.extend(args.iter().cloned());
    let full_cmdline = quote_windows_args(&full);
    match msys_cmd {
        Some(cmd) => (
            cmd.to_os_string(),
            std::ffi::OsString::from(format!("/c \"{}\"", full_cmdline.to_string_lossy())),
        ),
        None => (program.to_os_string(), quote_windows_args(args)),
    }
}

/// 将 winpty 返回的 UTF-8 写入字节数交给 Write::write_all 前校验。若底层
/// 在多字节字符中间报告部分写入，无法通过 OsString API 安全续写，应显式失败。
#[cfg(any(windows, test))]
pub(crate) fn checked_winpty_write_len(text: &str, written: u32) -> std::io::Result<usize> {
    let n = written as usize;
    if n == 0 && !text.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::WriteZero,
            "winpty write returned 0 for non-empty input",
        ));
    }
    if n > text.len() || !text.is_char_boundary(n) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "winpty reported invalid UTF-8 byte count {written} for {} bytes",
                text.len()
            ),
        ));
    }
    Ok(n)
}

/// 解析结果：程序、参数与识别出的 shell 类别（类别用于 cwd 上报注入）。
struct ResolvedParts {
    program: String,
    args: Vec<String>,
    kind: ShellKind,
}

fn parts(program: &str, args: &[&str], kind: ShellKind) -> ResolvedParts {
    ResolvedParts {
        program: program.to_string(),
        args: args.iter().map(|s| s.to_string()).collect(),
        kind,
    }
}

/// 解析 `shell` 候选为程序 + 参数 + 类别。`shell` 形如 `"powershell"` /
/// `"pwsh"` / `"cmd"` / `"bash"` / `"zsh"` / 绝对路径；`None`/空串走平台默认。
fn resolve_parts(shell: Option<&str>) -> ResolvedParts {
    let pick = shell.map(str::trim).filter(|s| !s.is_empty());

    if cfg!(windows) {
        match pick.unwrap_or("auto") {
            "auto" => {
                // Windows 默认偏好 PowerShell；不存在再退回 cmd。
                if which_in_path("powershell.exe").is_some() {
                    parts("powershell.exe", &["-NoLogo"], ShellKind::PowerShell)
                } else {
                    parts("cmd.exe", &[], ShellKind::Cmd)
                }
            }
            "powershell" => parts("powershell.exe", &["-NoLogo"], ShellKind::PowerShell),
            "pwsh" => parts("pwsh.exe", &["-NoLogo"], ShellKind::PowerShell),
            "cmd" => parts("cmd.exe", &[], ShellKind::Cmd),
            "git-bash" | "bash" => {
                // Git Bash 常见路径：机器级安装（Program Files）+ 用户级安装
                // （Git for Windows 安装器可选 per-user，落 %LOCALAPPDATA%\Programs\Git）。
                // 一律优先 usr\bin\bash.exe（真身，Git Bash 快捷方式即用它）：
                // bin\bash.exe 是包装器，实测在 Server 2016 等系统上以子进程
                // 交互形态启动会 exit 126（无法拉起真身），usr\bin 无此问题。
                // 注意：这里不加 -i，由 apply_cwd_reporting
                // 统一追加（--rcfile 必须排在 -i 之前，见其注释）
                let roots = [
                    Some(std::path::PathBuf::from("C:\\Program Files\\Git")),
                    Some(std::path::PathBuf::from("C:\\Program Files (x86)\\Git")),
                    std::env::var_os("LOCALAPPDATA")
                        .map(|lad| std::path::PathBuf::from(lad).join("Programs").join("Git")),
                ];
                for root in roots.into_iter().flatten() {
                    for rel in ["usr\\bin\\bash.exe", "bin\\bash.exe"] {
                        let p = root.join(rel);
                        if p.exists() {
                            return parts(&p.to_string_lossy(), &[], ShellKind::Bash);
                        }
                    }
                }
                parts("bash.exe", &[], ShellKind::Bash)
            }
            "wsl" => parts("wsl.exe", &["--cd", "~"], ShellKind::Other),
            other => {
                // wsl:<发行版>：显式指定发行版启动 WSL。--cd ~ 使其落在 Linux
                // 家目录而非继承 Windows cwd（否则会落在 /mnt/c/...）。
                if let Some(distro) = other.strip_prefix("wsl:") {
                    let distro = distro.trim();
                    if !distro.is_empty() && !distro.starts_with('-') {
                        return parts("wsl.exe", &["-d", distro, "--cd", "~"], ShellKind::Other);
                    }
                }
                parts(other, &[], kind_of(other))
            }
        }
    } else {
        // macOS/Linux：必须以登录交互 shell 启动（`-l -i`），否则 ~/.zprofile / ~/.zshrc
        // / ~/.bash_profile 不会被执行，PATH 里用户自定义的部分（homebrew、nvm、pyenv、
        // cargo bin 等）全丢。GUI app（Tauri）从 Finder/Dock 拉起时父进程环境本身就残缺，
        // 只有让 shell 跑一遍启动脚本才能重建出和 iTerm2 / Terminal.app 一致的环境。
        // 依候选顺序返回第一个真实存在的 shell；全部缺失时退回 /bin/sh
        // （alpine 等 minimal 环境只有 busybox ash，避免硬编码路径导致 spawn 失败）
        let first_existing = |paths: &[&str]| -> String {
            paths
                .iter()
                .find(|p| std::path::Path::new(p).exists())
                .map(|p| p.to_string())
                .unwrap_or_else(|| "/bin/sh".into())
        };

        match pick.unwrap_or("auto") {
            "auto" => {
                // SHELL 指向的 shell 不存在时（容器/无头环境常见）走候选链
                let shell_env = std::env::var("SHELL")
                    .ok()
                    .filter(|s| std::path::Path::new(s).exists());
                let s = shell_env.unwrap_or_else(|| {
                    first_existing(&["/bin/bash", "/bin/zsh", "/usr/bin/fish", "/bin/sh"])
                });
                parts(&s, &["-l", "-i"], kind_of(&s))
            }
            "bash" => parts(
                &first_existing(&["/bin/bash", "/usr/bin/bash"]),
                &["-l", "-i"],
                ShellKind::Bash,
            ),
            "zsh" => parts(
                &first_existing(&["/bin/zsh", "/usr/bin/zsh"]),
                &["-l", "-i"],
                ShellKind::Zsh,
            ),
            "sh" => {
                // sh 没有 -l/-i 的稳定语义，直接起裸 sh
                parts("/bin/sh", &[], ShellKind::Other)
            }
            "fish" => parts(
                &first_existing(&["/usr/bin/fish", "/bin/fish"]),
                &["-l", "-i"],
                ShellKind::Other,
            ),
            other => {
                if std::path::Path::new(other).exists() {
                    parts(other, &["-l", "-i"], kind_of(other))
                } else {
                    log::warn!("shell {other} 不存在，回退系统默认候选");
                    let s = first_existing(&["/bin/bash", "/bin/zsh", "/bin/sh"]);
                    parts(&s, &["-l", "-i"], kind_of(&s))
                }
            }
        }
    }
}

/// `shell` 候选 + 可选的整条命令行覆盖 → 实际启动命令与 shell 类别。
/// 覆盖非空时整条生效：引号感知分词（见 `split_command_line`），首段为
/// 程序、其余为参数；shell 类别仍按程序名识别，cwd 上报注入继续生效。
/// 覆盖为空/纯空白时按 shell 候选默认解析（`resolve_parts`）。
pub(crate) fn resolve_command(
    shell: Option<&str>,
    command_override: Option<&str>,
) -> (CommandBuilder, ShellKind) {
    if let Some(line) = command_override.map(str::trim).filter(|s| !s.is_empty()) {
        let mut parts = split_command_line(line);
        if !parts.is_empty() {
            let program = parts.remove(0);
            let kind = kind_of(&program);
            let mut c = CommandBuilder::new(program);
            for a in parts {
                c.arg(a);
            }
            return (c, kind);
        }
        // 分词结果为空 → 落回默认解析
    }
    let p = resolve_parts(shell);
    let mut c = CommandBuilder::new(p.program);
    for a in p.args {
        c.arg(a);
    }
    (c, p.kind)
}

/// 预览 shell 候选对应的完整启动命令（程序 + 参数；含空白的段落加双引号）。
/// 只拼基础命令，不含 apply_cwd_reporting 追加的 cwd 上报注入参数。
pub fn format_shell_preview(shell: Option<&str>) -> String {
    let p = resolve_parts(shell);
    let quote = |s: &str| {
        if s.chars().any(|c| c.is_whitespace()) {
            format!("\"{}\"", s.replace('"', "\\\""))
        } else {
            s.to_string()
        }
    };
    let mut items = vec![quote(&p.program)];
    items.extend(p.args.iter().map(|a| quote(a)));
    items.join(" ")
}

/// 解析 `wsl.exe -l -q` 输出。WSL 经典行为是管道重定向时输出 UTF-16LE
/// （带或不带 BOM，夹杂 `\r` 与尾部 `\0`），部分新版本也可能直接输出 UTF-8；
/// 按 BOM / NUL 字节启发式识别编码。过滤空行与 Docker Desktop 内部发行版
/// （docker-desktop / docker-desktop-data 是后端组件而非用户交互 shell），保序去重。
/// 非 Windows 仅单测调用（生产路径 list_wsl_distros 直接返回空），故局部放行 dead_code。
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_wsl_distros_output(raw: &[u8]) -> Vec<String> {
    let text: String = if raw.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if raw.starts_with(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8_lossy(&raw[3..]).into_owned()
    } else if raw.iter().take(128).any(|&b| b == 0) {
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };

    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let cleaned = line.replace('\0', "");
        let name = cleaned.trim();
        if name.is_empty() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if lower == "docker-desktop" || lower == "docker-desktop-data" {
            continue;
        }
        if !out.iter().any(|existing| existing == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// 扫描本机已安装的 WSL 发行版名称（仅 Windows 执行 `wsl.exe -l -q`，其余平台恒为空）。
/// 未安装 WSL（System32 的 wsl.exe 占位 stub 非零退出）、超时或执行失败时返回空列表。
pub async fn list_wsl_distros() -> Vec<String> {
    #[cfg(not(windows))]
    {
        Vec::new()
    }
    #[cfg(windows)]
    {
        use std::process::Stdio;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let exe = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .map(|root| root.join("System32").join("wsl.exe"))
            .filter(|p| p.is_file())
            .map(|p| p.into_os_string())
            .unwrap_or_else(|| "wsl.exe".into());

        let mut cmd = tokio::process::Command::new(exe);
        cmd.args(["-l", "-q"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .creation_flags(CREATE_NO_WINDOW);

        let res = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await;
        match res {
            Ok(Ok(out)) if out.status.success() => parse_wsl_distros_output(&out.stdout),
            Ok(Ok(out)) => {
                log::debug!("wsl.exe -l -q 非零退出: {:?}", out.status.code());
                Vec::new()
            }
            Ok(Err(e)) => {
                log::debug!("wsl.exe -l -q 启动失败: {e}");
                Vec::new()
            }
            Err(_) => {
                log::warn!("wsl.exe -l -q 扫描超时（5s）");
                Vec::new()
            }
        }
    }
}

/// 极简 PATH 查找：用于 Windows auto 路径下判断 powershell.exe 是否存在；
/// winpty 会话侧也用它把裸程序名解析成绝对路径（CreateProcess 的
/// lpApplicationName 不走 PATH 搜索）。
pub(crate) fn which_in_path(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/* ---------- cwd 上报注入（OSC 9;9，ConEmu 风格） ----------
 *
 * 本地终端要驱动右侧"本地文件"抽屉做目录跟随，shell 需要在每次出提示符时
 * 把当前目录报给终端模拟器。选 OSC 9;9（纯转义序列，不改变可见提示符；
 * Windows Terminal / VS Code 同款机制，ConPTY 会原样透传给读取端）。
 * PowerShell 的 Set-Location 不同步进程 cwd，轮询进程行不通，只能走提示符注入。
 * 各 shell 的注入载体：
 * - PowerShell：-EncodedCommand 包一层 prompt 函数（profile 加载后执行，
 *   包住用户已有 prompt；-NoExit 保证注入后仍进入交互模式）
 * - cmd：PROMPT 环境变量（每次显示提示符都会重新展开，$P 即当前目录）
 * - bash：PROMPT_COMMAND 环境变量（rc 文件若重新赋值则失效，优雅降级）
 * - zsh：无环境变量钩子，用 ZDOTDIR 指向垫片目录（逐文件 source 原配置后
 *   挂 precmd 钩子；用户已自定义 ZDOTDIR 时不注入，避免破坏其配置）
 * 注入失败/被覆盖的后果只是"目录不跟随"，文件浏览器本身不受影响。
 */

const PS_CWD_SNIPPET: &str = r#"$global:__ashellOrigPrompt = $function:prompt
if ($null -eq $global:__ashellOrigPrompt) { $global:__ashellOrigPrompt = { "PS " } }
function global:prompt {
  $d = $executionContext.SessionState.Path.CurrentLocation.ProviderPath
  $o = & $global:__ashellOrigPrompt
  "$([char]27)]9;9;$d$([char]7)$o"
}
"#;

/// PowerShell 要求 -EncodedCommand 为 UTF-16LE 的 base64。
fn ps_encoded_command() -> String {
    let bytes: Vec<u8> = PS_CWD_SNIPPET
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// zsh 垫片目录：内容为静态脚本，进程生命周期内只需生成一次。
fn zsh_shim_dir() -> &'static Option<std::path::PathBuf> {
    static SHIM: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    SHIM.get_or_init(|| {
        let dir = std::env::temp_dir().join("ashell-zsh-shim");
        if std::fs::create_dir_all(&dir).is_err() {
            return None;
        }
        // 登录 shell 会依次读 ZDOTDIR 下的 .zshenv/.zprofile/.zshrc/.zlogin；
        // 垫片逐个 source 家目录的原文件，保证用户启动脚本链不缺
        let source_home = |name: &str| {
            format!(
                "[[ -f \"$HOME/{name}\" ]] && source \"$HOME/{name}\"\n"
            )
        };
        let files: [(&str, String); 4] = [
            (".zshenv", source_home(".zshenv")),
            (".zprofile", source_home(".zprofile")),
            (
                ".zshrc",
                format!(
                    "{}ashell_report_cwd() {{ printf '\\033]9;9;%s\\007' \"$PWD\" }}\nprecmd_functions+=(ashell_report_cwd)\n",
                    source_home(".zshrc")
                ),
            ),
            (".zlogin", source_home(".zlogin")),
        ];
        for (name, body) in files {
            if std::fs::write(dir.join(name), body).is_err() {
                return None;
            }
        }
        Some(dir)
    })
}

/// Windows git-bash 的 rcfile：等价复刻非登录交互 shell 的启动脚本链
/// （/etc/bash.bashrc + ~/.bashrc），再挂上报钩子。
/// 不走 PROMPT_COMMAND 环境变量：git-bash 的 /etc/profile.d/git-prompt.sh
/// 会覆盖它；且 $PWD 是 MSYS 风格（/c/...），须用 cygpath 转成 Windows 路径。
fn bash_rcfile() -> &'static Option<std::path::PathBuf> {
    static RC: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    RC.get_or_init(|| {
        let dir = std::env::temp_dir().join("ashell-bash-rc");
        if std::fs::create_dir_all(&dir).is_err() {
            return None;
        }
        let rc = dir.join("ashell-rcfile");
        let body = concat!(
            // 补齐登录环境：本 shell 以非登录交互形态启动（--rcfile -i），登录链
            // /etc/profile（含 profile.d 的 lang.sh 与 /etc/msystem 的 MSYSTEM_*
            // 等）从未执行，LANG 等字符集变量缺失，与 mintty / Windows Terminal
            // 的 --login 启动环境不一致。先补 source 再走常规链，保证后续
            // git-prompt.sh 设置的 PROMPT_COMMAND 仍能被下面的钩子前插保留。
            "[[ -f /etc/profile ]] && . /etc/profile\n",
            "[[ -f /etc/bash.bashrc ]] && . /etc/bash.bashrc\n",
            "[[ -f ~/.bashrc ]] && . ~/.bashrc\n",
            "__ashell_report_cwd() { printf '\\033]9;9;%s\\007' \"$(cygpath -w \"$PWD\" 2>/dev/null || printf '%s' \"$PWD\")\"; }\n",
            // 前插我们的钩子并保留 rc 链里已设置的 PROMPT_COMMAND（含数组形式）
            "PROMPT_COMMAND=\"__ashell_report_cwd${PROMPT_COMMAND:+;$PROMPT_COMMAND}\"\n",
        );
        if std::fs::write(&rc, body).is_err() {
            return None;
        }
        Some(rc)
    })
}

pub(crate) fn apply_cwd_reporting(cmd: &mut CommandBuilder, kind: ShellKind) {
    match kind {
        ShellKind::PowerShell => {
            if cfg!(windows) {
                cmd.arg("-NoExit");
                cmd.arg("-EncodedCommand");
                cmd.arg(ps_encoded_command());
            }
        }
        ShellKind::Cmd => {
            if cfg!(windows) {
                // $E]9;9;$P$E\ = ESC ] 9;9;<当前目录> ESC \（ST 结尾）；
                // 尾部 $P$G 保持 cmd 默认可见提示符不变
                cmd.env("PROMPT", "$E]9;9;$P$E\\$P$G");
            }
        }
        ShellKind::Bash => {
            if cfg!(windows) {
                // --rcfile 只对非登录交互 shell 生效，git-bash（bash.exe -i）正是该形态；
                // MSYS bash 接受正斜杠的 Windows 路径。
                // 参数顺序必须是 --rcfile 在前、-i 在后：cygwin bash 5.3（Git for
                // Windows 当前版本）在 `-i --rcfile X` 的顺序下解析失败，直接
                // 打印用法退出（终端闪退）。
                if let Some(rc) = bash_rcfile() {
                    cmd.arg("--rcfile");
                    cmd.arg(rc.to_string_lossy().replace('\\', "/"));
                }
                cmd.arg("-i");
            } else {
                cmd.env("PROMPT_COMMAND", r#"printf '\033]9;9;%s\007' "$PWD""#);
            }
        }
        ShellKind::Zsh => {
            if std::env::var_os("ZDOTDIR").is_none() {
                if let Some(dir) = zsh_shim_dir() {
                    cmd.env("ZDOTDIR", dir);
                }
            }
        }
        ShellKind::Other => {}
    }
}

/// 会话内初始 cwd 的优先级：重启代回到上一代 shell 经 OSC 9;9 上报的最近目录；
/// 其次自定义启动项指定的初始目录；最后落家目录。三级路径都要求当前仍是目录，
/// 上报后被删除或替换为普通文件时继续降级，避免 respawn 直接 spawn 失败。
/// ConPTY（local_pty::handle）与 winpty（local_pty_winpty::handle_winpty）
/// 两条会话循环共用。
pub(crate) fn resolve_session_cwd(
    last_cwd: &Arc<Mutex<Option<String>>>,
    initial_cwd: Option<&str>,
) -> Option<std::path::PathBuf> {
    last_cwd
        .lock()
        .unwrap()
        .clone()
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| {
            initial_cwd
                .map(std::path::PathBuf::from)
                .filter(|p| p.is_dir())
        })
        .or_else(|| {
            std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(std::path::PathBuf::from)
                .ok()
                .filter(|p| p.is_dir())
        })
}

pub(crate) fn inherit_env(cmd: &mut CommandBuilder) {
    for (k, v) in std::env::vars() {
        // macOS/Linux 下不传 PATH：GUI app（从 Finder/Dock 拉起）的 PATH 通常只有
        // /usr/bin:/bin:/usr/sbin:/sbin，缺 homebrew / nvm / cargo bin。把残缺 PATH
        // 显式 setenv 给子进程，会覆盖登录 shell 从 ~/.zprofile / ~/.zshrc 里重建的
        // PATH（zsh 里 `export PATH=...` 实际是 append/重写，但 setenv 在 execve 时
        // 已经定值，shell 启动脚本能否覆盖取决于写法）。最稳是让登录 shell 自己重建。
        if cfg!(not(windows)) && k == "PATH" {
            continue;
        }
        cmd.env(k, v);
    }
    // 让 \*nix 端 ncurses/colors 行为合理
    if cfg!(not(windows)) {
        cmd.env("TERM", "xterm-256color");
    }
}

/// 在字节流中捕获 OSC 9;9 cwd 上报（BEL 或 ST 结尾），跨 chunk 保留未完结的尾部。
pub(crate) fn scan_cwd_osc(buf: &mut Vec<u8>, out: &Arc<Mutex<Option<String>>>) {
    const HEAD: &[u8] = b"\x1b]9;9;";
    let mut cursor = 0usize;
    loop {
        let Some(relative_start) = buf[cursor..].windows(HEAD.len()).position(|w| w == HEAD) else {
            // 无完整头部：仅保留末尾可能跨 chunk 的头部前缀。一次 compact，
            // 避免每条 OSC 都从 Vec 头部 drain 造成平方级移动。
            let keep = HEAD.len() - 1;
            if buf.len() > keep {
                buf.drain(..buf.len() - keep);
            }
            return;
        };
        let start = cursor + relative_start;
        let rest_start = start + HEAD.len();
        let rest = &buf[rest_start..];
        let bel = rest.iter().position(|&b| b == 0x07).map(|p| (p, 1));
        let st = rest.windows(2).position(|w| w == b"\x1b\\").map(|p| (p, 2));
        let terminator = match (bel, st) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (found, None) | (None, found) => found,
        };
        match terminator {
            Some((p, len)) => {
                if let Ok(s) = std::str::from_utf8(&rest[..p]) {
                    *out.lock().unwrap() = Some(s.to_string());
                }
                cursor = rest_start + p + len;
                if cursor == buf.len() {
                    buf.clear();
                    return;
                }
            }
            None => {
                // 未完结：丢弃已处理前缀，保留下一块需要续接的 OSC。
                buf.drain(..start);
                if buf.len() > 4096 {
                    buf.clear();
                }
                return;
            }
        }
    }
}

/// 向 PTY 写输入并 flush；返回 true 表示写入失败（调用方应退出主循环）。
/// debug 日志输出实际写入字节的前 96 字节十六进制：排查 conhost 输入解析
/// 类问题时用于区分「前端发了什么」与「真正进入 PTY 管道的字节」。
/// hex 按需构造——这是每次按键都走的热路径，日志关闭时不应白白分配。
pub(crate) fn write_input(writer: &mut dyn std::io::Write, data: &[u8], ctx: &str) -> bool {
    if log::log_enabled!(log::Level::Debug) {
        const HEX_DUMP_CAP: usize = 96;
        let head = &data[..data.len().min(HEX_DUMP_CAP)];
        let hex: String = head.iter().map(|b| format!("{b:02x}")).collect();
        log::debug!(
            "local_pty: PTY 写入 ctx={ctx} len={} hex={}{}",
            data.len(),
            hex,
            if data.len() > HEX_DUMP_CAP { "…" } else { "" }
        );
    }
    if let Err(e) = writer.write_all(data) {
        log::warn!("local_pty: pty 写入失败 ctx={ctx}: {e}");
        return true;
    }
    let _ = writer.flush();
    false
}

/// Windows ConPTY 的 win32-input-mode（GH#4999）：客户端用
/// `CSI Vk;Sc;Uc;Kd;Cs;Rc_` 序列上报按键事件，conhost 将其无损还原为
/// KEY_EVENT（UnicodeChar 精确），绕开它对输入字节流的 UTF-8 解析——
/// 多字节字符跨解析块边界时，conhost 会把前几个字节替换成 U+FFFD、续字节
/// 落单透传，表现为中文输入变方块加 \NNN 转义（Git Bash 报错
/// `$'□□\213□□\225'` 即此形态）。序列格式与 conhost 解析端
/// InputStateMachineEngine::_GenerateWin32Key / WT 编码端逐参数核对过。
///
/// 注意：不发送规范里的启用序列 `CSI ?9001h`。实测 conhost（Win11 24H2）
/// 的输入引擎没有 DECSET-9001 分支：`?9001h` 会被按普通按键回退下发，
/// readline 吞掉 `ESC [ ?` 后把 "9001h" 当文本插进命令行；而 `CSI ..._`
/// 序列的解析不受该模式门控（同机实测 + conhost 主线源码确认），无需启用。
///
/// 纯 ASCII（含 xterm 发出的方向键/控制序列）原样透传以维持既有行为；
/// 仅 Windows 本地 PTY 且包含非 ASCII 字符时才需要键事件编码。
fn needs_win32_input_encoding(s: &str) -> bool {
    cfg!(windows) && !s.is_ascii()
}

/// 将输入文本按 win32-input-mode 编码：ASCII 字节原样保留；非 ASCII 字符
/// 逐个编码为按下键事件 `CSI 0;0;Uc;1;0;1_`——Vk/Sc 置 0（IME 提交的文本
/// 无真实按键，解析端 value_or 默认即 0）、Kd=1 按下、Cs=0 无修饰键、
/// Rc=1。Uc 为 UTF-16 码元十进制值：conhost 侧 UnicodeChar 是 16 位
/// wchar_t，代理对字符每码元各发一条，BMP 字符（含全部 CJK）单码元直达。
fn encode_win32_input(data: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    for ch in data.chars() {
        if (ch as u32) < 0x80 {
            out.push(ch as u8);
        } else {
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                out.extend_from_slice(format!("\x1b[0;0;{unit};1;0;1_").as_bytes());
            }
        }
    }
    out
}

/// 规一化行尾、按需 win32-input-mode 编码后写入 PTY；
/// 返回 true 表示写入失败（调用方应退出主循环）。
pub(crate) fn write_text_input(writer: &mut dyn std::io::Write, data: &str, ctx: &str) -> bool {
    let normalized = data.replace("\r\n", "\r").replace('\n', "\r");
    // debug 记录原始输入（RUST_LOG=debug 可见）：排查输入侧插入/丢失类问题时
    // 用于区分「前端发了什么」与「shell 收到什么」，{:?} 让空格与转义一目了然
    log::debug!("local_pty: 文本输入 ctx={ctx} data={normalized:?}");
    let bytes = if needs_win32_input_encoding(&normalized) {
        encode_win32_input(&normalized)
    } else {
        normalized.into_bytes()
    };
    write_input(writer, &bytes, ctx)
}

/// 同步 PTY 写入的 async 包装。主循环逐次 await，互斥 writer 保证跨来源顺序。
pub(crate) async fn write_text_input_async<W>(writer: &Arc<Mutex<W>>, data: &str, ctx: &str) -> bool
where
    W: std::io::Write + Send + 'static,
{
    let writer = Arc::clone(writer);
    let data = data.to_string();
    let ctx = ctx.to_string();
    tokio::task::spawn_blocking(move || {
        let mut writer = writer.lock().unwrap_or_else(|e| e.into_inner());
        write_text_input(&mut *writer, &data, &ctx)
    })
    .await
    .unwrap_or(true)
}

pub(crate) async fn write_input_async<W>(writer: &Arc<Mutex<W>>, data: &[u8], ctx: &str) -> bool
where
    W: std::io::Write + Send + 'static,
{
    let writer = Arc::clone(writer);
    let data = data.to_vec();
    let ctx = ctx.to_string();
    tokio::task::spawn_blocking(move || {
        let mut writer = writer.lock().unwrap_or_else(|e| e.into_inner());
        write_input(&mut *writer, &data, &ctx)
    })
    .await
    .unwrap_or(true)
}

/// 本地 PTY 共用的输出转发；false 表示 WebSocket 已断开。
pub(crate) async fn forward_pty_output(
    ws_tx: &mut SplitSink<WebSocket, Message>,
    output_tx: &broadcast::Sender<String>,
    utf8_tail: &mut Vec<u8>,
    chunk: Vec<u8>,
) -> bool {
    if output_tx.receiver_count() > 0 {
        let _ = output_tx.send(util::utf8_safe(utf8_tail, &chunk));
    }
    ws_tx.send(Message::Binary(chunk.into())).await.is_ok()
}

pub async fn handle(
    socket: WebSocket,
    sid: String,
    shell: Option<String>,
    shell_command: Option<String>,
    initial_cwd: Option<String>,
) {
    log::info!("local_pty: connected sid={sid} shell={shell:?} shell_command={shell_command:?}");
    let owner = ssh_svc::new_session_owner();

    // 无 ConPTY 的系统（Win10 1809 前 / Server 2016 / Wine）：portable-pty 会在
    // openpty 里 panic（load_conpty 对缺符号直接 .expect()），必须挡在门外。
    // - x86_64：转 winpty 回退会话（resources/winpty/README.md），本函数不再继续；
    // - ARM64：winpty 上游无 arm64 二进制，维持 fatal 拒绝（文案由前端按 code 走 i18n）。
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    if !conpty_supported() {
        log::info!("local_pty: 系统缺少 ConPTY 支持，转 winpty 回退后端 sid={sid}");
        return crate::service::local_pty_winpty::handle_winpty(
            socket,
            sid,
            owner,
            shell,
            shell_command,
            initial_cwd,
        )
        .await;
    }
    #[cfg(all(target_os = "windows", not(target_arch = "x86_64")))]
    if !conpty_supported() {
        log::error!(
            "local_pty: 系统缺少 ConPTY 支持（需 Windows 10 1809+ / Server 2019+），拒绝会话 sid={sid}"
        );
        let (mut ws_tx, _ws_rx) = socket.split();
        let fatal = serde_json::json!({
            "kind": "fatal",
            "message": "ConPTY is not available on this system (Windows 10 1809+ / Server 2019+ required)",
            "code": "conpty_unsupported",
        });
        let _ = ws_tx.send(Message::Text(fatal.to_string().into())).await;
        let _ = ws_tx.close().await;
        return;
    }

    let (mut ws_tx, mut ws_rx) = socket.split();

    // 终端命令注入 / 输出广播通道（与 SSH 路径一致，供 POST /api/ssh/send/{sid} 使用，
    // 让 AI sidecar 也能对本地 PTY 会话执行命令并取回输出）。
    // 通道跨 shell 代际复用：控制台被子进程拆除触发重启时，外部订阅不中断。
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<String>();
    let (output_tx, _) = broadcast::channel::<String>(64);
    ssh_svc::set_terminal_channels(
        &sid,
        cmd_tx,
        output_tx.clone(),
        owner,
        ssh_svc::TerminalMeta {
            kind: "local",
            host_id: None,
        },
    )
    .await;

    // 跨代际状态：前端最后一次 resize 的尺寸 / shell 经 OSC 9;9 上报的最新 cwd
    let mut last_size = PtySize {
        rows: 24,
        cols: 100,
        pixel_width: 0,
        pixel_height: 0,
    };
    let last_cwd: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    // 代际编号；连续多次"刚 spawn 就 EOF"视为环境异常，放弃重启（防止病态循环）
    let mut gen: u32 = 0;
    let mut fast_fails: u32 = 0;

    'session: loop {
        gen += 1;
        let gen_started = Instant::now();

        // 1) 开 PTY（沿用会话内最后一次 resize 的尺寸）
        let pty_system = native_pty_system();
        let pair = match pty_system.openpty(last_size) {
            Ok(p) => p,
            Err(e) => {
                log::error!("local_pty openpty: {e}");
                let _ = ws_tx
                    .send(Message::Text(
                        format!("\x1b[31m[ashell] openpty failed: {e}\x1b[0m").into(),
                    ))
                    .await;
                break 'session;
            }
        };

        // 2) 拼命令
        let (mut cmd, shell_kind) = resolve_command(shell.as_deref(), shell_command.as_deref());
        inherit_env(&mut cmd);
        apply_cwd_reporting(&mut cmd, shell_kind);
        // 重启代优先回到上一代 shell 的工作目录；其次用自定义启动项指定的
        // 初始目录（须真实存在的目录），都没有再落家目录
        if let Some(cwd) = resolve_session_cwd(&last_cwd, initial_cwd.as_deref()) {
            cmd.cwd(cwd);
        }

        let mut child = match pair.slave.spawn_command(cmd) {
            Ok(c) => c,
            Err(e) => {
                log::error!("local_pty spawn: {e}");
                let _ = ws_tx
                    .send(Message::Text(
                        format!("\x1b[31m[ashell] spawn shell failed: {e}\x1b[0m").into(),
                    ))
                    .await;
                break 'session;
            }
        };
        log::info!(
            "local_pty spawned gen={gen} pid={:?} sid={sid}",
            child.process_id()
        );

        // 释放 slave，让 child 独占（Unix 下 master 才能在 child 退出时收到 EOF）
        drop(pair.slave);

        let master = pair.master;

        // 3) 通告 sid（仅首代；重启代前端连接保持不变）
        if gen == 1 {
            let ready = serde_json::to_string(&ReadyMsg {
                kind: "ready",
                sid: &sid,
            })
            .unwrap_or_else(|_| "{\"kind\":\"ready\",\"sid\":\"\"}".to_string());
            let _ = ws_tx.send(Message::Text(ready.into())).await;
        }

        // 4) reader / writer
        let mut reader = match master.try_clone_reader() {
            Ok(r) => r,
            Err(e) => {
                log::error!("local_pty try_clone_reader: {e}");
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = child.kill();
                    child.wait()
                })
                .await;
                break 'session;
            }
        };
        let writer = match master.take_writer() {
            Ok(w) => w,
            Err(e) => {
                log::error!("local_pty take_writer: {e}");
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = child.kill();
                    child.wait()
                })
                .await;
                break 'session;
            }
        };

        let writer = Arc::new(Mutex::new(writer));

        let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(64);

        // Windows ConPTY 下 shell 退出后 reader.read() 不会返回 EOF，
        // 需要单独监听子进程退出信号来驱动主循环 break。
        let (exit_tx, mut exit_rx) = mpsc::channel::<()>(1);
        #[cfg(windows)]
        {
            if let Some(pid) = child.process_id() {
                tokio::task::spawn_blocking(move || {
                    use windows_sys::Win32::Foundation::CloseHandle;
                    use windows_sys::Win32::System::Threading::{
                        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
                    };
                    unsafe {
                        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
                        if !handle.is_null() {
                            WaitForSingleObject(handle, 0xFFFFFFFF);
                            CloseHandle(handle);
                            log::info!("local_pty: wait 线程观察到 shell 进程退出 pid={pid}");
                        } else {
                            log::warn!(
                                "local_pty: wait 线程 OpenProcess(pid={pid}) 失败，退出状态未知"
                            );
                            return;
                        }
                    }
                    let _ = exit_tx.blocking_send(());
                });
            } else {
                let _ = exit_tx;
            }
        }
        #[cfg(not(windows))]
        {
            let _ = exit_tx;
        }

        // 阻塞读线程：捕获 OSC 9;9 cwd 上报，供重启代恢复工作目录。
        // 注意：不要在这里对输出流里的 DSR/DA 查询合成应答写回输入管道——
        // 自带 OpenConsole 不消费应答序列，而是把尾部字节当幽灵按键注入子进程
        // （`\e[1;1R` → 注入 `R`），打字途中注入会撕裂后续输入（中文乱码根源）；
        // 且实测 OpenConsole 探测无人应答也照常工作，xterm.js 会以真实光标位置应答。
        let cwd_sink = last_cwd.clone();
        let read_task = tokio::task::spawn_blocking(move || {
            // 16KB 读缓冲：洪水输出（cat 大文件等）下减少 chunk 数与通道发送次数
            let mut buf = [0u8; 16384];
            let mut osc_carry: Vec<u8> = Vec::new();
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => {
                        log::info!("local_pty: master 读取返回 0（PTY EOF）");
                        break;
                    }
                    Ok(n) => {
                        let chunk = &buf[..n];

                        osc_carry.extend_from_slice(chunk);
                        scan_cwd_osc(&mut osc_carry, &cwd_sink);

                        if out_tx.blocking_send(chunk.to_vec()).is_err() {
                            // 主循环已退出、通道被 drop，正常收尾，不代表 PTY 异常
                            log::info!("local_pty: 输出通道已关闭，读线程退出 sid 侧主循环先结束");
                            break;
                        }
                    }
                    Err(e) => {
                        log::warn!("local_pty: master 读取错误: {e}");
                        break;
                    }
                }
            }
        });

        // 主事件循环。
        // console_torndown：Windows 下 ConPTY 控制台被子进程整体拆除（如 opencode /exit），
        // master 读端 EOF 但 shell 通常还活着 → 不结束会话而是重启 shell；Unix 上 EOF
        // 本就是 shell 正常退出的信号，不能这么处理（标记恒为 false）。
        #[allow(unused_mut)]
        let mut console_torndown = false;
        let mut shell_exited = false;
        let exit_drain = tokio::time::sleep(EXIT_DRAIN_TIMEOUT);
        tokio::pin!(exit_drain);
        let mut child_exit_poll = tokio::time::interval(Duration::from_millis(250));
        // 广播（AI 收集副本）的 UTF-8 尾缓冲：多字节字符跨块时扣留待续
        let mut utf8_tail: Vec<u8> = Vec::new();
        loop {
            tokio::select! {
                // 子进程退出只停止输入；继续读到 EOF 或有界 drain 超时，保留尾输出。
                Some(()) = exit_rx.recv(), if !shell_exited => {
                    shell_exited = true;
                    exit_drain.as_mut().reset(tokio::time::Instant::now() + EXIT_DRAIN_TIMEOUT);
                    log::info!(
                        "local_pty: shell 子进程退出，开始输出收尾 pid={:?} sid={sid}",
                        child.process_id()
                    );
                }
                // 直接子进程轮询是所有平台的兜底：Unix 后代可能继续持有
                // slave PTY；Windows 的 OpenProcess 失败时也不能误报退出。
                _ = child_exit_poll.tick(), if !shell_exited => {
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            log::info!("local_pty: 轮询确认 shell 已退出 status={status:?} sid={sid}");
                            shell_exited = true;
                            exit_drain.as_mut().reset(
                                tokio::time::Instant::now() + EXIT_DRAIN_TIMEOUT,
                            );
                        }
                        Ok(None) => {}
                        Err(e) => log::warn!("local_pty: try_wait 失败 sid={sid}: {e}"),
                    }
                }
                chunk = out_rx.recv() => {
                    match chunk {
                        Some(chunk) => {
                            if !forward_pty_output(&mut ws_tx, &output_tx, &mut utf8_tail, chunk).await {
                                log::info!("[break] ws 发送输出失败（前端已断开） sid={sid}");
                                break;
                            }
                        }
                        None => {
                            #[cfg(windows)]
                            {
                                console_torndown = !shell_exited;
                                log::info!(
                                    "local_pty: [break] PTY EOF sid={sid} shell_exited={shell_exited}"
                                );
                            }
                            #[cfg(not(windows))]
                            {
                                log::info!("local_pty: [break] PTY EOF（shell 退出） sid={sid}");
                            }
                            break;
                        }
                    }
                }
                _ = &mut exit_drain, if shell_exited => {
                    log::info!("local_pty: 退出输出 drain 到达上限 sid={sid}");
                    break;
                }
                // 外部命令注入（POST /api/ssh/send/{sid}）：与 ws 输入同样规一化行尾
                Some(data) = cmd_rx.recv(), if !shell_exited => {
                    if write_text_input_async(&writer, &data, "external cmd").await {
                        log::info!("local_pty: [break] 外部命令注入写入失败 sid={sid}");
                        break;
                    }
                }
                msg = ws_rx.next(), if !shell_exited => {
                    let Some(msg) = msg else {
                        log::info!("local_pty: [break] ws 流结束（前端断开，无 Close 帧） sid={sid}");
                        break;
                    };
                    match msg {
                        Ok(Message::Text(text)) => {
                            let s = text.as_str();
                            if s.starts_with('{') && s.ends_with('}') {
                                match serde_json::from_str::<ClientMsg>(s) {
                                    Ok(ClientMsg::Cmd { data }) => {
                                        if write_text_input_async(&writer, &data, "ws cmd").await {
                                            log::info!("local_pty: [break] ws cmd 写入失败 sid={sid}");
                                            break;
                                        }
                                    }
                                    Ok(ClientMsg::Resize { cols, rows }) => {
                                        log::info!(
                                            "local_pty: resize sid={sid} cols={cols} rows={rows}"
                                        );
                                        last_size = PtySize {
                                            rows,
                                            cols,
                                            pixel_width: 0,
                                            pixel_height: 0,
                                        };
                                        if let Err(e) = master.resize(last_size) {
                                            log::warn!(
                                                "local_pty: resize failed sid={sid}: {e}"
                                            );
                                        }
                                    }
                                    Ok(ClientMsg::Ping) => {
                                        let _ = ws_tx.send(Message::Text(
                                            "{\"kind\":\"pong\"}".to_string().into(),
                                        )).await;
                                    }
                                    Ok(ClientMsg::SudoFill) => {
                                        // 本地终端无 sudo 密码可用，忽略
                                    }
                                    Err(_) => {
                                        // 不是协议帧 → 当作原始输入透传
                                        if write_text_input_async(&writer, s, "ws raw text").await {
                                            log::info!("local_pty: [break] ws raw text 写入失败 sid={sid}");
                                            break;
                                        }
                                    }
                                }
                            } else {
                                if write_text_input_async(&writer, s, "ws text").await {
                                    log::info!("local_pty: [break] ws text 写入失败 sid={sid}");
                                    break;
                                }
                            }
                        }
                        Ok(Message::Binary(bytes)) => {
                            if write_input_async(&writer, &bytes, "ws binary").await {
                                log::info!("local_pty: [break] ws binary 写入失败 sid={sid}");
                                break;
                            }
                        }
                        Ok(Message::Close(frame)) => {
                            log::info!("local_pty: [break] 收到前端 Close 帧 sid={sid} frame={frame:?}");
                            break;
                        }
                        Err(e) => {
                            log::warn!("local_pty: [break] ws 接收错误 sid={sid}: {e}");
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }

        // drain 定时器到期时可能仍有已排队输出，先全部转发再回收进程。
        while let Ok(chunk) = out_rx.try_recv() {
            if !forward_pty_output(&mut ws_tx, &output_tx, &mut utf8_tail, chunk).await {
                break;
            }
        }
        #[cfg(windows)]
        if console_torndown {
            match child.try_wait() {
                Ok(Some(status)) => {
                    log::info!("local_pty: EOF 后确认 shell 已退出，不重启 status={status:?}");
                    console_torndown = false;
                }
                Ok(None) => {}
                Err(e) => {
                    log::warn!("local_pty: EOF 后查询 shell 状态失败，不盲目重启: {e}");
                    console_torndown = false;
                }
            }
        }

        // 代际收尾：关闭输入与 master，终止进程组，并有界等待 reader/wait。
        // kill/wait 均为同步系统调用，放入 blocking pool，避免卡住 Tokio worker。
        let child_pid = child.process_id();
        log::debug!("local_pty: 回收子进程 pid={child_pid:?} sid={sid}");
        let wait_task = tokio::task::spawn_blocking(move || {
            #[cfg(unix)]
            if let Some(pid) = child_pid.filter(|p| *p > 0 && *p <= i32::MAX as u32) {
                unsafe {
                    // portable-pty Unix 启动时 setsid，shell pid 即独立进程组 id。
                    libc::kill(-(pid as i32), libc::SIGHUP);
                }
                std::thread::sleep(Duration::from_millis(50));
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = child.kill();
            child.wait()
        });
        drop(writer);
        drop(master);
        if tokio::time::timeout(Duration::from_secs(1), read_task)
            .await
            .is_err()
        {
            log::warn!("local_pty: reader 收尾超时 sid={sid}");
        }
        match tokio::time::timeout(Duration::from_secs(2), wait_task).await {
            Ok(Ok(Ok(st))) => {
                log::info!("local_pty: shell 退出状态 gen={gen} sid={sid} status={st:?}")
            }
            Ok(Ok(Err(e))) => log::warn!("local_pty: shell wait 失败 sid={sid}: {e}"),
            Ok(Err(e)) => log::warn!("local_pty: shell wait task 失败 sid={sid}: {e}"),
            Err(_) => log::warn!("local_pty: shell wait 超时 sid={sid}"),
        }
        // 冲刷 UTF-8 尾缓冲：最后一块可能停在多字节字符中间
        let tail_text = util::utf8_flush(&mut utf8_tail);
        if !tail_text.is_empty() {
            let _ = output_tx.send(tail_text);
        }

        if !console_torndown {
            break 'session;
        }

        // 同会话重启：先通知前端写一行本地化提示（i18n 在前端做），再起新 shell
        let _ = ws_tx
            .send(Message::Text(
                "{\"kind\":\"shell_respawned\"}".to_string().into(),
            ))
            .await;
        if gen_started.elapsed() < Duration::from_secs(1) {
            fast_fails += 1;
            if fast_fails >= 3 {
                log::warn!(
                    "local_pty: 连续 {fast_fails} 次 shell 刚启动即 EOF，放弃重启 sid={sid}"
                );
                break 'session;
            }
        } else {
            fast_fails = 0;
        }
        log::info!("local_pty: respawn shell gen={} sid={sid}", gen + 1);
    }

    log::info!("local_pty cleanup sid={sid}");
    ssh_svc::remove_terminal_channels(&sid, owner).await;
    let _ = ws_tx.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_keeps_ascii_verbatim() {
        // 纯 ASCII（含回车）必须逐字节原样透传：xterm 的方向键/控制序列
        // 语义由 conhost 的 VT 解析维持，不能被键事件编码改写
        assert_eq!(encode_win32_input("ls -la\r"), b"ls -la\r".to_vec());
        assert_eq!(
            encode_win32_input("\x1b[A\x1b[6n"),
            b"\x1b[A\x1b[6n".to_vec()
        );
    }

    #[test]
    fn encodes_cjk_as_win32_key_sequences() {
        // 「测」U+6D4B=27979、「试」U+8BD5=35797：Vk/Sc=0、Kd=1、Cs=0、Rc=1，
        // 正是用户报告里被 conhost 解析边界搅乱的那两个字符
        assert_eq!(
            encode_win32_input("测试"),
            b"\x1b[0;0;27979;1;0;1_\x1b[0;0;35797;1;0;1_".to_vec()
        );
        assert_eq!(
            encode_win32_input("你好"),
            b"\x1b[0;0;20320;1;0;1_\x1b[0;0;22909;1;0;1_".to_vec()
        );
    }

    #[test]
    fn encodes_mixed_text_keeping_ascii_paths() {
        assert_eq!(
            encode_win32_input("echo 中文"),
            b"echo \x1b[0;0;20013;1;0;1_\x1b[0;0;25991;1;0;1_".to_vec()
        );
    }

    #[test]
    fn encodes_astral_char_per_utf16_unit() {
        // 「𝄞」U+1D11E：conhost 侧 UnicodeChar 是 16 位 wchar_t，
        // 代理对按两个码元各发一条（D834=55348、DD1E=56606）
        assert_eq!(
            encode_win32_input("\u{1D11E}"),
            b"\x1b[0;0;55348;1;0;1_\x1b[0;0;56606;1;0;1_".to_vec()
        );
    }

    #[test]
    fn splits_command_line_with_quotes() {
        // 普通参数按空白切分
        assert_eq!(
            split_command_line("pwsh.exe -NoLogo -NoProfile"),
            vec!["pwsh.exe", "-NoLogo", "-NoProfile"]
        );
        // 引号内的空格保留；Windows 路径反斜杠无需双写
        assert_eq!(
            split_command_line(r#""C:\Program Files\Git\bin\bash.exe" -i"#),
            vec![r"C:\Program Files\Git\bin\bash.exe", "-i"]
        );
        // 单引号同样成段
        assert_eq!(
            split_command_line("'/bin/my shell' -l"),
            vec!["/bin/my shell", "-l"]
        );
        // 多余空白不产生空 token；全空白结果为空
        assert_eq!(split_command_line("  a   b  "), vec!["a", "b"]);
        assert!(split_command_line("   ").is_empty());
    }

    #[test]
    fn override_command_replaces_resolution() {
        // 整条覆盖生效：首段为程序，其余为参数；类别按程序名识别（与
        // shell 候选无关，powershell 字样不参与判定）
        let (cmd, kind) = resolve_command(
            Some("powershell"),
            Some(r#""C:\Program Files\Git\bin\bash.exe" -i"#),
        );
        assert_eq!(kind, ShellKind::Bash);
        // get_argv 返回 &Vec<OsString>（argv[0] 为程序）
        let argv: Vec<String> = cmd
            .get_argv()
            .iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            argv,
            vec![
                r"C:\Program Files\Git\bin\bash.exe".to_string(),
                "-i".to_string()
            ]
        );
        // 空白覆盖 → 落回默认解析。用 bash 而非 powershell 作候选：Unix 下
        // resolve_parts 对不存在的候选（如 powershell）会故意回退系统默认 shell，
        // 断言结果随平台变；bash 在两个平台都稳定解析为 Bash。
        let (_, kind) = resolve_command(Some("bash"), Some("   "));
        assert_eq!(kind, ShellKind::Bash);

        // Windows 下额外确认 powershell 候选的默认解析仍为 PowerShell
        #[cfg(windows)]
        {
            let (_, kind) = resolve_command(Some("powershell"), Some("   "));
            assert_eq!(kind, ShellKind::PowerShell);
        }
    }

    #[test]
    fn preview_formats_platform_default() {
        // 平台分支不同，各验证一个确定性候选
        if cfg!(windows) {
            assert_eq!(format_shell_preview(Some("cmd")), "cmd.exe");
            assert_eq!(
                format_shell_preview(Some("powershell")),
                "powershell.exe -NoLogo"
            );
        } else {
            assert_eq!(format_shell_preview(Some("sh")), "/bin/sh");
        }
    }

    #[test]
    fn wsl_distros_parse_utf16le_and_filter_internal() {
        // 经典 wsl.exe -l -q：UTF-16LE + BOM + CRLF + 多余空行 + 尾部 NUL
        let text = "Ubuntu\r\n\r\ndocker-desktop\r\nDebian\r\nUbuntu\r\ndocker-desktop-data\r\nMy Distro 中文\r\n";
        let mut raw = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        raw.push(0);
        assert_eq!(
            parse_wsl_distros_output(&raw),
            vec!["Ubuntu", "Debian", "My Distro 中文"]
        );

        // 无 BOM 的 UTF-16LE
        let mut no_bom = Vec::new();
        for u in "openSUSE-Leap\r\nUbuntu-22.04\r\n".encode_utf16() {
            no_bom.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(
            parse_wsl_distros_output(&no_bom),
            vec!["openSUSE-Leap", "Ubuntu-22.04"]
        );
    }

    #[test]
    fn wsl_distros_parse_utf8_and_empty() {
        assert_eq!(
            parse_wsl_distros_output("Ubuntu\nalpine\n\n".as_bytes()),
            vec!["Ubuntu", "alpine"]
        );
        assert!(parse_wsl_distros_output(b"").is_empty());
        assert!(parse_wsl_distros_output(b"\x00\x00").is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn resolve_wsl_shell_candidates() {
        assert_eq!(
            format_shell_preview(Some("wsl:Ubuntu")),
            "wsl.exe -d Ubuntu --cd ~"
        );
        assert_eq!(
            format_shell_preview(Some("wsl:My Distro")),
            "wsl.exe -d \"My Distro\" --cd ~"
        );
        assert_eq!(format_shell_preview(Some("wsl")), "wsl.exe --cd ~");
        let (cmd, kind) = resolve_command(Some("wsl:Ubuntu"), None);
        assert_eq!(kind, ShellKind::Other);
        assert_eq!(
            cmd.get_argv(),
            &[
                "wsl.exe".into(),
                "-d".into(),
                "Ubuntu".into(),
                "--cd".into(),
                "~".into()
            ]
        );
    }

    #[test]
    fn winpty_spawn_keeps_argv0_out_of_arguments() {
        let program = std::ffi::OsString::from(r"C:\Program Files\Git\bash.exe");
        let args = vec![
            std::ffi::OsString::from("-i"),
            std::ffi::OsString::from("--login"),
        ];
        let (appname, cmdline) = assemble_winpty_spawn(&program, &args, None);
        assert_eq!(appname, program);
        assert_eq!(cmdline, "-i --login");

        let cmd = std::ffi::OsString::from(r"C:\Windows\System32\cmd.exe");
        let (appname, wrapped) = assemble_winpty_spawn(&program, &args, Some(&cmd));
        assert_eq!(appname, cmd);
        let wrapped = wrapped.to_string_lossy();
        assert!(wrapped.starts_with("/c "));
        assert!(!wrapped.contains("cmd.exe"));
        assert_eq!(wrapped.matches("bash.exe").count(), 1);
    }

    #[test]
    fn winpty_partial_write_counts_stay_on_utf8_boundaries() {
        assert_eq!(checked_winpty_write_len("abcdef", 3).unwrap(), 3);
        assert_eq!(checked_winpty_write_len("中文", 3).unwrap(), 3);
        assert!(checked_winpty_write_len("abc", 0).is_err());
        assert!(checked_winpty_write_len("abc", 4).is_err());
        assert!(checked_winpty_write_len("中文", 1).is_err());
        assert_eq!(checked_winpty_write_len("", 0).unwrap(), 0);
    }

    #[test]
    fn scans_multiple_cwd_reports_and_joins_split_sequences() {
        let cwd = Arc::new(Mutex::new(None));
        let mut buf = b"noise\x1b]9;9;/tmp/one\x07more\x1b]9;9;/tmp/two\x1b\\tail".to_vec();
        scan_cwd_osc(&mut buf, &cwd);
        assert_eq!(cwd.lock().unwrap().as_deref(), Some("/tmp/two"));

        let mut split = b"text\x1b]9;".to_vec();
        scan_cwd_osc(&mut split, &cwd);
        split.extend_from_slice(b"9;/tmp/joined\x07");
        scan_cwd_osc(&mut split, &cwd);
        assert_eq!(cwd.lock().unwrap().as_deref(), Some("/tmp/joined"));
    }

    #[test]
    fn malformed_cwd_report_stays_bounded() {
        let cwd = Arc::new(Mutex::new(None));
        let mut buf = b"\x1b]9;9;".to_vec();
        buf.extend(std::iter::repeat_n(b'x', 5000));
        scan_cwd_osc(&mut buf, &cwd);
        assert!(buf.is_empty());
        assert!(cwd.lock().unwrap().is_none());
    }

    #[test]
    fn deleted_last_cwd_falls_back_to_valid_initial_directory() {
        let temp = tempfile::tempdir().unwrap();
        let initial = temp.path().join("initial");
        std::fs::create_dir(&initial).unwrap();
        let missing = temp.path().join("deleted");
        let last = Arc::new(Mutex::new(Some(missing.to_string_lossy().into_owned())));
        assert_eq!(
            resolve_session_cwd(&last, Some(initial.to_str().unwrap())),
            Some(initial.clone())
        );

        *last.lock().unwrap() = Some(initial.to_string_lossy().into_owned());
        assert_eq!(resolve_session_cwd(&last, None), Some(initial));
    }
}
