//! SSH/SFTP 会话管理
//!
//! 设计：
//! - 每个 WebSocket 终端连接建立时生成 sid，连接 SSH 后既：
//!   1) 注册到 `SSH_CLIENT_MAP[sid]`，保留 client.Handle，便于后续执行命令
//!   2) 同时打开一个 sftp 子通道并放入 `SFTP_SESSION_MAP[sid]`
//! - REST SFTP 接口（list / mkdir / upload / download ...）通过 sid 复用同一 SSH 连接
//! - WebSocket 关闭或显式 close 时统一从两个 map 中移除并断开

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use once_cell::sync::Lazy;
use russh::client::{
    self, Handle, Handler, KeyboardInteractiveAuthResponse, Msg, Session as ClientSession,
};
use russh::keys::{decode_secret_key, PrivateKeyWithHashAlg};
use russh::{Channel, ChannelMsg, ChannelOpenHandleInner, Disconnect};
use russh_sftp::client::SftpSession;
use tokio::sync::{broadcast, mpsc, Mutex as AsyncMutex, RwLock};

use crate::errors::{AppError, AppResult, KbdPrompt};
use crate::models::{DbPool, Host};
use crate::service::forward as forward_svc;
use crate::service::host as host_svc;
use crate::service::known_host;
use crate::service::sftp as sftp_svc;

/// TCP 连接（含 DNS 解析）限时：连不可达主机时系统默认 TCP 超时可达 75s 以上，
/// 前端会一直停在"连接中"，此处主动限时并把超时归类为可读错误反馈给用户
const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// SSH 建连阶段（终端 WS 据此驱动前端"连接中"浮层的分阶段文案）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectStage {
    /// 建立 TCP 连接（含 DNS 解析；跳板机模式下含 direct-tcpip 通道请求）
    Tcp,
    /// SSH 握手与主机密钥校验
    Handshake,
    /// 用户认证（密码 / 私钥 / keyboard-interactive）
    Auth,
}

impl ConnectStage {
    /// 前端 progress 帧里的 stage 字符串
    pub fn as_str(self) -> &'static str {
        match self {
            ConnectStage::Tcp => "tcp",
            ConnectStage::Handshake => "handshake",
            ConnectStage::Auth => "auth",
        }
    }
}

/// 建连阶段上报回调：同步调用（只做内存写，不做异步 IO）
pub type StageReporter<'a> = dyn Fn(ConnectStage) + Send + Sync + 'a;

/// 无上报的回调（REST SFTP 等非交互调用方使用）
pub fn noop_stage_reporter() -> &'static StageReporter<'static> {
    &|_| {}
}

static NEXT_SESSION_OWNER: AtomicU64 = AtomicU64::new(1);

/// 为一次物理连接分配全局唯一 owner。sid 可以在重连时复用，owner 不能复用。
pub fn new_session_owner() -> u64 {
    NEXT_SESSION_OWNER.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug)]
struct Owned<T> {
    owner: u64,
    value: T,
}

/// 仅在 owner 匹配时从映射摘除条目；不匹配时不产生任何副作用。
fn take_if_owner<T>(
    map: &mut HashMap<String, Owned<T>>,
    sid: &str,
    owner: u64,
) -> Option<Owned<T>> {
    if map.get(sid).is_some_and(|entry| entry.owner == owner) {
        map.remove(sid)
    } else {
        None
    }
}

static SSH_CLIENT_MAP: Lazy<RwLock<HashMap<String, Owned<Arc<Session>>>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// 同一 owner 的 SFTP 会话及提权元数据整体替换，避免会话与状态来自不同代。
struct SftpState {
    session: Arc<SftpSession>,
    elevated: bool,
    sudo_password: Option<String>,
    elevate_user: Option<String>,
}

static SFTP_STATE_MAP: Lazy<RwLock<HashMap<String, Owned<SftpState>>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// 远端 sftp-server 二进制路径探测（POSIX sh，BusyBox 兼容）。依次：
/// 1. PATH 内 `command -v`；2. 各发行版常见固定路径；3. sshd_config 的
///    `Subsystem sftp` 显式路径（internal-sftp 关键字除外——该形态无独立二进制，
///    本身无法 sudo 提权）；4. 常见前缀下的 find 兜底（NixOS / 自编译等非标准布局）。
///
/// 找不到 exit 3。
///
/// 整段脚本必须经 `sh -c` 执行：sshd 会用登录用户的 shell 跑 exec 命令，
/// fish/csh 等非 POSIX shell 会直接语法报错（原脚本裸发时实测触发
/// "sftp-server binary not found"），包一层后与登录 shell 无关。
const SFTP_SERVER_DETECT: &str = "p=$(command -v sftp-server 2>/dev/null); \
    [ -z \"$p\" ] && p=$(ls /usr/lib/openssh/sftp-server /usr/libexec/openssh/sftp-server \
/usr/lib/ssh/sftp-server /usr/lib/sftp-server /usr/libexec/sftp-server \
/usr/local/libexec/sftp-server /usr/local/lib/openssh/sftp-server \
/usr/lib/misc/sftp-server /usr/lib64/misc/sftp-server \
/opt/homebrew/libexec/sftp-server /usr/local/sbin/sftp-server 2>/dev/null | head -n 1); \
    [ -n \"$p\" ] && [ -x \"$p\" ] && echo \"$p\" && exit 0; \
    p=$(awk '$1 == \"Subsystem\" && $2 == \"sftp\" { print $3; exit }' \
/etc/ssh/sshd_config /etc/ssh/sshd_config.d/*.conf 2>/dev/null); \
    case \"$p\" in internal-sftp|\"\") p=\"\" ;; esac; \
    [ -n \"$p\" ] && [ -x \"$p\" ] && echo \"$p\" && exit 0; \
    p=$(find /usr /opt /lib /lib64 /nix/store -maxdepth 5 -type f \
-name sftp-server 2>/dev/null | head -n 1); \
    [ -n \"$p\" ] && [ -x \"$p\" ] && echo \"$p\" && exit 0; exit 3";

/// sftp subsystem 应答 + INIT 握手的硬超时。必须给足余量：GateShell 等堡垒机
/// 的 sftp 是惰性仿真代理（根目录=主机列表，进入主机才搭代理转发），同一连接
/// 上的后续 sftp 会话初始化实测可超过 10s——超时只防"彻底不回应"的挂死，
/// 不掐慢初始化，因此取 90s。
const SFTP_OPEN_TIMEOUT: Duration = Duration::from_secs(90);

/// sftp 会话构建配置：请求级超时与 SFTP_OPEN_TIMEOUT 同口径放宽到 90s。
/// russh-sftp 默认每请求仅 10s——GateShell 类网关的惰性仿真代理实测可超过
/// 10s，INIT 握手与会话内操作统一放宽，超时只防彻底无响应的挂死。
fn sftp_client_config() -> russh_sftp::client::Config {
    russh_sftp::client::Config {
        request_timeout_secs: SFTP_OPEN_TIMEOUT.as_secs(),
        ..Default::default()
    }
}

/// 提权探测（exec 脚本）的硬超时。正常主机含 find 兜底也在数秒内完成；
/// 堡垒机等对 exec 不回应的设备上 execute 会永久挂起，必须兜住。
const SFTP_ELEVATE_DETECT_TIMEOUT: Duration = Duration::from_secs(30);

/// NOPASSWD 只是短探测，必须独立限时；不能影响真正的长命令执行。
const NOPASSWD_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

async fn probe_nopasswd(session: &Session) -> bool {
    match tokio::time::timeout(
        NOPASSWD_PROBE_TIMEOUT,
        session.execute("sudo -n true 2>/dev/null"),
    )
    .await
    {
        Ok(Ok(result)) => result.exit_status == 0,
        Ok(Err(_)) | Err(_) => false,
    }
}

/// 把 sudo 拒绝时的 stderr 摘要整理成错误信息（空则退化为 exit code）
fn stderr_detail(stderr: &[u8], exit_status: u32) -> String {
    let msg = String::from_utf8_lossy(stderr).trim().to_string();
    if msg.is_empty() {
        format!("exit status {exit_status}")
    } else {
        msg
    }
}

/// sudo 的 -u 选项片段：None/空/root 时为空串（与历史命令完全一致）
fn sudo_user_opt(user: Option<&str>) -> String {
    user.map(str::trim)
        .filter(|u| !u.is_empty() && *u != "root")
        .map(|u| format!(" -u {}", sftp_svc::sh_quote(u)))
        .unwrap_or_default()
}

/// 组装 sftp 提权命令：sudo [-n] [-S -p ''] [-u user] '<sftp-server路径>'。
/// 不喂密码的分支必须带 -n：sudoers 若对该命令要求密码，`sudo -n` 立即报
/// "a password is required" 退出（交由上层转密码重试），否则 sudo 会在通道
/// stderr 上等待输入，后续 SFTP 协议字节会被它当作密码行吞掉。
fn sudo_sftp_cmd(path: &str, user: Option<&str>, feed_password: bool) -> String {
    let mut cmd = String::from("sudo");
    if feed_password {
        cmd.push_str(" -S -p ''");
    } else {
        cmd.push_str(" -n");
    }
    cmd.push_str(&sudo_user_opt(user));
    format!("{cmd} '{path}'")
}

/// 终端通道、完成信号与收集锁作为一个 owner 条目原子注册和清理。
/// 终端会话的完成信号模式（send_handler 收集策略选择）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionMode {
    /// 每提示符遥测钩子（bash/zsh，含 bash-as-sh）：完成事件自动上报
    Hooked,
    /// 标记模式（dash/ash/ksh 等无钩子机制的 POSIX sh 家族）：
    /// send_handler 在命令后追加独立上报行
    Marker,
    /// 无完成信号：输出静默兜底（csh/fish/未知 shell、本地/telnet/串口）
    None,
}

