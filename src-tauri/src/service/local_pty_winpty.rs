//! 无 ConPTY 老系统（Win10 1809 前 / Server 2016 / Wine）的本地终端 winpty 回退会话。
//!
//! 协议与 local_pty 完全一致（同一段前端 TerminalView 消费）；差异：
//! - PTY 来自 winpty-rs 的 WinPTY 后端（winpty 0.4.3 二进制随包分发，见
//!   resources/winpty/README.md），不走 portable-pty——其 load_conpty 对缺
//!   符号直接 panic，优雅降级分支走不到；
//! - winpty 的输出管道 EOF 是可靠的（shell 退出后 agent 关闭管道），没有
//!   ConPTY「控制台被子进程整体拆除但进程还活着」的 torndown 怪癖，因此
//!   不做重启代：EOF / 进程退出即会话结束，语义等同 local_pty 的 Unix 分支；
//! - win32-input-mode 键事件编码、OSC 9;9 cwd 上报、行尾规一化等输入路径
//!   直接复用 local_pty 的 helpers（winpty 同样把字节流交给 conhost 解析，
//!   这些序列的处理方式一致）。
//!
//! 仅 x86_64 Windows 编译：winpty 上游无 arm64 二进制，ARM64 Windows 也不
//! 存在无 ConPTY 的现实用户群（WoA 设备全系 1809+，见 resources/winpty/README.md）。
#![cfg(all(target_os = "windows", target_arch = "x86_64"))]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use portable_pty::CommandBuilder;
use tokio::sync::{broadcast, mpsc};
use winptyrs::{PTYArgs, PTYBackend, PTY};

use crate::service::local_pty::{
    apply_cwd_reporting, assemble_winpty_spawn, checked_winpty_write_len, forward_pty_output,
    inherit_env, resolve_command, resolve_session_cwd, scan_cwd_osc, which_in_path,
    write_input_async, write_text_input_async, ClientMsg, ReadyMsg, ShellKind, EXIT_DRAIN_TIMEOUT,
};
use crate::service::ssh as ssh_svc;
use crate::util;

/// reader 轮询间隔：read(false) 无数据时的空转步长（pywinpty 同款模式），
/// 交互手感与 CPU 占用之间的折衷
const READ_POLL: Duration = Duration::from_millis(30);
/// 退出监听轮询间隔：is_alive 的检查步长
const EXIT_POLL: Duration = Duration::from_millis(300);