/// 终端会话的归属元数据（注册时写入，供 Agent 侧列举与范围校验）
#[derive(Debug, Clone, Copy)]
pub struct TerminalMeta {
    /// `ssh` / `local` / `telnet` / `serial`
    pub kind: &'static str,
    /// 关联主机 id；本地 PTY 无主机
    pub host_id: Option<i64>,
}

struct TerminalState {
    sender: mpsc::UnboundedSender<String>,
    output: broadcast::Sender<String>,
    completion: CompletionMode,
    /// 同一会话同时只允许一个收集循环，避免并发注入交叉读取输出。
    collect_lock: Arc<AsyncMutex<()>>,
    /// 会话归属（类型 + 主机），Agent 侧据此判断可见性与范围
    meta: TerminalMeta,
}

static TERMINAL_STATE_MAP: Lazy<RwLock<HashMap<String, Owned<TerminalState>>>> =
    Lazy::new(|| RwLock::new(HashMap::new()));

/// 命令执行结果
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct CommandExecutedResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_status: u32,
}

/// [`Session::execute_with_timeout`] 的结果：`exit_status` 为 None 表示超时前
/// 没等到退出码（命令可能仍在远端运行）
#[derive(Debug, Clone)]
pub struct TimedExecResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_status: Option<u32>,
    pub timed_out: bool,
}

/// execute 输出分别限量，避免远端异常进程把本机内存耗尽。
const EXEC_STDOUT_LIMIT: usize = 4 * 1024 * 1024;
const EXEC_STDERR_LIMIT: usize = 1024 * 1024;
const EXEC_EOF_GRACE: Duration = Duration::from_secs(5);

/// 不依赖真实 SSH Session 的结果累积器，便于单测边界与结束语义。
#[derive(Default)]
struct CommandResultAccumulator {
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    exit_status: Option<u32>,
    saw_eof: bool,
    saw_close: bool,
}

impl CommandResultAccumulator {
    fn push_stdout(&mut self, data: &[u8]) -> AppResult<()> {
        Self::push(&mut self.stdout, data, EXEC_STDOUT_LIMIT, "stdout")
    }

    fn push_stderr(&mut self, data: &[u8]) -> AppResult<()> {
        Self::push(&mut self.stderr, data, EXEC_STDERR_LIMIT, "stderr")
    }

    fn push(buf: &mut Vec<u8>, data: &[u8], limit: usize, stream: &str) -> AppResult<()> {
        if data.len() > limit.saturating_sub(buf.len()) {
            return Err(AppError::Ssh(format!(
                "remote command {stream} exceeded {limit} bytes"
            )));
        }
        buf.extend_from_slice(data);
        Ok(())
    }

    fn finish(self) -> AppResult<CommandExecutedResult> {
        let normal_end = self.saw_eof || self.saw_close;
        let exit_status = match self.exit_status {
            Some(status) => status,
            // 兼容性：部分服务器正常 EOF/Close 却不发送 exit-status，历史调用方
            // 依赖此类短命令按成功处理。仅限已观察到正常结束；异常 None 在下方报错。
            None if normal_end => 0,
            None => {
                return Err(AppError::Ssh(
                    "remote command channel ended abnormally without an exit status".into(),
                ));
            }
        };
        Ok(CommandExecutedResult {
            stdout: String::from_utf8_lossy(&self.stdout).to_string(),
            stderr: String::from_utf8_lossy(&self.stderr).to_string(),
            exit_status,
        })
    }
}

fn command_exit_signal_error(signal_name: &str, error_message: &str) -> AppError {
    let detail = error_message.trim();
    AppError::Ssh(if detail.is_empty() {
        format!("remote command terminated by signal {signal_name}")
    } else {
        format!("remote command terminated by signal {signal_name}: {detail}")
    })
}

/// check_server_key 拒绝密钥时留下的待确认信息：握手会以 UnknownKey 失败，
/// connect_* 据此还原成 [`AppError::HostKeyVerify`] 交给上层发起用户确认
#[derive(Debug, Clone)]
struct PendingHostKey {
    key_type: String,
    fingerprint: String,
    /// 库中已存指纹（变更场景）；首次连接为 None
    previous: Option<String>,
}

/// russh client handler：known_hosts 指纹校验（TOFU）。
///
/// 携带一个共享的 `sid`：会话建立时尚未分配，由调用方在 `Session::connect` 之后
/// 用 [`Session::attach_sid`] 回填。一旦写入，远程转发回来的 channel 就能据此
/// 路由到 [`crate::service::forward`] 中对应的规则。
pub struct ClientHandler {
    sid: Arc<AsyncMutex<Option<String>>>,
    /// set_client 写入的连接代际；远程转发回连必须匹配同代 manager。
    owner: Arc<AtomicU64>,
    /// 被连主机身份：known_hosts 按 addr + port + key_type 查询
    host_id: i64,
    addr: String,
    port: u16,
    pool: DbPool,
    pending_key: Arc<AsyncMutex<Option<PendingHostKey>>>,
    /// 认证阶段服务器推送的横幅（SSH_MSG_USERAUTH_BANNER，如欢迎/告警信息）：
    /// russh 默认丢弃，这里暂存，终端 WS 建连成功后由 take_banner 取出转发前端
    banner_slot: Arc<AsyncMutex<Option<String>>>,
}

/// `ClientHandler::new` 交回给调用方的共享槽位（sid / 待确认主机密钥 / banner）
type SharedSlot<T> = Arc<AsyncMutex<Option<T>>>;

impl ClientHandler {
    fn new(
        host_id: i64,
        addr: String,
        port: u16,
        pool: DbPool,
    ) -> (
        Self,
        SharedSlot<String>,
        SharedSlot<PendingHostKey>,
        SharedSlot<String>,
        Arc<AtomicU64>,
    ) {
        let sid = Arc::new(AsyncMutex::new(None));
        let pending_key = Arc::new(AsyncMutex::new(None));
        let banner_slot = Arc::new(AsyncMutex::new(None));
        let owner = Arc::new(AtomicU64::new(0));
        (
            Self {
                sid: Arc::clone(&sid),
                owner: Arc::clone(&owner),
                host_id,
                addr,
                port,
                pool,
                pending_key: Arc::clone(&pending_key),
                banner_slot: Arc::clone(&banner_slot),
            },
            sid,
            pending_key,
            banner_slot,
            owner,
        )
    }
}

impl Handler for ClientHandler {
    type Error = russh::Error;

    /// 服务器主动断开（DISCONNECT）时，默认实现会把 reason_code / message 吞掉，
    /// 只返回无详情的 `Error::Disconnect`。这里重写以打印服务器给的真实原因，
    /// 便于定位"connect: Disconnected"这类握手阶段断连。
    async fn disconnected(
        &mut self,
        reason: client::DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        match reason {
            client::DisconnectReason::ReceivedDisconnect(info) => {
                log::warn!(
                    "SSH server disconnected: reason={:?}, message=\"{}\"",
                    info.reason_code,
                    info.message
                );
                Ok(())
            }
            client::DisconnectReason::Error(e) => Err(e),
        }
    }

    /// 主机密钥校验（TOFU）：与 known_hosts 中已信任指纹比对。
    /// - 一致：静默放行
    /// - 首次连接 / 指纹变更：记录待确认信息后拒绝握手，由上层发起用户确认，
    ///   确认信任写入库后重试连接即走上一分支
    /// - 库查询失败：fail-closed 拒绝连接（不静默放行未知密钥）
    async fn check_server_key(
        &mut self,
        server_public_key: &russh::keys::PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let pk = server_public_key.public_key();
        let fingerprint = pk.fingerprint(russh::keys::HashAlg::Sha256).to_string();
        let key_type = pk.algorithm().to_string();
        match known_host::lookup(&self.pool, &self.addr, self.port, &key_type).await {
            Ok(Some(saved)) if saved == fingerprint => Ok(true),
            Ok(previous) => {
                *self.pending_key.lock().await = Some(PendingHostKey {
                    key_type,
                    fingerprint,
                    previous,
                });
                Ok(false)
            }
            Err(e) => {
                log::error!(
                    "known_hosts lookup failed for {}:{} (host {}): {e}",
                    self.addr,
                    self.port,
                    self.host_id
                );
                Ok(false)
            }
        }
    }

    /// 认证前服务器横幅（RFC 4252 §5.4）：ssh CLI 会在输密码前显示的欢迎/告警
    /// 文本。多次推送时按顺序拼接。
    async fn auth_banner(
        &mut self,
        banner: &str,
        _session: &mut ClientSession,
    ) -> Result<(), Self::Error> {
        let text = banner.trim_matches('\n').to_string();
        if text.is_empty() {
            return Ok(());
        }
        let mut slot = self.banner_slot.lock().await;
        match slot.as_mut() {
            Some(existing) => {
                existing.push_str("\r\n");
                existing.push_str(&text);
            }
            None => *slot = Some(text),
        }
        Ok(())
    }

    /// 远程端口转发（-R）回连：sshd 收到外部连接后会以这种 channel 通知客户端。
    /// 我们根据 `connected_address:connected_port` 反查 sid 对应的转发规则，
    /// 把 channel 桥接到本地目标地址。
    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: Channel<Msg>,
        connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        _handle: ChannelOpenHandleInner<Msg>,
        _session: &mut ClientSession,
    ) -> Result<(), Self::Error> {
        let sid = self.sid.lock().await.clone();
        let Some(sid) = sid else {
            log::warn!(
                "forwarded-tcpip ignored: handler has no sid (channel={:?})",
                channel.id()
            );
            return Ok(());
        };
        let owner = self.owner.load(Ordering::Acquire);
        if owner == 0 {
            log::warn!("forwarded-tcpip ignored: session has no registered owner");
            return Ok(());
        }
        forward_svc::accept_remote_channel(
            &sid,
            owner,
            connected_address.to_string(),
            connected_port,
            channel,
        )
        .await;
        Ok(())
    }
}

/// 判断 keyboard-interactive 提示是否为"密码式"提示：配合已存密码自动应答，
/// 覆盖 PasswordAuthentication=no、仅开放 keyboard-interactive 的服务器。
/// 只在提示不回显时才调用，验证码（TOTP/验证码/verification code）等
/// 提示均不匹配，不会误吞双因素输入。
fn is_password_prompt(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    t.contains("password") || t.contains("passwd") || t.contains("密码") || t.contains("口令")
}

/// 已建立的 SSH 会话
///
/// `handle` 包在 `AsyncMutex` 里是因为 russh 0.65 的 `Handle` 内含
/// `UnboundedReceiver`（非 `Sync`），跨任务共享必须经互斥保护；其全部公开
/// 方法已是 `&self`，锁不再是为 `&mut self` API 而设。注意锁会跨越一次
/// channel open 的网络往返，同一连接上的开 channel 请求在此串行排队
/// （sysinfo 轮询间隔 1.5s，是当前唯一的高频来源）。
pub struct Session {
    handle: AsyncMutex<Handle<ClientHandler>>,
    sid_slot: Arc<AsyncMutex<Option<String>>>,
    /// 与 ClientHandler 共享；0 表示尚未通过 set_client 注册。
    owner: Arc<AtomicU64>,
    /// 认证横幅暂存槽（与 ClientHandler 共享），建连成功后由 take_banner 取出
    banner_slot: Arc<AsyncMutex<Option<String>>>,
    /// 跳板机会话：目标连接建立在其 direct-tcpip 通道之上，
    /// 必须与目标会话同生命周期（断开目标后一并断开）
    jump: Option<Box<Session>>,
}

impl Session {
    /// 通过主机配置（凭证已解密）建立 SSH 连接。
    ///
    /// 若配置了 `jump_host_id`：先连接跳板机，在其上开 direct-tcpip 通道
    /// 隧道到目标机，再在隧道上完成目标机的 SSH 握手（仅支持一级跳板）。
    pub async fn connect(pool: &DbPool, crypto_key: &[u8; 32], host: &Host) -> AppResult<Self> {
        let Some(jump_id) = host.jump_host_id else {
            return Self::connect_direct(pool, host, &[], noop_stage_reporter()).await;
        };

        let jump_host = host_svc::get_with_credentials(pool, crypto_key, jump_id)
            .await
            .map_err(|e| AppError::Ssh(format!("load jump host {jump_id}: {e}")))?;
        Self::connect_via(pool, &jump_host, host, &[], &[], noop_stage_reporter()).await
    }

    /// 用调用方准备好的（已解密）跳板机配置连接目标主机。
    ///
    /// 终端 WS 在认证失败后的交互式重试中会缓存并原地修改主机凭证，
    /// 需要绕过 [`Session::connect`] 内部的重新加载，故单独暴露此入口。
    /// `jump_kbd` / `kbd_answers` 分别是跳板机与目标机 keyboard-interactive
    /// 提示的按位置应答序列（终端 WS 交互式收集后重连重放），
    /// REST 等非交互调用方传空切片。
    pub async fn connect_prepared(
        pool: &DbPool,
        jump_host: Option<&Host>,
        host: &Host,
        jump_kbd: &[String],
        kbd_answers: &[String],
        progress: &StageReporter<'_>,
    ) -> AppResult<Self> {
        match jump_host {
            Some(j) => Self::connect_via(pool, j, host, jump_kbd, kbd_answers, progress).await,
            None => Self::connect_direct(pool, host, kbd_answers, progress).await,
        }
    }

    /// 经由已解密的跳板机配置连接目标主机（仅支持一级跳板）。
    /// 跳板机与目标机的 keyboard-interactive 应答序列分开传入：
    /// 两台机器都可能要求 2FA/TOTP 交互
    async fn connect_via(
        pool: &DbPool,
        jump_host: &Host,
        host: &Host,
        jump_kbd: &[String],
        kbd_answers: &[String],
        progress: &StageReporter<'_>,
    ) -> AppResult<Self> {
        if jump_host.protocol != "ssh" {
            return Err(AppError::Ssh("jump host must use SSH protocol".into()));
        }

        let port: u16 = host
            .port
            .parse()
            .map_err(|_| AppError::BadRequest(format!("invalid port: {}", host.port)))?;
        let jump_sess = Self::connect_direct(pool, jump_host, jump_kbd, progress).await?;
        // 经跳板机向目标机发起 direct-tcpip 通道，语义上等同目标机的"TCP 连接"阶段
        progress(ConnectStage::Tcp);
        let channel = jump_sess
            .channel_open_direct_tcpip(&host.addr, port, "127.0.0.1", 0)
            .await
            .map_err(|e| {
                // e 已是 AppError::Ssh（含 russh 的 ChannelOpenFailure Debug 文案）。
                // 区分"网关策略拒绝/不认识直通"与"网关连不到目标机"：
                // 前者是菜单式堡垒机的常态（改堡垒机模式），后者查网络与地址
                let msg = e.to_string();
                let hint = if msg.contains("ConnectFailed") {
                    "跳板机无法连通目标机，请检查目标机地址/端口与网络可达性"
                } else {
                    "跳板机拒绝了直连通道请求：菜单式堡垒机通常不支持透明直通，请改用堡垒机模式连接"
                };
                AppError::Ssh(format!("{msg}；{hint}"))
            })?;

        let mut sess =
            Self::connect_stream(pool, host, channel.into_stream(), kbd_answers, progress)
                .await
                .map_err(|e| match e {
                    // 结构化错误（主机密钥确认 / 交互认证 / 密码 / 密钥口令）由
                    // 前端按类型弹窗处理，必须原样透传，不能包进泛化文案
                    AppError::HostKeyVerify { .. }
                    | AppError::KeyboardInteractiveRequired { .. }
                    | AppError::AuthFailed { .. }
                    | AppError::KeyPassphraseRequired { .. } => e,
                    other => AppError::Ssh(format!(
                        "jump tunnel: {other}；跳板机接受了通道但未能完成目标机握手，\
                     多为堡垒机不支持透明直通（请改用堡垒机模式连接）"
                    )),
                })?;
        sess.jump = Some(Box::new(jump_sess));
        Ok(sess)
    }

    /// 直接 TCP 连接目标主机
    async fn connect_direct(
        pool: &DbPool,
        host: &Host,
        kbd_answers: &[String],
        progress: &StageReporter<'_>,
    ) -> AppResult<Self> {
        let port: u16 = host
            .port
            .parse()
            .map_err(|_| AppError::BadRequest(format!("invalid port: {}", host.port)))?;
        let addr = (host.addr.as_str(), port);

        let (handler, sid_slot, pending_key, banner_slot, owner) =
            ClientHandler::new(host.id, host.addr.clone(), port, pool.clone());
        // 手动建 TCP（限时）后再在流上完成 SSH 握手：与 russh client::connect 的
        // 内部流程一致，但能区分"TCP 连不上"与"握手失败"两个阶段并分别限时/上报
        progress(ConnectStage::Tcp);
        let stream =
            match tokio::time::timeout(TCP_CONNECT_TIMEOUT, tokio::net::TcpStream::connect(addr))
                .await
            {
                Ok(Ok(s)) => s,
                Ok(Err(e)) => {
                    log::error!("SSH TCP connect failed for {}:{}: {e}", host.addr, port);
                    return Err(AppError::Ssh(format!("connect: {e}")));
                }
                Err(_) => {
                    log::error!(
                        "SSH TCP connect to {}:{} timed out after {}s",
                        host.addr,
                        port,
                        TCP_CONNECT_TIMEOUT.as_secs()
                    );
                    return Err(AppError::Ssh(format!(
                        "connect: timed out after {}s",
                        TCP_CONNECT_TIMEOUT.as_secs()
                    )));
                }
            };
        progress(ConnectStage::Handshake);
        let result = client::connect_stream(Self::build_config(host), stream, handler).await;
        let mut handle = match result {
            Ok(h) => h,
            Err(e) => {
                log::error!("SSH connect failed for {}:{}: {e:?}", host.addr, port);
                return Err(Self::map_connect_err(e, &pending_key, host, port).await);
            }
        };

        Self::authenticate(&mut handle, host, kbd_answers, progress).await?;

        Ok(Self {
            handle: AsyncMutex::new(handle),
            sid_slot,
            owner,
            banner_slot,
            jump: None,
        })
    }

    /// 在已有流上完成 SSH 握手（跳板机 direct-tcpip 通道）
    async fn connect_stream<R>(
        pool: &DbPool,
        host: &Host,
        stream: R,
        kbd_answers: &[String],
        progress: &StageReporter<'_>,
    ) -> AppResult<Self>
    where
        R: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        let port: u16 = host
            .port
            .parse()
            .map_err(|_| AppError::BadRequest(format!("invalid port: {}", host.port)))?;
        let (handler, sid_slot, pending_key, banner_slot, owner) =
            ClientHandler::new(host.id, host.addr.clone(), port, pool.clone());
        progress(ConnectStage::Handshake);
        let result = client::connect_stream(Self::build_config(host), stream, handler).await;
        let mut handle = match result {
            Ok(h) => h,
            Err(e) => return Err(Self::map_connect_err(e, &pending_key, host, port).await),
        };