pub(crate) async fn handle_winpty(
    socket: WebSocket,
    sid: String,
    owner: u64,
    shell: Option<String>,
    shell_command: Option<String>,
    initial_cwd: Option<String>,
) {
    log::info!(
        "local_pty_winpty: connected sid={sid} shell={shell:?} shell_command={shell_command:?}"
    );

    let (mut ws_tx, mut ws_rx) = socket.split();

    // 命令注入 / 输出广播通道（与 ConPTY / SSH 路径一致，供 AI sidecar
    // 通过 POST /api/ssh/send/{sid} 注入命令并收集输出）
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

    // 跨会话状态：shell 经 OSC 9;9 上报的最新 cwd（本模块无重启代，仅用于
    // 与 ConPTY 路径共享 resolve_session_cwd 的初始目录优先级逻辑）
    let last_cwd: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

    // 1) 开 PTY。显式指定 WinPTY 后端：Auto 会先试 ConPTY，老系统上无意义。
    //    PTYArgs::default() 即 mouse_mode=NONE / timeout=10s / COLOR_ESCAPES，
    //    只覆盖初始尺寸（与 ConPTY 路径的默认 100x24 一致）。
    //    先探测 winpty.dll 在位：正常分发下它与 exe 同目录（build.rs 复制 +
    //    tauri.windows.conf.json 映射），万一缺失（手工精简的分发包等），
    //    延迟加载会在首次调用时抛 SEH 崩掉整个 app——这里提前给出干净报错。
    let winpty_dll = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("winpty.dll")));
    if !winpty_dll.map(|p| p.is_file()).unwrap_or(false) {
        log::error!("local_pty_winpty: winpty.dll 缺失（应为 exe 同目录分发文件） sid={sid}");
        let _ = ws_tx
            .send(Message::Text(
                "\x1b[31m[ashell] winpty.dll is missing next to ashell.exe; \
                 the installation is incomplete.\x1b[0m"
                    .to_string()
                    .into(),
            ))
            .await;
        ssh_svc::remove_terminal_channels(&sid, owner).await;
        let _ = ws_tx.close().await;
        return;
    }
    let mut args = PTYArgs::default();
    args.cols = 100;
    args.rows = 24;
    let mut pty = match PTY::new_with_backend(&args, PTYBackend::WinPTY) {
        Ok(p) => p,
        Err(e) => {
            log::error!("local_pty_winpty PTY new: {e:?}");
            let _ = ws_tx
                .send(Message::Text(
                    format!("\x1b[31m[ashell] winpty create failed: {e:?}\x1b[0m").into(),
                ))
                .await;
            ssh_svc::remove_terminal_channels(&sid, owner).await;
            let _ = ws_tx.close().await;
            return;
        }
    };

    // 2) 拼命令：与 ConPTY 路径共用 resolve_command / inherit_env /
    //    apply_cwd_reporting（PS -EncodedCommand 注入、cmd PROMPT、git-bash
    //    --rcfile、cwd 优先级等逻辑一字不差），再转写为 winpty 的 spawn 四参数
    let (mut cmd, shell_kind) = resolve_command(shell.as_deref(), shell_command.as_deref());
    inherit_env(&mut cmd);
    apply_cwd_reporting(&mut cmd, shell_kind);
    if let Some(cwd) = resolve_session_cwd(&last_cwd, initial_cwd.as_deref()) {
        cmd.cwd(cwd);
    }
    let (appname, cmdline, cwd, env_block) = match transcribe_command(&cmd) {
        Ok(parts) => parts,
        Err(e) => {
            log::error!("local_pty_winpty command transcription failed: {e:?}");
            let _ = ws_tx
                .send(Message::Text(
                    format!(
                        "\x1b[31m[ashell] spawn shell failed: {}\x1b[0m",
                        e.to_string_lossy()
                    )
                    .into(),
                ))
                .await;
            ssh_svc::remove_terminal_channels(&sid, owner).await;
            let _ = ws_tx.close().await;
            return;
        }
    };

    // spawn 参数进日志（连接是低频事件），便于定位 CreateProcess 失败。
    log::info!(
        "local_pty_winpty: spawn app={:?} cmdline={:?} cwd={:?} sid={sid}",
        appname.to_string_lossy(),
        cmdline.to_string_lossy(),
        cwd.as_ref().map(|c| c.to_string_lossy()),
    );

    let program_display = appname.to_string_lossy().into_owned();
    let spawn_started = Instant::now();
    if let Err(e) = pty.spawn(appname, Some(cmdline), cwd, env_block) {
        // program_display 帮助终端里直接看出"找不到的到底是谁"：整条命令
        // 覆盖（自定义启动项）若含空格路径未加引号，首段会被 split_command_line
        // 切碎（如 C:\Program），此处一目了然
        log::error!("local_pty_winpty spawn: {e:?}");
        let _ = ws_tx
            .send(Message::Text(
                format!(
                    "\x1b[31m[ashell] spawn shell failed (app: {program_display}): {e:?}\x1b[0m"
                )
                .into(),
            ))
            .await;
        ssh_svc::remove_terminal_channels(&sid, owner).await;
        let _ = ws_tx.close().await;
        return;
    }
    let pty = Arc::new(pty);
    log::info!("local_pty_winpty spawned pid={} sid={sid}", pty.get_pid());

    // 3) 通告 sid（协议首帧）
    let ready = serde_json::to_string(&ReadyMsg {
        kind: "ready",
        sid: &sid,
    })
    .unwrap_or_else(|_| "{\"kind\":\"ready\",\"sid\":\"\"}".to_string());
    let _ = ws_tx.send(Message::Text(ready.into())).await;

    // 4) reader / 退出监听 / writer
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(64);
    let (exit_tx, mut exit_rx) = mpsc::channel::<()>(1);

    // 停止标志：teardown 用它让两个阻塞线程确定性退出（不依赖 winpty-rs
    // 的 cancel_io 语义）；两个线程各自持有 Arc<PTY>，退出后引用计数归零，
    // PTY 的 Drop 会终止残留的 shell / agent / conhost 进程（1.0.8 修复）。
    let stop = Arc::new(AtomicBool::new(false));

    let cwd_sink = last_cwd.clone();
    let read_pty = pty.clone();
    let read_stop = stop.clone();
    let read_exit_tx = exit_tx.clone();
    let sid_read = sid.clone();
    let read_task = tokio::task::spawn_blocking(move || {
        let mut osc_carry: Vec<u8> = Vec::new();
        let mut first_chunk_logged = false;
        loop {
            if read_stop.load(Ordering::Relaxed) {
                break;
            }
            match read_pty.read(false) {
                Ok(s) => {
                    // winpty-rs 的读路径本身是有损的：管道字节 → CP_UTF8 解码 →
                    // UTF-16 → 剥离 NUL → OsString（见其 pty/base.rs 的 read 实现），
                    // 拿不到原始字节。to_string_lossy 保证转发给前端的恒为合法
                    // UTF-8（合法 UTF-8 输出原样往返；非法字节在 crate 内部已
                    // 变成 U+FFFD）。ConPTY 路径是字节级透传，此处为该后端的固有限制。
                    let bytes = s.to_string_lossy().into_owned().into_bytes();
                    if bytes.is_empty() {
                        std::thread::sleep(READ_POLL);
                        continue;
                    }
                    // 每会话首块输出进日志：秒退类问题（shell 起来就死）能看到
                    // 死前打印了什么（usage / 报错 / DLL 加载失败对话框文本等）
                    if !first_chunk_logged {
                        first_chunk_logged = true;
                        let head: String = String::from_utf8_lossy(&bytes[..bytes.len().min(160)])
                            .escape_default()
                            .collect();
                        log::info!("local_pty_winpty: 输出首块 sid={sid_read}: {head}");
                    }
                    osc_carry.extend_from_slice(&bytes);
                    scan_cwd_osc(&mut osc_carry, &cwd_sink);
                    if out_tx.blocking_send(bytes).is_err() {
                        // 主循环已退出、通道被 drop，正常收尾
                        log::info!("local_pty_winpty: 输出通道已关闭，读线程退出 sid={sid_read}");
                        break;
                    }
                }
                Err(e) => {
                    // winpty-rs 1.0.8：流结束以 Err 报告（shell 退出 / agent 管道关闭）。
                    // 也发 exit 信号兜底：若进程退出监听因故卡住，主循环仍能结束。
                    log::info!(
                        "local_pty_winpty: 读流结束（shell 退出/管道关闭）: {e:?} sid={sid_read}"
                    );
                    let _ = read_exit_tx.blocking_send(());
                    break;
                }
            }
        }
    });

    let alive_pty = pty.clone();
    let alive_stop = stop.clone();
    let sid_alive = sid.clone();
    let exit_task = tokio::task::spawn_blocking(move || {
        loop {
            if alive_stop.load(Ordering::Relaxed) {
                return;
            }
            match alive_pty.is_alive() {
                Ok(true) => std::thread::sleep(EXIT_POLL),
                Ok(false) => {
                    match alive_pty.get_exitstatus() {
                        Ok(Some(code)) => {
                            log::info!("local_pty_winpty: shell 退出 code={code} sid={sid_alive}")
                        }
                        Ok(None) => {
                            log::info!("local_pty_winpty: shell 进程已退出 sid={sid_alive}")
                        }
                        Err(e) => log::warn!(
                            "local_pty_winpty: get_exitstatus 失败 sid={sid_alive}: {e:?}"
                        ),
                    }
                    break;
                }
                Err(e) => {
                    log::warn!("local_pty_winpty: is_alive 失败 sid={sid_alive}: {e:?}");
                    break;
                }
            }
        }
        let _ = exit_tx.blocking_send(());
    });

    // writer：桥接现有 write_input / write_text_input（&mut dyn Write）。
    // 每次只写当前 slice；部分写入由标准 write_all 用剩余 slice 再次调用，
    // 避免重发完整 chunk。非法 UTF-8 无法安全映射 winpty 的字节计数，明确拒绝。
    struct PtyWriter(Arc<PTY>);
    impl std::io::Write for PtyWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let text = std::str::from_utf8(buf).map_err(|e| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("winpty input is not UTF-8: {e}"),
                )
            })?;
            if text.is_empty() {
                return Ok(0);
            }
            let written = self
                .0
                .write(OsString::from(text))
                .map_err(|e| std::io::Error::other(format!("winpty write: {e:?}")))?;
            checked_winpty_write_len(text, written)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let writer = Arc::new(Mutex::new(PtyWriter(pty.clone())));

    // 主事件循环：退出信号只关闭输入，输出继续到 EOF 或有界 drain 超时。
    let mut shell_exited = false;
    let exit_drain = tokio::time::sleep(EXIT_DRAIN_TIMEOUT);
    tokio::pin!(exit_drain);
    let mut utf8_tail: Vec<u8> = Vec::new();
    loop {
        tokio::select! {
            Some(()) = exit_rx.recv(), if !shell_exited => {
                shell_exited = true;
                exit_drain.as_mut().reset(tokio::time::Instant::now() + EXIT_DRAIN_TIMEOUT);
                log::info!("local_pty_winpty: shell 子进程退出，开始输出收尾 sid={sid}");
            }
            chunk = out_rx.recv() => {
                match chunk {
                    Some(chunk) => {
                        if !forward_pty_output(&mut ws_tx, &output_tx, &mut utf8_tail, chunk).await {
                            log::info!("local_pty_winpty: [break] ws 发送输出失败（前端已断开） sid={sid}");
                            break;
                        }
                    }
                    None => {
                        log::info!("local_pty_winpty: [break] PTY EOF（shell 退出） sid={sid}");
                        break;
                    }
                }
            }
            _ = &mut exit_drain, if shell_exited => {
                log::info!("local_pty_winpty: 退出输出 drain 到达上限 sid={sid}");
                break;
            }
            Some(data) = cmd_rx.recv(), if !shell_exited => {
                if write_text_input_async(&writer, &data, "external cmd").await {
                    log::info!("local_pty_winpty: [break] 外部命令注入写入失败 sid={sid}");
                    break;
                }
            }
            msg = ws_rx.next(), if !shell_exited => {
                let Some(msg) = msg else {
                    log::info!("local_pty_winpty: [break] ws 流结束（前端断开，无 Close 帧） sid={sid}");
                    break;
                };
                match msg {
                    Ok(Message::Text(text)) => {
                        let s = text.as_str();
                        if s.starts_with('{') && s.ends_with('}') {
                            match serde_json::from_str::<ClientMsg>(s) {
                                Ok(ClientMsg::Cmd { data }) => {
                                    if write_text_input_async(&writer, &data, "ws cmd").await {
                                        log::info!("local_pty_winpty: [break] ws cmd 写入失败 sid={sid}");
                                        break;
                                    }
                                }
                                Ok(ClientMsg::Resize { cols, rows }) => {
                                    log::info!(
                                        "local_pty_winpty: resize sid={sid} cols={cols} rows={rows}"
                                    );
                                    if let Err(e) = pty.set_size(cols as i32, rows as i32) {
                                        log::warn!("local_pty_winpty: resize failed sid={sid}: {e:?}");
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
                                        log::info!("local_pty_winpty: [break] ws raw text 写入失败 sid={sid}");
                                        break;
                                    }
                                }
                            }
                        } else {
                            if write_text_input_async(&writer, s, "ws text").await {
                                log::info!("local_pty_winpty: [break] ws text 写入失败 sid={sid}");
                                break;
                            }
                        }
                    }
                    Ok(Message::Binary(bytes)) => {
                        if write_input_async(&writer, &bytes, "ws binary").await {
                            log::info!("local_pty_winpty: [break] ws binary 写入失败 sid={sid}");
                            break;
                        }
                    }
                    Ok(Message::Close(frame)) => {
                        log::info!("local_pty_winpty: [break] 收到前端 Close 帧 sid={sid} frame={frame:?}");
                        break;
                    }
                    Err(e) => {
                        log::warn!("local_pty_winpty: [break] ws 接收错误 sid={sid}: {e}");
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    // 先转发已排队尾输出，再停止两个阻塞任务。
    while let Ok(chunk) = out_rx.try_recv() {
        if !forward_pty_output(&mut ws_tx, &output_tx, &mut utf8_tail, chunk).await {
            break;
        }
    }
    stop.store(true, Ordering::Relaxed);
    let _ = pty.cancel_io();
    // 释放 receiver 可唤醒 blocking_send；stop + cancel_io 让轮询任务有界退出。
    drop(out_rx);
    drop(exit_rx);
    if tokio::time::timeout(Duration::from_secs(1), read_task)
        .await
        .is_err()
    {
        log::warn!("local_pty_winpty: reader 收尾超时 sid={sid}");
    }
    if tokio::time::timeout(Duration::from_secs(1), exit_task)
        .await
        .is_err()
    {
        log::warn!("local_pty_winpty: exit monitor 收尾超时 sid={sid}");
    }
    let tail_text = util::utf8_flush(&mut utf8_tail);
    if !tail_text.is_empty() {
        let _ = output_tx.send(tail_text);
    }
    // 秒退提示：spawn 到会话结束不足 1s，多半是启动项配错了程序（典型：把
    // git.exe 当 shell——打印 usage 即退）。终端里直接给出退出码线索，
    // 不让用户只看到一个一闪而过的空会话。
    // MSYS2 交互 shell（git-bash 等）与 winpty 隐藏控制台在无 ConPTY 系统
    // （Server 2016 等）上存在 cygwin 运行时级不相容：非交互（-c）正常、
    // 交互（-i）秒退，穷尽旗标/CYGWIN tunables/环境/二进制路径均无解，
    // 只能如实引导改用原生 console 的 shell（详见 resources/winpty/README.md）。
    let exit_status = pty.get_exitstatus().ok().flatten();
    if spawn_started.elapsed() < Duration::from_secs(1) {
        let msys_hint = matches!(shell_kind, ShellKind::Bash | ShellKind::Zsh);
        let mut msg = match exit_status {
            Some(code) => format!("\x1b[31m[ashell] shell exited immediately (code {code})\x1b[0m"),
            None => "\x1b[31m[ashell] shell exited immediately\x1b[0m".to_string(),
        };
        if msys_hint {
            msg.push_str(
                "\n\x1b[33m[ashell] MSYS2 interactive shells (git-bash) are incompatible with \
                 winpty consoles on this system (no ConPTY). Use cmd / powershell here, or run \
                 git-bash.exe (mintty) outside ashell.\x1b[0m",
            );
        }
        let _ = ws_tx.send(Message::Text(msg.into())).await;
    }
    log::info!("local_pty_winpty cleanup sid={sid} exit_status={exit_status:?}");
    ssh_svc::remove_terminal_channels(&sid, owner).await;
    let _ = ws_tx.close().await;
}

/// 裸程序名解析为绝对路径：CreateProcess 的 lpApplicationName 非 NULL 时不做
/// PATH 搜索（winpty 的 spawn_config 把 appname 原样传给它），裸名必然
/// "os error 2"。解析链：PATH → %SystemRoot%\System32 →
/// System32\WindowsPowerShell\v1.0（旧系统/精简环境的 PATH 常缺后两者）。
/// 未带扩展名的裸名额外尝试 .exe。带路径分隔符或本就存在的名字原样返回。
fn resolve_program(program: &OsStr) -> Option<OsString> {
    let lossy = program.to_string_lossy();
    if lossy.contains('\\') || lossy.contains('/') || Path::new(program).is_file() {
        return Some(program.to_os_string());
    }
    let mut candidates = vec![program.to_os_string()];
    if Path::new(program).extension().is_none() {
        candidates.push(OsString::from(format!("{lossy}.exe")));
    }
    for candidate in &candidates {
        if let Some(p) = which_in_path(&candidate.to_string_lossy()) {
            return Some(p.into_os_string());
        }
    }
    let system_root = std::env::var_os("SystemRoot")?;
    let system_root = std::path::PathBuf::from(system_root);
    candidates.into_iter().find_map(|candidate| {
        [
            system_root.join("System32").join(&candidate),
            system_root
                .join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join(&candidate),
        ]
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| p.into_os_string())
    })
}

/// CommandBuilder → winpty spawn 四参数。
/// - appname：解析为真实可执行文件；失败时保留原名并报错，不再传空 argv0。
/// - cmdline：只包含 argv[1..]，winpty-rs 1.0.8 会自行前置 appname。
/// - env：`KEY=VALUE\0` 逐对 UTF-16 块，按名排序（Windows 惯例）。
fn transcribe_command(
    cmd: &CommandBuilder,
) -> Result<(OsString, OsString, Option<OsString>, Option<OsString>), OsString> {
    let argv = cmd.get_argv();
    let raw_program = argv
        .first()
        .cloned()
        .filter(|p| !p.is_empty())
        .ok_or_else(|| OsString::from("shell program is empty"))?;
    let program = resolve_program(&raw_program).ok_or_else(|| {
        OsString::from(format!(
            "cannot resolve shell program {:?} in PATH/System32",
            raw_program
        ))
    })?;
    let args = argv.get(1..).unwrap_or(&[]);

    // MSYS2 经 cmd.exe /c 包装。内层命令保留完整 argv[0]；外层 cmdline 只含
    // /c 参数，避免 winpty-rs 自动前置 appname 后再重复一次 cmd.exe。
    let msys_runtime = std::path::Path::new(&program)
        .parent()
        .map(|dir| dir.join("msys-2.0.dll").is_file())
        .unwrap_or(false);
    let msys_cmd = if msys_runtime {
        Some(
            resolve_program(OsStr::new("cmd.exe"))
                .ok_or_else(|| OsString::from("cannot resolve cmd.exe for MSYS shell wrapper"))?,
        )
    } else {
        None
    };
    let (appname, cmdline) = assemble_winpty_spawn(&program, args, msys_cmd.as_deref());

    let cwd = cmd.get_cwd().cloned();
    let mut pairs: Vec<(String, String)> = cmd
        .iter_full_env_as_str()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    pairs.sort_by(|a, b| a.0.to_uppercase().cmp(&b.0.to_uppercase()));
    let mut wide: Vec<u16> = Vec::new();
    for (k, v) in pairs {
        wide.extend(k.encode_utf16());
        wide.push('=' as u16);
        wide.extend(v.encode_utf16());
        wide.push(0);
    }
    let env_block = OsString::from_wide(&wide);

    Ok((appname, cmdline, cwd, Some(env_block)))
}