        Self::authenticate(&mut handle, host, kbd_answers, progress).await?;

        Ok(Self {
            handle: AsyncMutex::new(handle),
            sid_slot,
            owner,
            banner_slot,
            jump: None,
        })
    }

    /// 握手失败时优先还原"主机密钥待确认"：check_server_key 拒绝密钥后 russh
    /// 以 UnknownKey 终止握手，真正的待确认信息留在 handler 的 pending 槽里
    async fn map_connect_err(
        e: russh::Error,
        pending: &Arc<AsyncMutex<Option<PendingHostKey>>>,
        host: &Host,
        port: u16,
    ) -> AppError {
        if let Some(p) = pending.lock().await.take() {
            return AppError::HostKeyVerify {
                host_id: host.id,
                addr: host.addr.clone(),
                port,
                key_type: p.key_type,
                fingerprint: p.fingerprint,
                previous: p.previous,
            };
        }
        AppError::Ssh(format!("connect: {e}"))
    }

    fn build_config(host: &Host) -> Arc<client::Config> {
        // keepalive 显式禁用（0/负数）时，inactivity 默认值一并禁用：
        // 没有保活回包喂 inactivity 定时器（服务器静默即无入站数据），
        // 120s 兜底会把空闲会话误杀成 InactivityTimeout 自断
        let keepalive_disabled = matches!(host.keepalive_interval, Some(v) if v <= 0);
        Arc::new(client::Config {
            // 语义：null = 未配置（用默认）；0/负数 = 禁用；> 0 = 自定义
            keepalive_interval: match host.keepalive_interval {
                Some(v) if v > 0 => Some(Duration::from_secs(v as u64)),
                Some(_) => None,
                None => Some(Duration::from_secs(30)),
            },
            inactivity_timeout: match host.inactivity_timeout {
                Some(v) if v > 0 => Some(Duration::from_secs(v as u64)),
                Some(_) => None,
                None if keepalive_disabled => None,
                None => Some(Duration::from_secs(120)),
            },
            ..Default::default()
        })
    }

    /// 密码 / 私钥 / keyboard-interactive 认证（先密码后私钥后交互式），失败返回错误
    ///
    /// `kbd_answers` 是 keyboard-interactive 提示的按位置应答序列：终端 WS
    /// 弹窗收集用户输入后带答案重连时重放；REST 等非交互调用方传空切片。
    async fn authenticate(
        handle: &mut Handle<ClientHandler>,
        host: &Host,
        kbd_answers: &[String],
        progress: &StageReporter<'_>,
    ) -> AppResult<()> {
        progress(ConnectStage::Auth);
        // 优先使用密码认证（行为与 demo 保持一致）
        let mut authed = false;
        if let Some(pwd) = host.password.as_deref() {
            if !pwd.is_empty() {
                let res = handle
                    .authenticate_password(&host.username, pwd)
                    .await
                    .map_err(|e| AppError::Ssh(format!("auth password: {e}")))?;
                authed = res.success();
                if !authed {
                    log::info!(
                        "host {} password auth rejected (pending keyboard-interactive retry)",
                        host.id
                    );
                }
            }
        }

        if !authed {
            // 私钥内容：优先使用粘贴的 private_key，否则从 private_key_path 读取文件
            let pk_str = if let Some(pk) = host.private_key.as_deref() {
                if !pk.is_empty() {
                    Some(pk.to_string())
                } else {
                    None
                }
            } else {
                None
            };
            let pk_str = match pk_str {
                Some(s) => Some(s),
                None => {
                    if let Some(path) = host.private_key_path.as_deref() {
                        if !path.is_empty() {
                            Some(std::fs::read_to_string(path).map_err(|e| {
                                AppError::Ssh(format!("read private key file {}: {e}", path))
                            })?)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
            };

            if let Some(pk_str) = pk_str {
                // 带口令的私钥：用已存 passphrase 解码；未设置或口令错误时解码失败，
                // 统一转成结构化错误——终端 WS 据此发起交互式 passphrase 输入
                //（重试次数由调用方限流），其余调用方经 IntoResponse 映射为 401
                let passphrase = host.key_passphrase.as_deref().filter(|s| !s.is_empty());
                let key = match decode_secret_key(&pk_str, passphrase) {
                    Ok(k) => k,
                    Err(e) => {
                        log::debug!("decode private key for host {}: {e}", host.id);
                        return Err(AppError::KeyPassphraseRequired { host_id: host.id });
                    }
                };
                // RSA：hash 传 None 会映射为 legacy ssh-rsa（SHA-1），OpenSSH ≥ 8.8
                // 默认禁用该算法导致认证被拒，须按 server-sig-algs 选 rsa-sha2-*。
                // 非 RSA 密钥忽略该参数，跳过探测以免白等 EXT_INFO（最多 1s）。
                let hash_alg = if key.algorithm().is_rsa() {
                    match handle.best_supported_rsa_hash().await {
                        Ok(supported) => supported.flatten(),
                        Err(e) => {
                            log::debug!("probe server-sig-algs for host {}: {e}", host.id);
                            None
                        }
                    }
                } else {
                    None
                };
                let key = PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg);
                let res = handle
                    .authenticate_publickey(&host.username, key)
                    .await
                    .map_err(|e| AppError::Ssh(format!("auth pubkey: {e}")))?;
                authed = res.success();
                log::info!("host {} pubkey auth success={authed}", host.id);
            }
        }

        if !authed {
            // keyboard-interactive 阶段（RFC 4256）：2FA/TOTP 双因素，以及只开放
            // 该方法的"密码式"服务器（PasswordAuthentication=no）。带重放应答
            // 失败后（典型：TOTP 输错）在同一连接上重新发起一轮不带应答的，
            // 重新收集用户输入；仍失败才回落 AuthFailed 走密码重输
            for attempt in 0..2u8 {
                let replay: &[String] = if attempt == 0 { kbd_answers } else { &[] };
                match Self::try_keyboard_interactive(handle, host, replay).await {
                    Ok(true) => {
                        authed = true;
                        break;
                    }
                    // 重放应答被拒且还有重试机会：清空应答重新发起
                    Ok(false) if attempt == 0 && !kbd_answers.is_empty() => continue,
                    // KeyboardInteractiveRequired（验证码等需用户输入的提示）等
                    // 结构化错误必须原样抛给终端 WS 弹窗收集，吞掉会被误报成
                    // AuthFailed 密码错误
                    Err(e) => return Err(e),
                    _ => break,
                }
            }
        }

        if !authed {
            // 结构化错误：携带主机 id，终端 WS 据此发起交互式重新输入密码；
            // 其余调用方（如独立 SFTP 会话）经 IntoResponse 映射为 401。
            return Err(AppError::AuthFailed { host_id: host.id });
        }
        Ok(())
    }

    /// 发起 keyboard-interactive 认证（RFC 4256）。
    ///
    /// 返回 true = 认证成功；false = 服务器拒绝（可换应答重试）。遇到无法
    /// 就地回答的提示时抛 [`AppError::KeyboardInteractiveRequired`]，由终端
    /// WS 弹窗收集后带答案重连、按位置重放。
    ///
    /// 提示的应答来源按优先级：
    /// 1. `replay` 按位置重放（交互式重试时收集的完整应答序列）
    /// 2. 非回显的密码式提示（password/密码…）自动填已存密码——覆盖禁用
    ///    password 方法、仅留 keyboard-interactive 的服务器
    async fn try_keyboard_interactive(
        handle: &mut Handle<ClientHandler>,
        host: &Host,
        replay: &[String],
    ) -> AppResult<bool> {
        let mut resp = handle
            .authenticate_keyboard_interactive_start(&host.username, None::<String>)
            .await
            .map_err(|e| AppError::Ssh(format!("auth keyboard-interactive: {e}")))?;
        let mut replay_idx = 0usize;
        let mut seen: Vec<KbdPrompt> = Vec::new();
        let mut given: Vec<String> = Vec::new();
        loop {
            match resp {
                KeyboardInteractiveAuthResponse::Success => return Ok(true),
                KeyboardInteractiveAuthResponse::Failure {
                    remaining_methods,
                    partial_success,
                } => {
                    log::info!(
                        "host {} keyboard-interactive rejected: partial_success={partial_success}, remaining={remaining_methods:?}",
                        host.id
                    );
                    return Ok(false);
                }
                KeyboardInteractiveAuthResponse::InfoRequest {
                    name,
                    instructions,
                    prompts,
                } => {
                    log::info!(
                        "host {} keyboard-interactive InfoRequest name={name:?} instructions={instructions:?} prompts={:?}",
                        host.id,
                        prompts
                            .iter()
                            .map(|p| (p.prompt.as_str(), p.echo))
                            .collect::<Vec<_>>()
                    );
                    let mut answers: Vec<String> = Vec::with_capacity(prompts.len());
                    let mut unanswered = false;
                    for p in prompts {
                        let from_replay = replay.get(replay_idx).cloned();
                        let answer = match from_replay {
                            Some(a) => {
                                replay_idx += 1;
                                Some(a)
                            }
                            // 自动应答仅在无重放可用的位置兜底，避免干扰重放序列
                            None if !p.echo && is_password_prompt(&p.prompt) => host
                                .password
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .map(str::to_string),
                            None => None,
                        };
                        match answer {
                            Some(a) => {
                                seen.push(KbdPrompt {
                                    prompt: p.prompt,
                                    echo: p.echo,
                                    answered: true,
                                });
                                // 发往服务器的应答必须与提示一一对应：自动填/
                                // 重放的答案若只记入 given 不进 answers，
                                // respond 会发出 num-prompts=0 的空应答，
                                // OpenSSH 视为协议违规直接断开（RecvError）
                                answers.push(a.clone());
                                given.push(a);
                            }
                            None => {
                                seen.push(KbdPrompt {
                                    prompt: p.prompt,
                                    echo: p.echo,
                                    answered: false,
                                });
                                answers.push(String::new());
                                unanswered = true;
                            }
                        }
                    }
                    if unanswered {
                        // 中止握手抛回终端 WS；given + 新收集的应答拼成下一轮
                        // 重连的完整重放序列
                        log::info!(
                            "host {} keyboard-interactive needs user input: {} answered, {} pending",
                            host.id,
                            given.len(),
                            seen.iter().filter(|p| !p.answered).count()
                        );
                        return Err(AppError::KeyboardInteractiveRequired {
                            host_id: host.id,
                            name,
                            instructions,
                            prompts: seen,
                            given,
                        });
                    }
                    resp = handle
                        .authenticate_keyboard_interactive_respond(answers)
                        .await
                        .map_err(|e| AppError::Ssh(format!("auth keyboard-interactive: {e}")))?;
                }
            }
        }
    }

    /// 当前 Session 的登记代际；set_client 之前为 None。
    pub(crate) fn owner(&self) -> Option<u64> {
        match self.owner.load(Ordering::Acquire) {
            0 => None,
            owner => Some(owner),
        }
    }

    fn require_owner(&self) -> AppResult<u64> {
        self.owner().ok_or_else(|| {
            AppError::Ssh(
                "SSH session must be registered with set_client before opening SFTP".into(),
            )
        })
    }

    /// 把 sid 写入 client handler，使后续远程转发回连能路由到本会话
    pub async fn attach_sid(&self, sid: &str) {
        *self.sid_slot.lock().await = Some(sid.to_string());
    }

    /// 取出认证阶段收到的服务器横幅（取后即清）。无横幅或横幅为空返回 None。
    pub async fn take_banner(&self) -> Option<String> {
        self.banner_slot.lock().await.take()
    }

    /// 远程端口转发请求：让远端 sshd 监听 `bind_addr:bind_port`，
    /// 收到连接后通过 ssh 通道反向打回本地 handler。
    /// `port==0` 时由 sshd 分配，返回实际端口。
    pub async fn request_tcpip_forward(&self, bind_addr: &str, bind_port: u16) -> AppResult<u16> {
        let actual = self
            .handle
            .lock()
            .await
            .tcpip_forward(bind_addr.to_string(), bind_port as u32)
            .await
            .map_err(|e| AppError::Ssh(format!("tcpip_forward: {e}")))?;
        Ok(if bind_port == 0 {
            actual as u16
        } else {
            bind_port
        })
    }

    /// 取消远程端口转发
    pub async fn cancel_tcpip_forward(&self, bind_addr: &str, bind_port: u16) -> AppResult<()> {
        self.handle
            .lock()
            .await
            .cancel_tcpip_forward(bind_addr.to_string(), bind_port as u32)
            .await
            .map_err(|e| AppError::Ssh(format!("cancel_tcpip_forward: {e}")))?;
        Ok(())
    }

    /// 打开 direct-tcpip 通道（本地转发 -L / 动态转发 -D 用）
    pub async fn channel_open_direct_tcpip(
        &self,
        host: &str,
        port: u16,
        originator: &str,
        originator_port: u16,
    ) -> AppResult<Channel<Msg>> {
        self.handle
            .lock()
            .await
            .channel_open_direct_tcpip(
                host.to_string(),
                port as u32,
                originator.to_string(),
                originator_port as u32,
            )
            .await
            .map_err(|e| AppError::Ssh(format!("direct_tcpip: {e}")))
    }

    /// 打开普通 session channel（终端 / 命令执行 / SFTP 子系统）
    pub async fn channel_open_session(&self) -> AppResult<Channel<Msg>> {
        self.handle
            .lock()
            .await
            .channel_open_session()
            .await
            .map_err(|e| AppError::Ssh(format!("open channel: {e}")))
    }

    /// 复用会话前的连接探活：开一个通道立即关闭，确认 SSH 连接仍可用。
    ///
    /// 只验证连通性、**不执行任何命令**——避免把已断开的陈旧会话当成可用会话
    /// 交给调用方，也避免用「重跑命令」这种有副作用的方式探测。带硬超时，
    /// 对端无响应时快速失败。
    pub async fn probe(&self) -> AppResult<()> {
        const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
        tokio::time::timeout(PROBE_TIMEOUT, async {
            let ch = self.channel_open_session().await?;
            let _ = ch.close().await;
            Ok::<(), AppError>(())
        })
        .await
        .map_err(|_| AppError::Ssh(format!("session probe timed out after {PROBE_TIMEOUT:?}")))?
    }

    /// 执行远程命令，返回完整 stdout/stderr/exit_status
    pub async fn execute(&self, command: &str) -> AppResult<CommandExecutedResult> {
        let mut ch = self.channel_open_session().await?;

        ch.exec(true, command)
            .await
            .map_err(|e| AppError::Ssh(format!("exec: {e}")))?;

        Self::read_channel_result(&mut ch).await
    }

    /// 带总超时的执行：Agent 接口用（`execute` 本身不设上限，命令挂死会永久占住调用）。
    ///
    /// `timed_out = true` 时输出可能不完整、退出码可能缺失，且**远端进程仍在运行**
    /// ——exec 通道无法取消已启动的进程，调用方必须把该状态如实告知使用者，
    /// 不能当作命令失败去重跑。
    pub async fn execute_with_timeout(
        &self,
        command: &str,
        timeout: Duration,
    ) -> AppResult<TimedExecResult> {
        let mut ch = self.channel_open_session().await?;

        ch.exec(true, command)
            .await
            .map_err(|e| AppError::Ssh(format!("exec: {e}")))?;

        let deadline = tokio::time::Instant::now() + timeout;
        let mut acc = CommandResultAccumulator::default();
        let mut eof_deadline: Option<tokio::time::Instant> = None;
        let mut timed_out = false;

        loop {
            // EOF 后的宽限与总超时取先到者
            let wait_until = match eof_deadline {
                Some(d) => d.min(deadline),
                None => deadline,
            };
            let next = match tokio::time::timeout_at(wait_until, ch.wait()).await {
                Ok(next) => next,
                Err(_) => {
                    timed_out = tokio::time::Instant::now() >= deadline;
                    break;
                }
            };
            match next {
                Some(ChannelMsg::Data { ref data }) => acc.push_stdout(data)?,
                Some(ChannelMsg::ExtendedData { ref data, ext: 1 }) => acc.push_stderr(data)?,
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    acc.exit_status = Some(exit_status);
                }
                Some(ChannelMsg::ExitSignal {
                    ref signal_name,
                    ref error_message,
                    ..
                }) => {
                    return Err(command_exit_signal_error(
                        &format!("{signal_name:?}"),
                        error_message,
                    ));
                }
                Some(ChannelMsg::Eof) => {
                    if !acc.saw_eof {
                        acc.saw_eof = true;
                        eof_deadline = Some(tokio::time::Instant::now() + EXEC_EOF_GRACE);
                    }
                }
                Some(ChannelMsg::Close) => {
                    acc.saw_close = true;
                    break;
                }
                Some(_) => {}
                None => break,
            }
        }

        if timed_out {
            // 显式关闭通道：直接丢 future 会让通道悬在连接上不释放
            let _ = ch.close().await;
            return Ok(TimedExecResult {
                stdout: String::from_utf8_lossy(&acc.stdout).to_string(),
                stderr: String::from_utf8_lossy(&acc.stderr).to_string(),
                exit_status: acc.exit_status,
                timed_out: true,
            });
        }

        let finished = acc.finish()?;
        Ok(TimedExecResult {
            stdout: finished.stdout,
            stderr: finished.stderr,
            exit_status: Some(finished.exit_status),
            timed_out: false,
        })
    }

    /// 以提权身份执行命令：exec `sudo [-u user] -S -p '' <command>`，密码
    /// 先写一行到 stdin（`sudo -S` 从 stdin 读）。`command` 需已由调用方
    /// 完成整体 shell 引用（通常为 `sh -c <脚本>`）。`user` 非 None/root 时
    /// 以 `sudo -u <user>` 切换到指定用户执行。sudo 验证失败会往 stderr
    /// 写原因并以非零码退出，交由调用方按结果报错。
    pub async fn execute_sudo(
        &self,
        command: &str,
        password: &str,
        user: Option<&str>,
    ) -> AppResult<CommandExecutedResult> {
        let mut ch = self.channel_open_session().await?;
        let cmd = format!("sudo -S -p ''{} {command}", sudo_user_opt(user));
        ch.exec(true, cmd.as_str())
            .await
            .map_err(|e| AppError::Ssh(format!("exec sudo: {e}")))?;
        let mut line = password.to_string();
        line.push('\n');
        ch.data(line.as_bytes())
            .await
            .map_err(|e| AppError::Ssh(format!("send sudo password: {e}")))?;
        Self::read_channel_result(&mut ch).await
    }

    /// 读干 channel，聚合有上限的 stdout/stderr，并保留真实退出语义。
    /// 不设置命令总超时；仅在收到 EOF 后用 5s 宽限等待迟到的 exit-status/Close。
    async fn read_channel_result(ch: &mut Channel<Msg>) -> AppResult<CommandExecutedResult> {
        let mut acc = CommandResultAccumulator::default();
        let mut eof_deadline = None;

        loop {
            let next = match eof_deadline {
                Some(deadline) => match tokio::time::timeout_at(deadline, ch.wait()).await {
                    Ok(next) => next,
                    Err(_) => return acc.finish(),
                },
                None => ch.wait().await,
            };
            match next {
                Some(ChannelMsg::Data { ref data }) => acc.push_stdout(data)?,
                Some(ChannelMsg::ExtendedData { ref data, ext: 1 }) => acc.push_stderr(data)?,
                Some(ChannelMsg::ExitStatus { exit_status }) => {
                    acc.exit_status = Some(exit_status);
                }
                Some(ChannelMsg::ExitSignal {
                    ref signal_name,
                    ref error_message,
                    ..
                }) => {
                    return Err(command_exit_signal_error(
                        &format!("{signal_name:?}"),
                        error_message,
                    ));
                }
                Some(ChannelMsg::Eof) => {
                    if !acc.saw_eof {
                        acc.saw_eof = true;
                        eof_deadline = Some(tokio::time::Instant::now() + EXEC_EOF_GRACE);
                    }
                }
                Some(ChannelMsg::Close) => {
                    acc.saw_close = true;
                    return acc.finish();
                }
                Some(_) => {}
                None => return acc.finish(),
            }
        }
    }

    /// 在该会话上打开 sftp 子通道并保存到 sid 映射
    ///
    /// subsystem 应答 + SFTP INIT 握手带硬超时（见 [`SFTP_OPEN_TIMEOUT`]）。
    pub async fn open_sftp(&self, sid: &str) -> AppResult<Arc<SftpSession>> {
        self.open_sftp_owned(sid, self.require_owner()?).await
    }

    /// 只有 sid 当前仍登记为同一 owner、且指向本 Session 时才提交新 SFTP 状态。
    pub async fn open_sftp_owned(&self, sid: &str, owner: u64) -> AppResult<Arc<SftpSession>> {
        self.ensure_owner(sid, owner).await?;
        let channel = self.channel_open_session().await?;
        let opened = tokio::time::timeout(SFTP_OPEN_TIMEOUT, async {
            channel
                .request_subsystem(true, "sftp")
                .await
                .map_err(|e| sftp_svc::sftp_err("request subsystem", e))?;
            SftpSession::new_with_config(channel.into_stream(), sftp_client_config())
                .await
                .map_err(|e| sftp_svc::sftp_err("init", e))
        })
        .await;
        let sftp = match opened {
            Ok(inner) => inner?,
            Err(_) => {
                return Err(sftp_svc::sftp_err(
                    "subsystem/init",
                    format!(
                        "no response within {SFTP_OPEN_TIMEOUT:?}; \
                         server may not support sftp (appliance?)"
                    ),
                ));
            }
        };
        let arc = Arc::new(sftp);
        self.commit_sftp(sid, owner, arc.clone(), false, None, None)
            .await?;
        Ok(arc)
    }

    async fn ensure_owner(&self, sid: &str, owner: u64) -> AppResult<()> {
        let clients = SSH_CLIENT_MAP.read().await;
        match clients.get(sid) {
            Some(entry)
                if entry.owner == owner && std::ptr::eq(Arc::as_ptr(&entry.value), self) =>
            {
                Ok(())
            }
            _ => Err(AppError::Conflict(format!(
                "stale SSH session owner {owner} for sid {sid}"
            ))),
        }
    }

    async fn commit_sftp(
        &self,
        sid: &str,
        owner: u64,
        session: Arc<SftpSession>,
        elevated: bool,
        elevate_user: Option<String>,
        sudo_password: Option<String>,
    ) -> AppResult<()> {
        // 持有 client 读锁直到 SFTP 状态提交完成：set_client 必须等待，
        // 因而旧代不可能在新 client 已登记后再写入 SFTP 状态。
        let clients = SSH_CLIENT_MAP.read().await;
        match clients.get(sid) {
            Some(entry)
                if entry.owner == owner && std::ptr::eq(Arc::as_ptr(&entry.value), self) => {}
            _ => {
                return Err(AppError::Conflict(format!(
                    "stale SSH session owner {owner} for sid {sid}"
                )));
            }
        }
        SFTP_STATE_MAP.write().await.insert(
            sid.to_string(),
            Owned {
                owner,
                value: SftpState {
                    session,
                    elevated,
                    sudo_password,
                    elevate_user,
                },
            },
        );
        Ok(())
    }

    /// 以 sudo 提权打开 sftp 会话（临时提权）：不走 request_subsystem（sshd 会以
    /// 登录用户身份拉起 sftp-server，SFTP 协议本身无提权概念），改为 exec
    /// `sudo <sftp-server>` 让 sftp-server 以 root 运行，SFTP 协议流原样走
    /// channel stdin/stdout。`user` 非 None/root 时以 `sudo -u <user>` 切换到
    /// 指定用户运行（以该用户身份浏览/操作文件）。
    ///
    /// 流程：探测远端 sftp-server 二进制路径（`path_override` 非空时直接采用，
    /// 跳过探测）-> 探测 NOPASSWD（`sudo -n true`）-> 直接 exec，或
    /// `sudo -S -p ''` 启动后从 stdin 喂一行密码。sudo 拒绝（密码错 / 不在
    /// sudoers / 目标用户不存在或无权）会在 stderr 输出原因并快速退出，
    /// 据此报错；静默放行即进入 sftp 协议握手。
    pub async fn open_sftp_elevated(
        &self,
        sid: &str,
        password: Option<&str>,
        user: Option<&str>,
        path_override: Option<&str>,
    ) -> AppResult<Arc<SftpSession>> {
        self.open_sftp_elevated_owned(sid, password, user, path_override, self.require_owner()?)
            .await
    }

    /// owner 匹配的提权提交入口，供终端后台 warm/re-elevate 任务使用。
    pub async fn open_sftp_elevated_owned(
        &self,
        sid: &str,
        password: Option<&str>,
        user: Option<&str>,
        path_override: Option<&str>,
        owner: u64,
    ) -> AppResult<Arc<SftpSession>> {
        self.ensure_owner(sid, owner).await?;
        let user = user.map(str::trim).filter(|s| !s.is_empty());
        let path = match path_override.map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => p.to_string(),
            None => {
                // 探测带硬超时：堡垒机等对 exec 不回应的设备上 execute 会永久
                // 挂起；超时按探测失败处理（复用同文案触发前端手动填路径弹窗）
                let detect = tokio::time::timeout(
                    SFTP_ELEVATE_DETECT_TIMEOUT,
                    self.execute(&format!("sh -c {}", sftp_svc::sh_quote(SFTP_SERVER_DETECT))),
                )
                .await;
                let detect = match detect {
                    Ok(r) => r.map_err(|e| AppError::Ssh(format!("elevate detect: {e}")))?,
                    Err(_) => {
                        return Err(AppError::BadRequest(
                            "sftp-server binary not found on remote host \
                             (detection timed out; the host may not respond to exec)"
                                .into(),
                        ));
                    }
                };
                let path = detect.stdout.trim().to_string();
                if detect.exit_status != 0 || path.is_empty() {
                    return Err(AppError::BadRequest(
                        "sftp-server binary not found on remote host; \
                         the host may only support internal-sftp, or the binary \
                         lives at a non-standard path"
                            .into(),
                    ));
                }
                path
            }
        };

        let nopasswd = probe_nopasswd(self).await;
        log::info!(
            "[{sid}] sftp elevate: server={path} user={} nopasswd={nopasswd}",
            user.unwrap_or("root")
        );

        // NOPASSWD 时绝不走喂密码分支：sudo 不读 stdin，密码行会残留在
        // channel 里被 sftp-server 当作 SFTP 协议流的首字节，握手必然失败
        let result = match (nopasswd, password.filter(|p| !p.is_empty())) {
            (true, _) => {
                let cmd = sudo_sftp_cmd(&path, user, false);
                self.open_sftp_via(sid, &cmd, None, user).await
            }
            (false, Some(pwd)) => {
                let cmd = sudo_sftp_cmd(&path, user, true);
                self.open_sftp_via(sid, &cmd, Some(pwd), user).await
            }
            (false, None) => Err(AppError::BadRequest("ELEVATE_PASSWORD_REQUIRED".into())),
        };
        match result {
            Ok(arc) => {
                // 会话、提权标记、目标用户与密码作为同一 owner 状态一次提交。
                self.commit_sftp(
                    sid,
                    owner,
                    arc.clone(),
                    true,
                    Some(user.unwrap_or("root").to_string()),
                    password.filter(|p| !p.is_empty()).map(str::to_string),
                )
                .await?;
                Ok(arc)
            }
            Err(e) => Err(e),
        }
    }

    /// exec 一条"最终 exec sftp-server"的命令并完成 SFTP 握手。
    /// `password` 非空时先写一行到 stdin（`sudo -S` 从 stdin 读密码）。
    /// `user` 是提权目标用户，仅用于提权自检策略。
    async fn open_sftp_via(
        &self,
        sid: &str,
        cmd: &str,
        password: Option<&str>,
        user: Option<&str>,
    ) -> AppResult<Arc<SftpSession>> {
        let mut channel = self.channel_open_session().await?;
        channel
            .exec(true, cmd)
            .await
            .map_err(|e| AppError::Ssh(format!("elevate exec: {e}")))?;
        if let Some(pwd) = password {
            let mut line = pwd.to_string();
            line.push('\n');
            channel
                .data(line.as_bytes())
                .await
                .map_err(|e| AppError::Ssh(format!("send sudo password: {e}")))?;
        }
        // sudo 验证失败会往 stderr 写原因并退出（ExitStatus/Close 很快到达）；
        // 成功则静默放行进入 sftp-server，被动等 INIT、无输出 —— 超时即成功。
        // 密码错误时 sudo -S 会再提示（"Sorry, try again"）并继续等下一行输入，
        // 此时绝不能放行进 sftp 握手（协议字节会被 sudo 当密码吞掉，双方互等），
        // 必须立即报错。拒绝类错误统一 BadRequest（400）：都是凭证/sudoers
        // 层面用户可纠正的问题，tower_http 只对 5xx 记 ERROR。
        let mut stderr: Vec<u8> = Vec::new();
        loop {
            match tokio::time::timeout(Duration::from_millis(1500), channel.wait()).await {
                Err(_) => break,
                Ok(Some(ChannelMsg::ExtendedData { ref data, ext: 1 })) => {
                    stderr.extend_from_slice(data);
                    let text = String::from_utf8_lossy(&stderr).to_ascii_lowercase();
                    if text.contains("sorry, try again")
                        || text.contains("incorrect password")
                        || text.contains("no password was provided")
                    {
                        return Err(AppError::BadRequest(
                            "sudo rejected: incorrect password".into(),
                        ));
                    }
                }
                Ok(Some(ChannelMsg::ExitStatus { exit_status })) => {
                    return Err(AppError::BadRequest(format!(
                        "sudo rejected: {}",
                        stderr_detail(&stderr, exit_status)
                    )));
                }
                Ok(Some(ChannelMsg::Close)) | Ok(Some(ChannelMsg::Eof)) => {
                    return Err(AppError::BadRequest(format!(
                        "sudo rejected: {}",
                        stderr_detail(&stderr, 0)
                    )));
                }
                Ok(Some(_)) => {}
                Ok(None) => {
                    return Err(AppError::BadRequest(
                        "sudo rejected: sftp channel closed during elevate".into(),
                    ));
                }
            }
        }
        let sftp = SftpSession::new_with_config(channel.into_stream(), sftp_client_config())
            .await
            .map_err(|e| {
                log::warn!("[{sid}] sftp elevate: handshake failed after sudo: {e}");
                sftp_svc::sftp_err("elevated init", e)
            })?;

        // 提权自检。root 目标：应能以 READ 打开 /root（各发行版均为 700，仅
        // root 可读），报 permission denied 说明会话实际不是 root（提权未生效）；
        // 目录不存在（macOS 为 /var/root 等非标准布局）则跳过判定不阻塞。
        // 非 root 目标：以 /proc/self 的属主校验有效 uid 已离开 root（Linux；
        // 无 /proc 的平台跳过判定不阻塞）。
        if user.is_none() || user == Some("root") {
            match sftp
                .open_with_flags("/root", russh_sftp::protocol::OpenFlags::READ)
                .await
            {
                Ok(_) => {}
                Err(e) => {
                    let msg = e.to_string().to_lowercase();
                    if msg.contains("permission") || msg.contains("denied") {
                        return Err(AppError::Ssh(
                            "elevation self-check failed: sftp session is not running as root"
                                .into(),
                        ));
                    }
                }
            }
        } else if let Ok(m) = sftp.metadata("/proc/self").await {
            if m.uid == Some(0) {
                return Err(AppError::Ssh(
                    "elevation self-check failed: sftp session still runs as root, \
                     target user switch did not take effect"
                        .into(),
                ));
            }
        }

        // 提交统一由 open_sftp_elevated_owned 完成，避免自检成功但 owner 已更替时
        // 留下半个提权状态。
        Ok(Arc::new(sftp))
    }

    pub async fn disconnect(&self) {
        let _ = self
            .handle
            .lock()
            .await
            .disconnect(Disconnect::ByApplication, "bye", "en")
            .await;
        if let Some(jump) = &self.jump {
            // Box::pin 打断递归 future（jump 实际只有一层）
            Box::pin(jump.disconnect()).await;
        }
    }
}

/// 注册 sid -> SSH session，并清理被替换代际持有的转发和连接。
pub async fn set_client(sid: String, sess: Arc<Session>, owner: u64) {
    sess.owner.store(owner, Ordering::Release);
    let previous = SSH_CLIENT_MAP.write().await.insert(
        sid.clone(),
        Owned {
            owner,
            value: Arc::clone(&sess),
        },
    );
    if let Some(previous) = previous {
        if previous.owner == owner && Arc::ptr_eq(&previous.value, &sess) {
            return;
        }
        // 旧 WS 随后的 remove_owned 会因 owner 不匹配而完全无副作用；
        // 因此这里必须主动回收被替换代际的转发和 SSH 连接。
        let forwards = forward_svc::take_if_owner(&sid, previous.owner).await;
        if let Some(manager) = forwards {
            manager.shutdown_all().await;
        }
        previous.value.disconnect().await;
    }
}

/// 获取 sid 对应的 SSH session（用于执行命令）
pub async fn get_client(sid: &str) -> AppResult<Arc<Session>> {
    SSH_CLIENT_MAP
        .read()
        .await
        .get(sid)
        .map(|entry| Arc::clone(&entry.value))
        .ok_or_else(|| AppError::NotFound(format!("ssh session {sid}")))
}

/// 获取当前 SSH owner 对应的 SFTP 子会话；重连 warm 前的旧代 SFTP 不可操作。
pub async fn get_sftp(sid: &str) -> AppResult<Arc<SftpSession>> {
    let clients = SSH_CLIENT_MAP.read().await;
    let client = clients
        .get(sid)
        .ok_or_else(|| AppError::NotFound(format!("ssh session {sid}")))?;
    let session = SFTP_STATE_MAP
        .read()
        .await
        .get(sid)
        .filter(|entry| entry.owner == client.owner)
        .map(|entry| Arc::clone(&entry.value.session))
        .ok_or_else(|| AppError::NotFound(format!("sftp session {sid}")))?;
    Ok(session)
}

/// 该 sid 最后提交的 SFTP 会话是否为提权会话；终端重连 warm 需要读取旧代状态。
pub async fn get_sftp_elevated(sid: &str) -> bool {
    SFTP_STATE_MAP
        .read()
        .await
        .get(sid)
        .is_some_and(|entry| entry.value.elevated)
}

/// 该 sid 最后提交的 SFTP 提权目标用户（"root"=常规提权）。
pub async fn get_sftp_elevate_user(sid: &str) -> Option<String> {
    SFTP_STATE_MAP
        .read()
        .await
        .get(sid)
        .and_then(|entry| entry.value.elevate_user.clone())
}

/// SFTP 面板的 shell 类操作（du / 压缩 / 解压）统一入口：按 sid 的 SFTP
/// 提权状态决定是否提权执行；提权会话跟随其目标用户（root 或 sudo -u 用户）。
pub async fn execute_for_sftp(
    sid: &str,
    command: &str,
    password: Option<&str>,
) -> AppResult<CommandExecutedResult> {
    let client = get_client(sid).await?;
    let owner = client
        .owner()
        .ok_or_else(|| AppError::Conflict(format!("unregistered SSH session {sid}")))?;
    let (elevated, elevate_user, cached_password) = {
        let states = SFTP_STATE_MAP.read().await;
        let entry = states
            .get(sid)
            .filter(|entry| entry.owner == owner)
            .ok_or_else(|| AppError::NotFound(format!("sftp session {sid}")))?;
        (
            entry.value.elevated,
            entry.value.elevate_user.clone(),
            entry.value.sudo_password.clone(),
        )
    };
    if !elevated {
        return client.execute(command).await;
    }

    let elevate_user = elevate_user.filter(|u| u != "root");
    let user = elevate_user.as_deref();
    let wrapped = format!("sh -c {}", sftp_svc::sh_quote(command));
    if let Some(pwd) = password.filter(|p| !p.is_empty()) {
        // 仅更新同代状态；旧请求不能把密码写进新代。
        let mut states = SFTP_STATE_MAP.write().await;
        let entry = states
            .get_mut(sid)
            .filter(|entry| entry.owner == owner && entry.value.elevated)
            .ok_or_else(|| AppError::Conflict(format!("stale SFTP session {sid}")))?;
        entry.value.sudo_password = Some(pwd.to_string());
        drop(states);
        return client.execute_sudo(&wrapped, pwd, user).await;
    }
    if let Some(pwd) = cached_password {
        return client.execute_sudo(&wrapped, &pwd, user).await;
    }
    if probe_nopasswd(&client).await {
        client
            .execute(&format!("sudo -n{} {wrapped}", sudo_user_opt(user)))
            .await
    } else {
        Err(AppError::BadRequest("ELEVATE_PASSWORD_REQUIRED".into()))
    }
}

/// 原子替换终端 sender/output/completion。同 sid 重连复用同一把收集锁，
/// 让跨越旧新 owner 的请求仍然串行；无效 sid 不产生任何条目。
pub async fn set_terminal_channels(
    sid: &str,
    sender: mpsc::UnboundedSender<String>,
    output: broadcast::Sender<String>,
    owner: u64,
    meta: TerminalMeta,
) {
    let mut states = TERMINAL_STATE_MAP.write().await;
    let collect_lock = states
        .get(sid)
        .map(|entry| Arc::clone(&entry.value.collect_lock))
        .unwrap_or_else(|| Arc::new(AsyncMutex::new(())));
    states.insert(
        sid.to_string(),
        Owned {
            owner,
            value: TerminalState {
                sender,
                output,
                completion: CompletionMode::None,
                collect_lock,
                meta,
            },
        },
    );
}

/// 取终端会话元数据与完成信号模式；sid 未注册返回 `None`
pub async fn get_terminal_state(sid: &str) -> Option<(TerminalMeta, CompletionMode)> {
    TERMINAL_STATE_MAP
        .read()
        .await
        .get(sid)
        .map(|entry| (entry.value.meta, entry.value.completion))
}

/// 列出全部已注册的终端会话（sid + 元数据 + 完成模式），供 Agent 侧列举
pub async fn list_terminal_sessions() -> Vec<(String, TerminalMeta, CompletionMode)> {
    TERMINAL_STATE_MAP
        .read()
        .await
        .iter()
        .map(|(sid, entry)| (sid.clone(), entry.value.meta, entry.value.completion))
        .collect()
}

/// 获取终端会话的命令注入通道
pub async fn get_terminal_sender(sid: &str) -> AppResult<mpsc::UnboundedSender<String>> {
    TERMINAL_STATE_MAP
        .read()
        .await
        .get(sid)
        .map(|entry| entry.value.sender.clone())
        .ok_or_else(|| AppError::NotFound(format!("terminal sender {sid}")))
}

/// 获取终端会话的输出广播通道
pub async fn get_terminal_output(sid: &str) -> AppResult<broadcast::Sender<String>> {
    TERMINAL_STATE_MAP
        .read()
        .await
        .get(sid)
        .map(|entry| entry.value.output.clone())
        .ok_or_else(|| AppError::NotFound(format!("terminal output {sid}")))
}

/// 仅在同 owner 的有效终端通道上登记完成信号模式；旧任务晚到直接忽略。
pub async fn set_terminal_completion(sid: &str, mode: CompletionMode, owner: u64) {
    let mut states = TERMINAL_STATE_MAP.write().await;
    if let Some(entry) = states.get_mut(sid).filter(|entry| entry.owner == owner) {
        entry.value.completion = mode;
    }
}

/// 查询会话的完成信号模式；未登记视为 [`CompletionMode::None`]
pub async fn get_terminal_completion(sid: &str) -> CompletionMode {
    TERMINAL_STATE_MAP
        .read()
        .await
        .get(sid)
        .map(|entry| entry.value.completion)
        .unwrap_or(CompletionMode::None)
}

/// 取有效终端通道随注册创建的收集锁；无效 sid 返回错误且绝不插入新锁。
pub async fn acquire_collect_lock(sid: &str) -> AppResult<Arc<AsyncMutex<()>>> {
    TERMINAL_STATE_MAP
        .read()
        .await
        .get(sid)
        .map(|entry| Arc::clone(&entry.value.collect_lock))
        .ok_or_else(|| AppError::NotFound(format!("terminal channels {sid}")))
}

/// 仅清理 owner 匹配的终端通道；不匹配时完全无副作用。
pub async fn remove_terminal_channels(sid: &str, owner: u64) {
    let detached = take_if_owner(&mut *TERMINAL_STATE_MAP.write().await, sid, owner);
    drop(detached);
}

/// 条件释放一次 SSH 连接。owner 不匹配或 client 已不存在时完全无副作用。
pub async fn remove_owned(sid: &str, owner: u64) {
    // client 是 SSH 代际清理的门槛；比较与摘除在同一个写锁临界区完成。
    let detached_client = take_if_owner(&mut *SSH_CLIENT_MAP.write().await, sid, owner);
    let Some(detached_client) = detached_client else {
        return;
    };

    // 先摘除所有匹配资源，再于锁外执行取消转发和断连，旧 WS 无法删除新代。
    let detached_forwards = forward_svc::take_if_owner(sid, owner).await;
    let detached_terminal = take_if_owner(&mut *TERMINAL_STATE_MAP.write().await, sid, owner);
    let detached_sftp = take_if_owner(&mut *SFTP_STATE_MAP.write().await, sid, owner);
    drop(detached_terminal);
    drop(detached_sftp);

    if let Some(manager) = detached_forwards {
        manager.shutdown_all().await;
    }
    detached_client.value.disconnect().await;
}

/// 无条件释放 sid 关联资源，仅供显式 REST close 使用。
pub async fn remove(sid: &str) {
    // 先让新 create 无法取得 client，再摘除当前代转发，缩小 create/remove 竞态。
    let detached_client = SSH_CLIENT_MAP.write().await.remove(sid);
    forward_svc::shutdown_for(sid).await;
    TERMINAL_STATE_MAP.write().await.remove(sid);
    SFTP_STATE_MAP.write().await.remove(sid);
    if let Some(client) = detached_client {
        client.value.disconnect().await;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use super::{
        command_exit_signal_error, is_password_prompt, new_session_owner, sudo_sftp_cmd,
        take_if_owner, CommandResultAccumulator, Owned, TerminalMeta, EXEC_STDERR_LIMIT,
        EXEC_STDOUT_LIMIT,
    };
    use tokio::sync::{broadcast, mpsc};

    #[test]
    fn matches_password_prompts() {
        assert!(is_password_prompt("Password:"));
        assert!(is_password_prompt("Please enter your password:"));
        assert!(is_password_prompt("passwd:"));
        assert!(is_password_prompt("请输入密码："));
        assert!(is_password_prompt("口令:"));
    }

    #[test]
    fn does_not_match_2fa_prompts() {
        assert!(!is_password_prompt(
            "Please enter the verification code(TOTP):"
        ));
        assert!(!is_password_prompt("Verification code:"));
        assert!(!is_password_prompt("请输入验证码："));
        assert!(!is_password_prompt("Token:"));
    }

    #[test]
    fn session_owners_are_globally_unique() {
        let owners: HashSet<u64> = (0..1024).map(|_| new_session_owner()).collect();
        assert_eq!(owners.len(), 1024);
        assert!(!owners.contains(&0));
    }

    #[test]
    fn owned_take_mismatches_have_no_side_effects() {
        let mut map = HashMap::new();
        map.insert(
            "sid".to_string(),
            Owned {
                owner: 2,
                value: "new",
            },
        );

        assert!(take_if_owner(&mut map, "sid", 1).is_none());
        assert_eq!(map.get("sid").map(|entry| entry.value), Some("new"));

        let detached = take_if_owner(&mut map, "sid", 2).expect("matching owner detaches");
        assert_eq!(detached.value, "new");
        assert!(map.is_empty());
    }

    #[tokio::test]
    async fn collect_lock_follows_owned_channel_registration() {
        let sid = format!("owner-test-{}", new_session_owner());
        assert!(super::acquire_collect_lock(&sid).await.is_err());

        let (sender, _receiver) = mpsc::unbounded_channel();
        let (output, _) = broadcast::channel(1);
        super::set_terminal_channels(
            &sid,
            sender,
            output,
            7,
            TerminalMeta {
                kind: "ssh",
                host_id: Some(1),
            },
        )
        .await;
        let first = super::acquire_collect_lock(&sid).await.unwrap();
        let second = super::acquire_collect_lock(&sid).await.unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &second));

        // 同 sid 换代仍复用收集锁，旧请求与新请求不能并行收集输出。
        let (sender, _receiver) = mpsc::unbounded_channel();
        let (output, _) = broadcast::channel(1);
        super::set_terminal_channels(
            &sid,
            sender,
            output,
            8,
            TerminalMeta {
                kind: "ssh",
                host_id: Some(1),
            },
        )
        .await;
        let next_generation = super::acquire_collect_lock(&sid).await.unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &next_generation));

        super::remove_terminal_channels(&sid, 7).await;
        assert!(super::acquire_collect_lock(&sid).await.is_ok());
        super::remove_terminal_channels(&sid, 8).await;
        assert!(super::acquire_collect_lock(&sid).await.is_err());
    }

    #[test]
    fn command_output_limits_are_independent() {
        let mut acc = CommandResultAccumulator::default();
        acc.push_stdout(&vec![b'o'; EXEC_STDOUT_LIMIT]).unwrap();
        assert!(acc.push_stdout(b"x").is_err());
        acc.push_stderr(b"stderr still accepted").unwrap();

        let mut acc = CommandResultAccumulator::default();
        acc.push_stderr(&vec![b'e'; EXEC_STDERR_LIMIT]).unwrap();
        assert!(acc.push_stderr(b"x").is_err());
        acc.push_stdout(b"stdout still accepted").unwrap();
    }

    #[test]
    fn command_finish_distinguishes_clean_and_abnormal_endings() {
        let acc = CommandResultAccumulator {
            saw_close: true,
            ..Default::default()
        };
        assert_eq!(acc.finish().unwrap().exit_status, 0);

        let acc = CommandResultAccumulator {
            saw_eof: true,
            ..Default::default()
        };
        assert_eq!(acc.finish().unwrap().exit_status, 0);

        assert!(CommandResultAccumulator::default().finish().is_err());

        let acc = CommandResultAccumulator {
            exit_status: Some(23),
            ..Default::default()
        };
        assert_eq!(acc.finish().unwrap().exit_status, 23);
    }

    #[test]
    fn exit_signal_is_never_a_success_result() {
        let error = command_exit_signal_error("TERM", "terminated");
        assert!(error.to_string().contains("signal TERM"));
        assert!(error.to_string().contains("terminated"));
    }

    #[test]
    fn builds_sudo_sftp_commands() {
        // 不喂密码的分支带 -n：sudoers 要求密码时立即失败而非等输入
        assert_eq!(
            sudo_sftp_cmd("/usr/lib/sftp-server", None, false),
            "sudo -n '/usr/lib/sftp-server'"
        );
        // root 目标不带 -u，与历史命令保持一致
        assert_eq!(
            sudo_sftp_cmd("/usr/lib/sftp-server", Some("root"), true),
            "sudo -S -p '' '/usr/lib/sftp-server'"
        );
        assert_eq!(
            sudo_sftp_cmd("/usr/lib/openssh/sftp-server", Some("www-data"), true),
            "sudo -S -p '' -u 'www-data' '/usr/lib/openssh/sftp-server'"
        );
        // 用户名整体单引号转义，防注入
        assert_eq!(
            sudo_sftp_cmd("/p", Some("a'; b"), false),
            "sudo -n -u 'a'\\''; b' '/p'"
        );
    }
}
