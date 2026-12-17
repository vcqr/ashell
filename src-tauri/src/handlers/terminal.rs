use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::IntoResponse;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use russh::ChannelMsg;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, watch};
use uuid::Uuid;

use crate::errors::{AppError, KbdPrompt};
use crate::handlers;
use crate::models::Host;
use crate::service::ssh::{self as ssh_svc, Session};
use crate::service::{self, AppState};
use crate::util;

#[derive(Debug, Deserialize)]
pub struct TerminalQuery {
    /// 客户端可指定 sid（与 SFTP REST 复用）；省略则自动生成
    pub sid: Option<String>,
    #[serde(default = "default_cols")]
    pub cols: u32,
    #[serde(default = "default_rows")]
    pub rows: u32,
    #[serde(default = "default_term")]
    pub term: String,
    /// 是否注入 cwd 上报钩子（前端按 SFTP 目录跟随开关在连接时声明）
    #[serde(default)]
    pub cwd_report: bool,
}

fn default_cols() -> u32 {
    80
}
fn default_rows() -> u32 {
    24
}
fn default_term() -> String {
    "xterm-256color".into()
}

/// `GET /api/ssh/terminal/{host_id}?sid=&cols=&rows=&term=&token=`
pub async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    Path(host_id): Path<i64>,
    Query(q): Query<TerminalQuery>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state, host_id, q))
}

async fn handle_socket(socket: WebSocket, state: AppState, host_id: i64, q: TerminalQuery) {
    let sid = q.sid.clone().unwrap_or_else(|| Uuid::new_v4().to_string());
    let owner = ssh_svc::new_session_owner();
    if let Err(e) = run_terminal(socket, state, host_id, q, &sid, owner).await {
        log::error!("terminal session error sid={sid}: {e}");
    }
    // 只清理本连接持有的代际，旧 WS 晚退出不能断开同 sid 的新连接。
    ssh_svc::remove_owned(&sid, owner).await;
}

/// 客户端控制消息
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum ClientMsg {
    /// 用户键盘输入
    Cmd { data: String },
    /// 终端尺寸变更
    Resize { cols: u32, rows: u32 },
    /// 心跳
    Ping,
    /// 用户确认自动填充 sudo 密码
    #[serde(rename = "sudo_fill")]
    SudoFill,
    /// 用户提交新密码（密码过期/变更后的重新认证）
    #[serde(rename = "auth_response")]
    AuthResponse {
        password: String,
        #[serde(default)]
        remember: bool,
    },
    /// 用户提交 keyboard-interactive（2FA/TOTP）逐条应答，
    /// 与 auth_kb_request.prompts 中的提示按序对应
    #[serde(rename = "auth_kb_response")]
    KbdAuthResponse { answers: Vec<String> },
    /// 用户确认/拒绝信任主机密钥（TOFU 弹窗结果）
    #[serde(rename = "hostkey_response")]
    HostKeyResponse { trust: bool },
    /// 用户取消重新认证
    #[serde(rename = "auth_cancel")]
    AuthCancel,
    /// 前端 ZMODEM 会话状态切换（检测到 rz/sz 接管 / 会话结束退出）。
    /// 激活期间回显剥离与 sudo 提示检测全部旁路，避免把 ZMODEM 二进制
    /// 流当普通输出处理（token 误吞/误触发密码弹窗），空闲保活也暂停。
    #[serde(rename = "zmodem_state")]
    ZmodemState { active: bool },
}

/// 服务端首条消息：把生成的 sid 通知客户端
#[derive(Debug, Serialize)]
struct ReadyMsg<'a> {
    kind: &'a str,
    sid: &'a str,
}

/// 服务端消息：shell 探测结果（远端环境）。tmux_installed：Some = 探测成功
/// （远端是否安装 tmux），None = 未探测（堡垒机 / exec 失败/超时），前端
/// 收到后对 ssh 会话执行初始命令注入（tmux 集成 / 连接后自动执行）
#[derive(Debug, Serialize)]
struct EnvMsg<'a> {
    kind: &'a str,
    tmux_installed: Option<bool>,
}

/// 服务端消息：SSH 认证失败（密码过期/被修改），请求前端弹窗重新输入
#[derive(Debug, Serialize)]
struct AuthRequiredMsg<'a> {
    kind: &'a str,
    host_id: i64,
    /// user@addr:port 形式的目标描述，供弹窗展示
    label: &'a str,
}

/// 服务端消息：私钥需要 passphrase（未设置或口令错误），请求前端弹窗输入。
/// 前端复用 auth_response 帧应答（password 字段携带 passphrase）
#[derive(Debug, Serialize)]
struct PassphraseRequiredMsg<'a> {
    kind: &'a str,
    host_id: i64,
    /// user@addr:port 形式的目标描述，供弹窗展示
    label: &'a str,
    /// 解码失败的原始原因（口令错误 / 密钥损坏等），供弹窗展示提示
    message: &'a str,
}

/// 服务端消息：keyboard-interactive 认证需要用户应答（2FA/TOTP 等场景），
/// 请求前端弹窗按提示逐条收集输入；前端用 auth_kb_response 帧应答
#[derive(Debug, Serialize)]
struct KbdAuthRequestMsg<'a> {
    kind: &'a str,
    host_id: i64,
    /// user@addr:port 形式的目标描述，供弹窗展示
    label: &'a str,
    /// 设备/方法名（如 pam_google_authenticator），可为空
    name: &'a str,
    /// 服务器附带的说明文字，可为空
    instructions: &'a str,
    /// 待用户输入的提示 [{prompt, echo}]（已自动应答项不含在内）
    prompts: serde_json::Value,
}

/// 服务端消息：主机密钥待确认（首次连接 / 指纹变更），请求前端弹窗核对指纹
#[derive(Debug, Serialize)]
struct HostKeyConfirmMsg<'a> {
    kind: &'a str,
    host_id: i64,
    /// addr:port 形式的目标描述，供弹窗展示
    label: &'a str,
    key_type: &'a str,
    fingerprint: &'a str,
    /// 库中已存指纹；Some 即指纹变更（弹窗需强警告）
    previous: Option<&'a str>,
}

/// 等待用户在弹窗中输入密码的超时时间
const AUTH_INPUT_TIMEOUT: Duration = Duration::from_secs(300);

/// 认证重试次数上限：防止错误密码经 WS 无限暴力尝试
const MAX_AUTH_ATTEMPTS: u32 = 5;

/// 下发致命错误帧。`code` 是可选的错误分类码（如 connect_refused），
/// 前端据此映射 i18n 文案做全局提示；无码时展示原始 message。
async fn send_fatal(ws_tx: &mut SplitSink<WebSocket, Message>, message: &str, code: Option<&str>) {
    let mut payload = serde_json::json!({ "kind": "fatal", "message": message });
    if let Some(code) = code {
        payload["code"] = serde_json::json!(code);
    }
    let _ = ws_tx.send(Message::Text(payload.to_string().into())).await;
}

/// 下发建连进度帧（阶段文案由前端 i18n）
async fn send_progress(ws_tx: &mut SplitSink<WebSocket, Message>, stage: &str) {
    let payload = serde_json::json!({ "kind": "progress", "stage": stage }).to_string();
    let _ = ws_tx.send(Message::Text(payload.into())).await;
}

/// 建连总超时：TCP 阶段在 ssh.rs 已有 15s 限时，这里兜底握手/认证悬挂
/// （认证的用户交互发生在 connect_prepared 返回之后的弹窗循环里，不占此处预算）
const CONNECT_TOTAL_TIMEOUT: Duration = Duration::from_secs(30);

/// 收到 CHANNEL_EOF 后等待 exit-status / close 的宽限：OpenSSH 的退出帧序是
/// EOF → exit-status → CLOSE，EOF 先于 exit-status 到达（子进程输出关闭即发，
/// exit-status 要等 sshd 回收进程）。个别设备只发 EOF 不发后续帧，宽限到期
/// 按会话结束处理，避免 select 永远挂在 channel.wait() 上
const SESSION_EOF_GRACE: Duration = Duration::from_secs(5);

/// AI sidecar 存活期间自动启用的 PTY 空闲保活间隔（秒）：AI 思考/执行间隙
/// PTY 零流量，服务器 shell 层的 TMOUT 类空闲超时会杀会话——传输层 keepalive
/// 报文到不了 shell，只有真实输入能重置它，定时发 NUL 即为此兜底。
/// 主机显式配置的 idle_send_interval 优先于此值。
const AI_AUTO_IDLE_SECS: u64 = 120;

/// 未启用保活时 idle 定时器的低频自醒间隔（秒）：轮询 AI sidecar 是否被拉起
const IDLE_POLL_SECS: u64 = 30;

/// 将建连失败的底层错误归类为面向用户的错误码（前端据此做 i18n 全局提示）。
/// 命中常见网络错误时返回分类码；其余（罕见 IO 错误等）返回 None，前端展示原文。
fn classify_connect_failure(err: &crate::errors::AppError) -> Option<&'static str> {
    let msg = err.to_string().to_ascii_lowercase();
    if msg.contains("refused") {
        Some("connect_refused")
    } else if msg.contains("timed out") || msg.contains("timeout") {
        Some("connect_timeout")
    } else if msg.contains("failed to lookup")
        || msg.contains("name or service not known")
        || msg.contains("nodename nor servname")
        || msg.contains("no address")
        || msg.contains("name resolution")
    {
        Some("connect_dns")
    } else if msg.contains("unreachable") || msg.contains("network is down") {
        Some("connect_unreachable")
    } else {
        None
    }
}

/// 将会话建立后的中断错误归类为面向用户的错误码（前端 i18n 展示断开原因）。
/// 心跳超时对用户有直接诊断价值：提示调大 keepalive 间隔可缓解 NAT 超时断连。
fn classify_session_end_err(e: &russh::Error) -> &'static str {
    match e {
        russh::Error::KeepaliveTimeout => "keepalive_timeout",
        russh::Error::Disconnect => "server_disconnected",
        _ => "network_error",
    }
}

async fn send_pong(ws_tx: &mut SplitSink<WebSocket, Message>) {
    let _ = ws_tx
        .send(Message::Text("{\"kind\":\"pong\"}".to_string().into()))
        .await;
}

/// 认证失败后向前端请求新密码。
///
/// 返回 `Some((password, remember))` 表示用户提交；`None` 表示用户取消、
/// 输入超时或连接已断开。等待期间仅处理 auth 帧与心跳，忽略键盘输入。
async fn request_new_password(
    ws_tx: &mut SplitSink<WebSocket, Message>,
    ws_rx: &mut SplitStream<WebSocket>,
    host_id: i64,
    label: &str,
) -> Option<(String, bool)> {
    let msg = serde_json::to_string(&AuthRequiredMsg {
        kind: "auth_required",
        host_id,
        label,
    })
    .ok()?;
    if ws_tx.send(Message::Text(msg.into())).await.is_err() {
        return None;
    }

    let deadline = tokio::time::sleep(AUTH_INPUT_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => {
                send_fatal(ws_tx, "等待输入新密码超时", Some("input_timeout")).await;
                return None;
            }
            frame = ws_rx.next() => {
                match frame {
                    Some(Ok(Message::Text(text))) => {
                        let s = text.as_str();
                        if !(s.starts_with('{') && s.ends_with('}')) {
                            continue;
                        }
                        match serde_json::from_str::<ClientMsg>(s) {
                            Ok(ClientMsg::AuthResponse { password, remember }) => {
                                return Some((password, remember));
                            }
                            Ok(ClientMsg::AuthCancel) => return None,
                            Ok(ClientMsg::Ping) => send_pong(ws_tx).await,
                            _ => {} // 建连阶段忽略其它输入帧
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => return None,
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        log::warn!("ws recv error during auth: {e}");
                        return None;
                    }
                }
            }
        }
    }
}

/// 认证失败后向前端请求私钥 passphrase（解码带口令的私钥）。
///
/// 返回 `Some((passphrase, remember))` 表示用户提交；`None` 表示用户取消、
/// 输入超时或连接已断开。等待期间仅处理 auth 帧与心跳，忽略键盘输入。
/// 前端复用 auth_response 帧应答（password 字段携带 passphrase）。
async fn request_new_passphrase(
    ws_tx: &mut SplitSink<WebSocket, Message>,
    ws_rx: &mut SplitStream<WebSocket>,
    host_id: i64,
    label: &str,
    message: &str,
) -> Option<(String, bool)> {
    let msg = serde_json::to_string(&PassphraseRequiredMsg {
        kind: "passphrase_required",
        host_id,
        label,
        message,
    })
    .ok()?;
    if ws_tx.send(Message::Text(msg.into())).await.is_err() {
        return None;
    }

    let deadline = tokio::time::sleep(AUTH_INPUT_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => {
                send_fatal(ws_tx, "等待输入 passphrase 超时", Some("input_timeout")).await;
                return None;
            }
            frame = ws_rx.next() => {
                match frame {
                    Some(Ok(Message::Text(text))) => {
                        let s = text.as_str();
                        if !(s.starts_with('{') && s.ends_with('}')) {
                            continue;
                        }
                        match serde_json::from_str::<ClientMsg>(s) {
                            Ok(ClientMsg::AuthResponse { password, remember }) => {
                                return Some((password, remember));
                            }
                            Ok(ClientMsg::AuthCancel) => return None,
                            Ok(ClientMsg::Ping) => send_pong(ws_tx).await,
                            _ => {} // 建连阶段忽略其它输入帧
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => return None,
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        log::warn!("ws recv error during auth: {e}");
                        return None;
                    }
                }
            }
        }
    }
}

/// keyboard-interactive（2FA/TOTP）需要用户应答时向前端请求逐条输入。
///
/// 返回 `Some(answers)` 表示用户提交，与待应答提示按序对应；`None` 表示
/// 用户取消、输入超时或连接已断开。应答仅用于本次重连重放，不落库。
async fn request_kbd_answers(
    ws_tx: &mut SplitSink<WebSocket, Message>,
    ws_rx: &mut SplitStream<WebSocket>,
    host_id: i64,
    label: &str,
    name: &str,
    instructions: &str,
    prompts: &[KbdPrompt],
) -> Option<Vec<String>> {
    let pending: Vec<&KbdPrompt> = prompts.iter().filter(|p| !p.answered).collect();
    let msg = serde_json::to_string(&KbdAuthRequestMsg {
        kind: "auth_kb_request",
        host_id,
        label,
        name,
        instructions,
        prompts: serde_json::Value::Array(
            pending
                .iter()
                .map(|p| serde_json::json!({ "prompt": p.prompt, "echo": p.echo }))
                .collect(),
        ),
    })
    .ok()?;
    if ws_tx.send(Message::Text(msg.into())).await.is_err() {
        return None;
    }

    let deadline = tokio::time::sleep(AUTH_INPUT_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => {
                send_fatal(ws_tx, "等待输入认证信息超时", Some("input_timeout")).await;
                return None;
            }
            frame = ws_rx.next() => {
                match frame {
                    Some(Ok(Message::Text(text))) => {
                        let s = text.as_str();
                        if !(s.starts_with('{') && s.ends_with('}')) {
                            continue;
                        }
                        match serde_json::from_str::<ClientMsg>(s) {
                            Ok(ClientMsg::KbdAuthResponse { answers }) => {
                                if answers.len() != pending.len() {
                                    continue; // 应答数与提示数不符，视为无效帧继续等待
                                }
                                return Some(answers);
                            }
                            Ok(ClientMsg::AuthCancel) => return None,
                            Ok(ClientMsg::Ping) => send_pong(ws_tx).await,
                            _ => {} // 建连阶段忽略其它输入帧
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => return None,
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        log::warn!("ws recv error during auth: {e}");
                        return None;
                    }
                }
            }
        }
    }
}

/// 主机密钥待确认时向前端请求指纹核对结果。
///
/// 返回 `Some(true)` 表示用户信任（调用方写库后重试建连）；
/// `Some(false)` / `None` 表示用户拒绝、取消、超时或连接已断开。
async fn request_hostkey_confirm(
    ws_tx: &mut SplitSink<WebSocket, Message>,
    ws_rx: &mut SplitStream<WebSocket>,
    host_id: i64,
    label: &str,
    key_type: &str,
    fingerprint: &str,
    previous: Option<&str>,
) -> Option<bool> {
    let msg = serde_json::to_string(&HostKeyConfirmMsg {
        kind: "hostkey_confirm",
        host_id,
        label,
        key_type,
        fingerprint,
        previous,
    })
    .ok()?;
    if ws_tx.send(Message::Text(msg.into())).await.is_err() {
        return None;
    }

    let deadline = tokio::time::sleep(AUTH_INPUT_TIMEOUT);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => {
                send_fatal(ws_tx, "等待主机密钥确认超时", Some("input_timeout")).await;
                return None;
            }
            frame = ws_rx.next() => {
                match frame {
                    Some(Ok(Message::Text(text))) => {
                        let s = text.as_str();
                        if !(s.starts_with('{') && s.ends_with('}')) {
                            continue;
                        }
                        match serde_json::from_str::<ClientMsg>(s) {
                            Ok(ClientMsg::HostKeyResponse { trust }) => return Some(trust),
                            Ok(ClientMsg::AuthCancel) => return None,
                            Ok(ClientMsg::Ping) => send_pong(ws_tx).await,
                            _ => {} // 建连阶段忽略其它输入帧
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => return None,
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        log::warn!("ws recv error during hostkey confirm: {e}");
                        return None;
                    }
                }
            }
        }
    }
}

const PROMPT_BUF_LIMIT: usize = 1024;

/// sudo 提示命中的注入有效期：前端待填充窗口 15 秒，后端留出在途余量。
/// read -p / python input() / tail -f 这类静默等待的程序会骗过"无新输出"
/// 检查，超时兜底保证密码不会无限期处于可注入状态
const SUDO_FILL_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(20);
const INPUT_BUF_LIMIT: usize = 512;

/* ---------- SSH 会话 cwd 上报注入（OSC 9;9，ConEmu 风格） ----------
 *
 * SFTP 远程栏目录跟随需要终端上报工作目录：本地 PTY 由后端按 shell 注入，
 * SSH 会话默认没有任何上报（远端 shell 除非用户自配 osc7 集成）。前端按
 * 跟随开关在连接时声明 cwd_report，这里在 shell 就绪后向交互会话写入一行
 * 提示符钩子。与本地 PTY 的环境变量预置不同，注入发生在 rc 文件加载完之后
 * （首个提示符处执行），不会被用户 rc 覆盖，且只对声明了 cwd_report 的
 * 会话生效——未开启跟随的会话零变化。
 *
 * 已知代价：写入的一行命令会被回显进输出流，而且不止一次——注入在
 * exec 探测 $SHELL 后立即写入，启动慢的 shell（如 macOS zsh 加载 rc
 * 期间 ZLE 尚未接管 tty）会先被 pty 内核按规范模式回显一次（出现在
 * 首个提示符之前），ZLE/readline 就绪后又把缓冲的注入行重显在提示符
 * 处。后端在转发给前端前用 [`CwdEchoStripper`] 移除前
 * [`MAX_ECHO_OCCURRENCES`] 次出现（容忍折行处插入的 \r\n，超时放弃）。
 * 此外命令经提示符 accept 执行必然多出一轮「提示符→回车→新提示符」，
 * 剥掉回显后表现为会话开头多一条空提示符行：注入行开头的 printf 在
 * 执行时光标上移一行擦掉旧提示符行，让新提示符原地补位（见
 * SSH_*_CWD_LINE 注释），会话开头与未注入的连接观感一致。
 * 行首带空格，HISTCONTROL=ignorespace 的 bash 不会
 * 记入历史。fish/csh 等无法安全注入的 shell 通过 exec 探测 $SHELL 后
 * 跳过（降级为不跟随）；探测用的 exec 无 pty，不打印 MOTD/Last login，
 * 不影响「shell 优先打开」的欢迎信息顺序。
 */

/// 行首的 printf 是提示符行擦除：注入命令被 accept 执行时光标已到新行，
/// 每提示符遥测钩子函数体。首句必须先取 `$?`（钩子链前置函数会改写它）；
/// 上报 OSC 9;10;<exit>——上一条命令的退出码，供 `POST /api/ssh/send/{sid}`
/// 判定命令完成；cwd 变体额外上报 OSC 9;9;<PWD>（目录跟随）。末尾恢复 $?，
/// 对钩子链后续命令与读取 $? 的提示符主题透明。
///
/// 线体必须保持短小：注入行超过终端列宽会折行，行首的「上移一行擦除」
/// 只能清掉最后一行，前面的回显残影会留在用户终端（曾因 255 字符线体
/// 在 ~250 列终端折成两行而露馅）。cwd 上报不用运行时门控变量，直接按
/// 开关生成两个变体，就是为了把线体压回旧版 ~110 字符量级。
const ASHELL_RC_BASH_CWD: &str = concat!(
    "__arc(){ local __s=\"$?\"; ",
    "printf '\\e]9;9;%s\\a\\e]9;10;%s\\a' \"$PWD\" \"$__s\"; ",
    "return \"$__s\"; }",
);
const ASHELL_RC_BASH: &str = concat!(
    "__arc(){ local __s=\"$?\"; ",
    "printf '\\e]9;10;%s\\a' \"$__s\"; ",
    "return \"$__s\"; }",
);
/// zsh 用 print 转义（\e/\a）比 printf 八进制短得多；`$?` 在函数体首条
/// 命令的参数展开时取值，仍是用户命令的退出码
const ASHELL_RC_ZSH_CWD: &str = concat!(
    "__arc(){ local s=$?; ",
    "print -n \"\\e]9;9;$PWD\\e]9;10;$s\\a\"; ",
    "return $s; }",
);
const ASHELL_RC_ZSH: &str = concat!(
    "__arc(){ local s=$?; ",
    "print -n \"\\e]9;10;$s\\a\"; ",
    "return $s; }",
);

/// 先上移擦掉注入所在的旧提示符行，让下一个提示符原地补位——否则剥掉
/// 回显后该行只剩一条空提示符，会话开头多出一行。行首空格使注入行
/// 不进 history（HISTCONTROL=ignorespace）。
/// bash：钩子前插 PROMPT_COMMAND 链并保留 rc 里已有项（含后续用户改动）
fn telemetry_line_bash(cwd_report: bool) -> String {
    format!(
        " printf '\\033[1A\\033[2K\\r'; {rc}; PROMPT_COMMAND=\"__arc;$PROMPT_COMMAND\"\n",
        rc = if cwd_report {
            ASHELL_RC_BASH_CWD
        } else {
            ASHELL_RC_BASH
        },
    )
}

/// zsh：钩子必须前插 precmd_functions 队首——框架（oh-my-zsh 等）的钩子
/// 会改写 $?，只有队首能取到用户命令的真实退出码
fn telemetry_line_zsh(cwd_report: bool) -> String {
    format!(
        " printf '\\033[1A\\033[2K\\r'; {rc}; precmd_functions=(__arc $precmd_functions)\n",
        rc = if cwd_report {
            ASHELL_RC_ZSH_CWD
        } else {
            ASHELL_RC_ZSH
        },
    )
}

/// 远端登录 shell 探测命令：第二行取 /bin/sh 软链目标（bash-as-sh 识别；
/// 无 readlink 或非软链时该行为空/原样路径）；第三行探测 tmux 是否可用
/// （command -v 找到输出路径、找不到静默无输出；csh 等非 POSIX shell 下
/// command 内建不存在 → 第三行缺失，按未知处理，前端不阻塞）
const SHELL_PROBE: &str =
    "echo \"$SHELL\"; readlink -f /bin/sh 2>/dev/null; command -v tmux 2>/dev/null";

/// shell 探测硬超时：堡垒机等对 exec 不回应的服务器上，超时即放弃遥测钩子，
/// 保住后续中继循环的启动（见下方探测处的说明）
const SHELL_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// 重连恢复 sftp 提权的硬超时：提权链路依赖多条 exec（sftp-server 路径探测 /
/// NOPASSWD 探测），对 exec 不回应的设备会挂起。该恢复已在后台任务中执行，
/// 不阻塞终端，但仍需上限避免任务永久悬挂；取值与 SFTP_OPEN_TIMEOUT 同量级
const SFTP_RE_ELEVATE_TIMEOUT: Duration = Duration::from_secs(90);

/// sh 家族（dash/ash/ksh 等无 per-prompt 钩子机制的 POSIX shell）的完成
/// 上报后缀：并入 AI 命令最后一个非空行执行，`$?` 即该命令的退出码。
/// 不独立成行——独立行会多消耗一次提示符周期，用户终端每条 AI 命令后
/// 多出一个空提示符行。回显中的该后缀由中继层无上限剥离器剥掉，终端
/// 只显示命令本身。POSIX printf 保证 dash/ash/ksh 可用。
const MARKER_SUFFIX: &str = "; printf '\\033]9;10;%s\\007' \"$?\"";

/// 后缀无法并入时的退路（末行疑似 heredoc 终止符等）：独立成行注入，
/// 代价是多一次提示符周期（终端多一个空提示符行）。
const SH_MARKER_LINE: &str = " printf '\\033]9;10;%s\\007' \"$?\"\n";

/// bash/zsh 的请求级完成事件：独立命令在整条 body 执行后上报请求 id 与最终
/// `$?`。请求 id 防止旧的每提示符 9;10 事件或其它请求的事件被误认作本次完成。
const REQUEST_MARKER_HEAD: &str = "printf '\\033]9;11;";
const REQUEST_MARKER_TAIL: &str = "\\007' \"$?\"";

fn request_marker_line(request_id: &str) -> String {
    format!(" {REQUEST_MARKER_HEAD}{request_id};%s{REQUEST_MARKER_TAIL}\n")
}

fn is_request_marker_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix(REQUEST_MARKER_HEAD) else {
        return false;
    };
    let Some(rest) = rest.strip_suffix(REQUEST_MARKER_TAIL) else {
        return false;
    };
    rest.split_once(";%s").is_some_and(|(id, fmt)| {
        fmt.is_empty()
            && !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// 将上报后缀并入 body 最后一个非空命令行。返回 None 表示不可并入：
/// body 无可依附的命令行，或末行疑似 heredoc 终止符（body 含 `<<` 且
/// 末行为裸词——并入会破坏终止符匹配导致 shell 挂起）。其余边角
/// （末行以续行符/悬空操作符收尾等）会产生语法错误 → 无完成事件 →
/// deadline 兜底，可接受。
fn merge_marker(body: &str) -> Option<String> {
    let trimmed = body.trim_end_matches('\n');
    let mut last_idx = None;
    for (i, line) in trimmed.lines().enumerate() {
        if !line.trim().is_empty() {
            last_idx = Some(i);
        }
    }
    let idx = last_idx?;
    let last = trimmed.lines().nth(idx)?;
    let bare_word = !last.trim().is_empty()
        && last.trim().len() <= 32
        && last
            .trim()
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    if body.contains("<<") && bare_word {
        return None;
    }
    // 行尾分号是惰性的，剥掉避免出现 `;;` 语法错误
    let clean = last.trim_end();
    let clean = clean.strip_suffix(';').unwrap_or(clean);
    let mut out = String::with_capacity(trimmed.len() + MARKER_SUFFIX.len());
    for (i, line) in trimmed.lines().enumerate() {
        if i == idx {
            out.push_str(clean);
            out.push_str(MARKER_SUFFIX);
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    Some(out)
}

/// 单次注入的回显剥离目标：sh 后缀并入式取后缀本身（保留命令文本可见），
/// sh 独立上报行取整行；其余注入（悬空半行等）返回 None，保持现有剥离器不动。
/// bash/zsh 的请求级 9;11 marker 不在此处理——其回显可能延迟到后一次注入之后
/// 才出现，按 uuid 精确剥离必然漏，改由常驻的 [`RequestMarkerFilter`] 认形态剥。
fn marker_strip_target(data: &str) -> Option<&str> {
    let last = data.trim_end_matches('\n').lines().last()?;
    let line = last.trim();
    if is_request_marker_line(line) {
        None
    } else if last.ends_with(MARKER_SUFFIX) {
        Some(MARKER_SUFFIX)
    } else if line == SH_MARKER_LINE.trim() {
        Some(SH_MARKER_LINE.trim())
    } else {
        None
    }
}

/// 依据登录 shell 与 `/bin/sh` 软链目标决定完成信号方案：
/// zsh/bash（含 /bin/sh→bash 的 bash-as-sh，POSIX 模式下 PROMPT_COMMAND
/// 仍生效）装每提示符遥测钩子；dash/ash/ksh 家族走标记模式（无钩子
/// 机制，但 POSIX `$?` 与 printf 可靠）；csh/fish 等其余 shell 不装。
/// 返回 (钩子注入行, 完成模式)，无钩子时首项为 None。
fn resolve_completion(
    shell: &str,
    binsh: &str,
    cwd_report: bool,
) -> (Option<String>, ssh_svc::CompletionMode) {
    let base = shell.rsplit('/').next().unwrap_or(shell);
    let binsh_base = binsh.rsplit('/').next().unwrap_or(binsh);
    if base.contains("zsh") {
        (
            Some(telemetry_line_zsh(cwd_report)),
            ssh_svc::CompletionMode::Hooked,
        )
    } else if base.contains("bash") || (base == "sh" && binsh_base == "bash") {
        (
            Some(telemetry_line_bash(cwd_report)),
            ssh_svc::CompletionMode::Hooked,
        )
    } else if matches!(
        base,
        "sh" | "dash" | "ash" | "ksh" | "mksh" | "lksh" | "yash"
    ) {
        (None, ssh_svc::CompletionMode::Marker)
    } else {
        (None, ssh_svc::CompletionMode::None)
    }
}

/// 注入行回显剥离的放弃时限：正常情况下回显在建连后一两秒内出现，
/// 慢 rc 的 shell（macOS zsh）重显也只是再晚几秒。放弃后由
/// [`LooseEchoFilter`] 按标记 token 兜底
const CWD_ECHO_STRIP_TIMEOUT: Duration = Duration::from_secs(20);

/// 单个注入行最多剥离的回显次数：内核规范模式回显（ZLE/readline 接管
/// tty 前的那次）+ ZLE/readline 在提示符处重显，另留重绘余量。注入行仍在
/// ZLE 里 pending 的窗口内（macOS 慢启动 shell 可达数秒）发生的列宽变化
/// （批量连接的 tab 激活切换、窗口调整）都会触发 SIGWINCH 重绘，每一轮
/// 都是一次新的回显出现——预算放宽到 10 次；超预算后放行原始流，由
/// [`LooseEchoFilter`] 接管。
const MAX_ECHO_OCCURRENCES: usize = 10;

/// 在输出流中剥离 cwd 注入行的回显。注入行会被回显多次（见上方模块
/// 注释），前 [`MAX_ECHO_OCCURRENCES`] 次出现全部移除。匹配策略：目标
/// 行前缀必须连续命中（锁定），其后容忍终端按列宽折行插入的 \r\n（有
/// 连续长度上限），命中后顺带吃掉紧随的回车换行。目标行可能分块到达：
/// 转发时只扣留尾部像半截回显开头的字节跨块重试；超时或剥满次数后
/// 原样放行（退化为多显示一行）。
struct CwdEchoStripper {
    /// 注入行原文（不含行尾 \n）
    target: Vec<u8>,
    /// 跨块扣留的输出尾巴
    pending: Vec<u8>,
    deadline: Instant,
    /// 已剥离的回显次数
    stripped: usize,
    /// 最近一次转发给前端的字节：跨块判断命中是否起于行首用
    last_forwarded: Option<u8>,
    done: bool,
    /// 无时限、无次数上限（marker 行会话内每次注入都回显一次，剥离器
    /// 需持续生效；钩子行只在建连时注入一次，才有 20s/10 次预算可言）
    unbounded: bool,
    /// 日志标签（会话 sid）：放弃路径的告警按会话定位
    label: String,
}

enum FindEcho {
    /// 完整命中：[start, end) 为含回显及其回车的待剥区间
    Complete {
        start: usize,
        end: usize,
    },
    /// 锁定前缀但目标未走完（分块边界）：从 start 起扣留待续
    Partial {
        start: usize,
    },
    None,
}

impl CwdEchoStripper {
    fn new(target: &str) -> Self {
        Self::with_timeout(target, CWD_ECHO_STRIP_TIMEOUT)
    }

    /// 无时限、无次数上限的剥离器：供 marker 行回显使用
    fn unbounded(target: &str) -> Self {
        Self {
            target: target.as_bytes().to_vec(),
            pending: Vec::new(),
            deadline: Instant::now(),
            stripped: 0,
            last_forwarded: None,
            done: false,
            unbounded: true,
            label: String::new(),
        }
    }

    /// 取走跨块扣留的尾巴（重置剥离器时冲刷，避免扣留字节丢失）
    fn take_pending(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }

    /// 是否有跨块扣留的字节（中继扣留超时冲刷的武装判定用）
    fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// 附加日志标签（会话 sid）
    fn with_label(mut self, label: &str) -> Self {
        self.label = label.to_string();
        self
    }

    fn with_timeout(target: &str, timeout: Duration) -> Self {
        Self {
            target: target.as_bytes().to_vec(),
            pending: Vec::new(),
            deadline: Instant::now() + timeout,
            stripped: 0,
            last_forwarded: None,
            done: false,
            unbounded: false,
            label: String::new(),
        }
    }

    /// 喂入一块输出，返回应转发给前端的字节
    fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        let out = self.feed_inner(data);
        if let Some(&b) = out.last() {
            self.last_forwarded = Some(b);
        }
        out
    }

    fn feed_inner(&mut self, data: &[u8]) -> Vec<u8> {
        // 空白/空 body 没有可剥离目标；必须直接透传，避免 target.len() - 1
        // 下溢以及空前缀匹配造成的死循环。
        if self.done || self.target.is_empty() {
            return data.to_vec();
        }
        if !self.unbounded && Instant::now() >= self.deadline {
            self.done = true;
            if self.stripped == 0 {
                // 一次都没命中：回显迟到超时，或流被中继改写导致逐字节
                // 锁不上。扣留尾巴按转义字节记录，供与注入行对照定位失
                // 配形态；残影由宽松兜底过滤器接管（见 LooseEchoFilter）。
                log::warn!(
                    "[{}] telemetry hook echo never matched before deadline, passing raw; held tail: {}",
                    self.label,
                    self.pending.escape_ascii()
                );
            } else {
                log::debug!(
                    "[{}] telemetry hook echo strip deadline reached after {} occurrence(s)",
                    self.label,
                    self.stripped
                );
            }
            let mut out = std::mem::take(&mut self.pending);
            out.extend_from_slice(data);
            return out;
        }
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(data);
        let mut out = Vec::with_capacity(buf.len());
        while !buf.is_empty() {
            match Self::find(&buf, &self.target, self.last_forwarded) {
                FindEcho::Complete { start, end } => {
                    self.stripped += 1;
                    if !self.unbounded && self.stripped >= MAX_ECHO_OCCURRENCES {
                        self.done = true;
                        // 预算耗尽：后续重绘回显原样放行，由宽松兜底过滤器接管
                        log::warn!(
                            "[{}] telemetry hook echo strip budget ({}) exhausted, further echoes pass raw",
                            self.label,
                            MAX_ECHO_OCCURRENCES
                        );
                    }
                    out.extend_from_slice(&buf[..start]);
                    buf.drain(..end);
                    if self.done {
                        out.extend_from_slice(&buf);
                        buf.clear();
                    }
                }
                FindEcho::Partial { start } => {
                    out.extend_from_slice(&buf[..start]);
                    self.pending = buf.split_off(start);
                    break;
                }
                FindEcho::None => {
                    // 只扣留尾部可能是半截回显开头的字节，其余立即转发，
                    // 避免多剥离窗口内拖住正常输出的尾巴
                    let hold = Self::holdback_len(&buf, &self.target);
                    let split = buf.len() - hold;
                    out.extend_from_slice(&buf[..split]);
                    self.pending = buf.split_off(split);
                    break;
                }
            }
        }
        out
    }

    fn find(buf: &[u8], target: &[u8], prev_byte: Option<u8>) -> FindEcho {
        const LOCK: usize = 8;
        /// 折行插入的 \r\n 连续字节数上限（列宽再窄一次折行也只有 2 字节）
        const MAX_WRAP_RUN: usize = 8;

        // 短目标（< LOCK）：8 字节锁定前缀无从谈起，改用"整段匹配 + 行尾边界"。
        // 回显在 PTY 规范模式下必紧跟回车换行，所以要求匹配后紧跟 \r/\n 才剥；
        // 真实输出中间的同名子串（如 `true`）后面不是行尾，不误剥。
        // 注意不能要求行首：提示符后回显（`test-sshd# true\r\n`）前面是提示符。
        // 单字符目标误剥面不可控，直接不剥。
        if target.len() < LOCK {
            if target.len() < 2 {
                return FindEcho::None;
            }
            let mut i = 0usize;
            while i + target.len() <= buf.len() {
                if &buf[i..i + target.len()] == target {
                    let end0 = i + target.len();
                    if end0 == buf.len() {
                        // 目标恰好顶到块尾、行尾未见到：扣留待下一块确认，
                        // 避免把"输出中间、后面还有内容"的子串误剥。
                        return FindEcho::Partial { start: i };
                    }
                    if buf[end0] == b'\r' || buf[end0] == b'\n' {
                        let at_line_start = if i > 0 {
                            buf[i - 1] == b'\r' || buf[i - 1] == b'\n'
                        } else {
                            matches!(prev_byte, Some(b'\r') | Some(b'\n'))
                        };
                        let mut end = end0;
                        if at_line_start {
                            let mut eaten = 0usize;
                            while end < buf.len()
                                && eaten < 4
                                && (buf[end] == b'\r' || buf[end] == b'\n')
                            {
                                end += 1;
                                eaten += 1;
                            }
                        }
                        return FindEcho::Complete { start: i, end };
                    }
                }
                i += 1;
            }
            return FindEcho::None;
        }

        if buf.len() < LOCK {
            return FindEcho::None;
        }
        let mut i = 0usize;
        'scan: while i + LOCK <= buf.len() {
            if buf[i..i + LOCK] != target[..LOCK] {
                i += 1;
                continue;
            }
            // 锁定后容忍 \r\n 插入，走完剩余目标
            let (mut k, mut j, mut run) = (i + LOCK, LOCK, 0usize);
            loop {
                if j >= target.len() {
                    // 只有起于行首的命中（内核规范模式回显，独占一行）才
                    // 顺带吃掉紧随的回车换行——那是回显自带的 Enter，留着
                    // 会多一个空行。提示符后开始的命中（ZLE/readline 重显）
                    // 必须保留换行：accept 换行把光标带到下一行，注入命令
                    // 开头的上移擦除才能准确定位旧提示符行。
                    let at_line_start = if i > 0 {
                        buf[i - 1] == b'\r' || buf[i - 1] == b'\n'
                    } else {
                        matches!(prev_byte, Some(b'\r') | Some(b'\n'))
                    };
                    let mut end = k;
                    if at_line_start {
                        let mut eaten = 0usize;
                        while end < buf.len()
                            && eaten < 4
                            && (buf[end] == b'\r' || buf[end] == b'\n')
                        {
                            end += 1;
                            eaten += 1;
                        }
                    }
                    return FindEcho::Complete { start: i, end };
                }
                if k >= buf.len() {
                    return FindEcho::Partial { start: i };
                }
                if buf[k] == target[j] {
                    k += 1;
                    j += 1;
                    run = 0;
                } else if (buf[k] == b'\r' || buf[k] == b'\n') && run < MAX_WRAP_RUN {
                    k += 1;
                    run += 1;
                } else {
                    i += 1;
                    continue 'scan;
                }
            }
        }
        FindEcho::None
    }

    /// buf 尾部与 target 前缀重叠的最长长度（上限 40，且不含完整目标）。
    /// 单字节前缀也要扣留：readline 接管 tty 后注入行是**逐字符回显**的
    /// （实测第二条注入起 marker 行以 "p"/"r"/"i"… 单字节块到达），前缀
    /// 若不扣住就永远凑不齐锁定前缀，剥离失败、回显残渣泄进 AI 输出。
    /// 但空白尾字节（提示符结尾的空格/换行）不值得扣留，避免误拖正常输出。
    fn holdback_len(buf: &[u8], target: &[u8]) -> usize {
        if target.is_empty() {
            return 0;
        }
        let max = buf.len().min(target.len() - 1).min(40);
        (1..=max)
            .rev()
            .find(|&l| {
                if l == 1 && matches!(buf[buf.len() - 1], b' ' | b'\t' | b'\r' | b'\n') {
                    return false;
                }
                buf[buf.len() - l..] == target[..l]
            })
            .unwrap_or(0)
    }
}

/// 主剥离器放弃后的宽松兜底：整行逐字节匹配在流被中继改写（插入/删除
/// 字节）或回显迟到（超时放行）时会漏，回显一旦折行还叠加上移擦除只清
/// 最后一行的首行残影。本过滤器在会话开头窗口期内按标记 token
/// `__arc(){`（bash/zsh 变体行体共用）盲扫输出流，命中即吞掉 token 起
/// 到行尾的字节。吞没按内容盲吃：吃满「token 到行尾的最短字节数」后保
/// 留第一个行尾 \r/\n；其前的 \r/\n 视为按列宽折行的插入物一并吞掉（字
/// 节流里与真行尾无法区分，按长度阈值区分）。保留的换行让光标落到下一
/// 行，注入行首句的上移擦除才能定位并清掉提示符行——token 之前的行头
/// 残端随该行一并擦除，无需匹配，这正是逐字节匹配做不到的。上游删字节
/// 类改写会让真行尾提前于阈值：吞没总量超过兜帽即放弃本次原样放行，把
/// 误吞邻接输出的量压在几十字节内。窗口期后原样透传。
struct LooseEchoFilter {
    /// 锚定标记
    token: Vec<u8>,
    /// token 末尾到注入行行尾的最短字节数（不含行尾换行）
    min_tail: usize,
    deadline: Instant,
    /// 跨块扣留的尾部（可能是半截 token 开头）
    pending: Vec<u8>,
    /// 吞没态：Some(已吞字节数)；None 为扫描态
    swallowing: Option<usize>,
    /// 已兜底吞掉的回显次数（首次吞掉时记一条告警，说明主剥离器漏了）
    suppressed: usize,
    label: String,
}

/// 吞没总量兜帽：超过「最短行尾 + 该余量」仍未见行尾换行即放弃本次吞没
const SWALLOW_SLACK: usize = 64;

/// 兜底窗口：主剥离器 20s 超时之外再留迟到回显余量
const LOOSE_FILTER_WINDOW: Duration = Duration::from_secs(60);

/// 前缀扣留的兜底超时：剥离器无法区分「注入行回显跨块拆分」与「用户键入
/// 回显恰好以扣留前缀字符结尾」——request marker 剥离前缀以 `printf` 开头，
/// 行首 p 键入的逐字节回显与之同形；建连 hook / 宽松过滤器的 `__arc(){` 前
/// 缀同理（Python dunders）。无超时会把这类回显无限期扣在 pending 里不上屏。
///
/// TTL 取值实测标定：ZLE/readline 对注入行的回显是逐字节/分段到达的，段间
/// 隔实测可达数百毫秒——60ms 时冲刷把 marker 回显的 printf 前缀提前放出
/// （终端与 AI 收集输出均出现残渣，已用修复前代码对照复现）；500ms 下同一
/// 注入剥离干净。代价：武装窗口内用户键入的回显最多延迟一个 TTL 上屏。
const ECHO_HOLD_TTL: Duration = Duration::from_millis(500);

impl LooseEchoFilter {
    /// 从注入行构造；行内找不到 token 时返回 None（两种变体行体都含该
    /// 标记，不该发生）
    fn new(target: &str, label: &str) -> Option<Self> {
        Self::with_window(target, label, LOOSE_FILTER_WINDOW)
    }

    fn with_window(target: &str, label: &str, window: Duration) -> Option<Self> {
        const TOKEN: &[u8] = b"__arc(){";
        let bytes = target.as_bytes();
        let off = bytes.windows(TOKEN.len()).position(|w| w == TOKEN)?;
        Some(Self {
            token: TOKEN.to_vec(),
            min_tail: bytes.len() - off - TOKEN.len(),
            deadline: Instant::now() + window,
            pending: Vec::new(),
            swallowing: None,
            suppressed: 0,
            label: label.to_string(),
        })
    }

    /// 喂入一块（已经过主剥离器的）输出，返回应转发的字节
    fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        // 窗口关闭且无进行中的吞没：冲刷扣留尾巴，此后原样透传
        if self.swallowing.is_none() && Instant::now() >= self.deadline {
            let mut out = std::mem::take(&mut self.pending);
            out.extend_from_slice(data);
            return out;
        }
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(data);
        let mut out = Vec::with_capacity(buf.len());
        let mut i = 0usize;
        while i < buf.len() {
            match self.swallowing {
                Some(eaten) => {
                    let b = buf[i];
                    i += 1;
                    if eaten >= self.min_tail && (b == b'\r' || b == b'\n') {
                        // 真行尾：保留换行，注入行首句的上移擦除依赖它定位
                        out.push(b);
                        self.swallowing = None;
                        self.suppressed += 1;
                        if self.suppressed == 1 {
                            log::warn!(
                                "[{}] loose echo filter engaged: strict stripper missed the hook echo",
                                self.label
                            );
                        }
                    } else if eaten >= self.min_tail + SWALLOW_SLACK {
                        // 兜帽：放弃本次吞没，原样放行（残影退化）
                        out.push(b);
                        self.swallowing = None;
                    } else {
                        self.swallowing = Some(eaten + 1);
                    }
                }
                None => {
                    if buf[i..].starts_with(&self.token) {
                        i += self.token.len();
                        self.swallowing = Some(0);
                    } else {
                        out.push(buf[i]);
                        i += 1;
                    }
                }
            }
        }
        // 扫描态下扣留尾部半截 token 开头（≥2 字节），跨块补全后整段吞
        // 掉；吞没态盲吃无前缀匹配问题，不扣留
        if self.swallowing.is_none() {
            let hold = (2..=buf.len().min(self.token.len() - 1))
                .rev()
                .find(|&l| buf[buf.len() - l..] == self.token[..l]);
            if let Some(l) = hold {
                let split = out.len().saturating_sub(l);
                self.pending = out.split_off(split);
            }
        }
        out
    }

    /// 取走跨块扣留的尾巴（中继扣留超时冲刷用）
    fn take_pending(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }

    /// 是否有跨块扣留的字节（中继扣留超时冲刷的武装判定用）
    fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// 请求级 marker（OSC 9;11）回显的常驻宽松剥离器：认形态不认 request id。
///
/// 匹配 `printf '\033]9;11;` + 32 位 hex + 固定后缀 `;%s\007' "$?"` 的注入行
/// 回显并剥掉。不能用"按本次注入 uuid 精确匹配"的 [`CwdEchoStripper`]：排队
/// 场景下前一条的 marker 回显会**延迟到后一条注入之后才出现**（marker 行在
/// body 前台运行期间留在 tty 缓冲，readline 重启才回显），那时 stripper 的
/// target 已被换成后一条的 uuid，旧回显匹配不上、残渣泄进 AI 输出。认形态
/// 后任何一次注入的 9;11 回显都能剥，且常驻、无需随注入重置。
struct RequestMarkerFilter {
    /// 跨块扣留：可能是半个 marker 前缀/形态的字节
    pending: Vec<u8>,
    /// 最近一次转发的字节：跨块判断命中是否起于行首用
    last_forwarded: Option<u8>,
    /// 是否武装：false = 直通。主链路在 9;11 注入时武装；收集副本路径
    /// （collect_send_output）随收集实例常驻武装
    armed: bool,
    /// 武装窗口截止：主链路注入时刷新（None = 常驻，仅收集路径）。窗口过期
    /// 后 feed 原样直通并冲刷残留扣留——剥离前缀以 `printf` 开头，常驻扫描
    /// 会把行首 p 键入的逐字节回显当跨块前缀扣留。窗口外迟到的旧 marker
    /// 回显由收集副本的常驻剥离器兜底，AI 输出不受主链路直通影响。
    armed_until: Option<Instant>,
}

/// 9;11 剥离的武装窗口：覆盖注入后回显到达的正常时序（毫秒级）与常见排队
/// 延迟；窗口外迟到的旧 marker 回显不再由主链路剥离（终端可能见到一行残
/// 渣，收集副本仍会剥净，AI 输出干净）。窗口越短，窗口内用户键入受前缀扣
/// 留影响（≤ECHO_HOLD_TTL）的时间越短
const REQUEST_MARKER_WINDOW: Duration = Duration::from_secs(5);

enum MarkerMatch {
    Complete { start: usize, end: usize },
    Partial { start: usize },
    None,
}

impl RequestMarkerFilter {
    /// `printf '\033]9;11;`（\033 为字面反斜杠序列）
    const PREFIX: &'static [u8] = b"printf '\\033]9;11;";
    /// 32 位 hex id 之后的固定尾巴 `;%s\007' "$?"`
    const SUFFIX: &'static [u8] = b";%s\\007' \"$?\"";
    const ID_LEN: usize = 32;

    fn new() -> Self {
        Self {
            pending: Vec::new(),
            last_forwarded: None,
            armed: false,
            armed_until: None,
        }
    }

    /// 主链路：9;11 注入时武装并刷新窗口（排队场景下旧 marker 回显可能延迟
    /// 到后一次注入之后才到达，每次注入都顺延窗口）
    fn arm(&mut self) {
        self.armed = true;
        self.armed_until = Some(Instant::now() + REQUEST_MARKER_WINDOW);
    }

    /// 收集副本路径：随收集实例常驻武装，生命周期即本次收集，无窗口过期
    fn arm_resident(&mut self) {
        self.armed = true;
        self.armed_until = None;
    }

    fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        // 未武装或窗口过期：冲刷残留扣留后原样直通。既省掉逐字节扫描，也
        // 避免前缀扣留误伤普通键入回显（p 与 printf 前缀同形）
        let expired = self.armed_until.is_some_and(|d| Instant::now() >= d);
        if !self.armed || expired {
            if expired {
                self.armed = false;
                self.armed_until = None;
            }
            let mut out = std::mem::take(&mut self.pending);
            out.extend_from_slice(data);
            return out;
        }
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(data);
        let mut out = Vec::with_capacity(buf.len());
        loop {
            match Self::find_marker(&buf, self.last_forwarded) {
                MarkerMatch::Complete { start, end } => {
                    out.extend_from_slice(&buf[..start]);
                    buf.drain(..end);
                }
                MarkerMatch::Partial { start } => {
                    out.extend_from_slice(&buf[..start]);
                    self.pending = buf.split_off(start);
                    break;
                }
                MarkerMatch::None => {
                    // 扣留尾部可能是 PREFIX 开头的字节（含单字节：readline
                    // 逐字符回显时前缀会被拆到前面的块里）
                    let hold = Self::prefix_holdback(&buf);
                    let split = buf.len() - hold;
                    out.extend_from_slice(&buf[..split]);
                    self.pending = buf.split_off(split);
                    break;
                }
            }
        }
        if let Some(&b) = out.last() {
            self.last_forwarded = Some(b);
        }
        out
    }

    fn find_marker(buf: &[u8], prev_byte: Option<u8>) -> MarkerMatch {
        let mut search = 0usize;
        while search + Self::PREFIX.len() <= buf.len() {
            let Some(rel) = find_subslice(&buf[search..], Self::PREFIX) else {
                return MarkerMatch::None;
            };
            let i = search + rel;
            let id_start = i + Self::PREFIX.len();
            let end = id_start + Self::ID_LEN + Self::SUFFIX.len();
            if end > buf.len() {
                // 形态未走完。id 已见部分若含非 hex，必不是 marker（真 id 是
                // 32 位 hex），立即放行——否则非 marker 会被当跨块永久扣住。
                let id_avail = &buf[id_start..buf.len().min(id_start + Self::ID_LEN)];
                if id_avail.iter().any(|b| !b.is_ascii_hexdigit()) {
                    search = i + 1;
                    continue;
                }
                // id 部分目前全 hex：可能是真 marker 跨块，扣留待续。若下一块
                // 证明后缀不符，会继续扫描并放行，不误剥。
                return MarkerMatch::Partial { start: i };
            }
            let id_ok = buf[id_start..id_start + Self::ID_LEN]
                .iter()
                .all(|b| b.is_ascii_hexdigit());
            let suffix_ok = &buf[id_start + Self::ID_LEN..end] == Self::SUFFIX;
            if id_ok && suffix_ok {
                // 只有起于行首的命中才顺带吃掉紧随的回车换行（同 CwdEchoStripper：
                // 提示符后回显须保留换行供上移擦除定位）
                let at_line_start = if i > 0 {
                    buf[i - 1] == b'\r' || buf[i - 1] == b'\n'
                } else {
                    matches!(prev_byte, Some(b'\r') | Some(b'\n'))
                };
                let mut e = end;
                if at_line_start {
                    let mut eaten = 0usize;
                    while e < buf.len() && eaten < 4 && (buf[e] == b'\r' || buf[e] == b'\n') {
                        e += 1;
                        eaten += 1;
                    }
                }
                return MarkerMatch::Complete { start: i, end: e };
            }
            // 不是 marker 形态，从下一个字节继续找
            search = i + 1;
        }
        MarkerMatch::None
    }

    fn prefix_holdback(buf: &[u8]) -> usize {
        let max = buf.len().min(Self::PREFIX.len() - 1).min(40);
        (1..=max)
            .rev()
            .find(|&l| {
                if l == 1 && matches!(buf[buf.len() - 1], b' ' | b'\t' | b'\r' | b'\n') {
                    return false;
                }
                buf[buf.len() - l..] == Self::PREFIX[..l]
            })
            .unwrap_or(0)
    }

    /// 取走跨块扣留的字节（中继扣留超时冲刷用）
    fn take_pending(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.pending)
    }

    /// 是否有跨块扣留的字节（中继扣留超时冲刷的武装判定用）
    fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// 按流内时间先后冲刷各级回显剥离器的跨块扣留，返回 (应上屏字节, 冲刷后
/// 是否仍有扣留)。
///
/// 越靠下游的剥离器扣住的字节在流内越早（上游 hold 的是最新 chunk 的尾部
/// ——同一 chunk 自头向尾流经全链，各层只扣得住自己那一层的尾巴），所以
/// 冲刷顺序为 request → marker → loose → hook。每段只补过其尚未经过的下游
/// 剥离器；feed 会先并回自身 pending 再匹配，因此下游 pending 必须在喂入
/// 上游段之前取走，避免已评估的字节被重复评估或乱序拼接。冲刷中下游重新
/// 扣住的字节留在其 pending 里，由调用方重新武装定时器下一轮取走。
fn flush_echo_pending(
    hook: &mut Option<CwdEchoStripper>,
    loose: &mut Option<LooseEchoFilter>,
    marker: &mut Option<CwdEchoStripper>,
    request: &mut RequestMarkerFilter,
) -> (Vec<u8>, bool) {
    // request 段：已过全链，直出
    let mut out = request.take_pending();
    // marker 段：补过 request
    let seg = marker
        .as_mut()
        .map(CwdEchoStripper::take_pending)
        .unwrap_or_default();
    if !seg.is_empty() {
        out.extend_from_slice(&request.feed(&seg));
    }
    // loose 段：补过 marker → request
    let seg = loose
        .as_mut()
        .map(LooseEchoFilter::take_pending)
        .unwrap_or_default();
    if !seg.is_empty() {
        let seg = match marker.as_mut() {
            Some(s) => s.feed(&seg),
            None => seg,
        };
        if !seg.is_empty() {
            out.extend_from_slice(&request.feed(&seg));
        }
    }
    // hook 段：补过 loose → marker → request
    let seg = hook
        .as_mut()
        .map(CwdEchoStripper::take_pending)
        .unwrap_or_default();
    if !seg.is_empty() {
        let seg = match loose.as_mut() {
            Some(f) => f.feed(&seg),
            None => seg,
        };
        let seg = match marker.as_mut() {
            Some(s) => s.feed(&seg),
            None => seg,
        };
        if !seg.is_empty() {
            out.extend_from_slice(&request.feed(&seg));
        }
    }
    let still_held = hook.as_ref().is_some_and(CwdEchoStripper::has_pending)
        || loose.as_ref().is_some_and(LooseEchoFilter::has_pending)
        || marker.as_ref().is_some_and(CwdEchoStripper::has_pending)
        || request.has_pending();
    (out, still_held)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// 去掉终端输出里的 ANSI 控制序列，让 sudo 提示识别不被颜色/光标序列打断。
fn sanitize_prompt_text(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    let mut escaped = false;
                    for c in chars.by_ref() {
                        if c == '\x07' {
                            break;
                        }
                        if escaped && c == '\\' {
                            break;
                        }
                        escaped = c == '\x1b';
                    }
                }
                _ => {}
            },
            '\r' => out.push('\n'),
            '\x08' => {
                out.pop();
            }
            c if c.is_control() && c != '\n' => {}
            c => out.push(c),
        }
    }
    out
}

fn push_limited(buf: &mut Vec<u8>, data: &[u8], limit: usize) {
    buf.extend_from_slice(data);
    if buf.len() > limit {
        let skip = buf.len() - limit;
        buf.drain(0..skip);
    }
}

fn reset_idle(timer: &mut std::pin::Pin<&mut tokio::time::Sleep>, dur: Duration) {
    timer.as_mut().reset(tokio::time::Instant::now() + dur);
}

fn effective_idle_secs(host_idle_secs: i64, sid: &str) -> u64 {
    if host_idle_secs > 0 {
        host_idle_secs as u64
    } else if crate::sidecar::has_sidecar(sid.to_string()) {
        AI_AUTO_IDLE_SECS
    } else {
        0
    }
}

/// 活动后按当前有效策略重新计时；未启用保活时仅保留低频 sidecar 轮询。
fn reset_terminal_idle(
    timer: &mut std::pin::Pin<&mut tokio::time::Sleep>,
    host_idle_secs: i64,
    sid: &str,
) {
    let secs = effective_idle_secs(host_idle_secs, sid);
    reset_idle(
        timer,
        Duration::from_secs(if secs > 0 { secs } else { IDLE_POLL_SECS }),
    );
}

fn tail_chars(text: &str, max: usize) -> String {
    text.chars()
        .rev()
        .take(max)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// 输入缓冲里最后一条非空命令行（回车分隔、去 ANSI 后）。
fn last_input_line(input_buf: &[u8]) -> Option<String> {
    let text = sanitize_prompt_text(input_buf);
    let tail = tail_chars(&text, 320);
    tail.rsplit('\n')
        .map(|line| line.trim().to_string())
        .find(|line| !line.is_empty())
}

/// 最近输入是否是提权命令。用于兼容裸 `Password:`（macOS/doas 风格）、
/// `sudo -p 'pwd: '` 这类不带 `[sudo] password for` 的提示。
///
/// 只认“提权命令是最后一条已输入命令，且是首词”：密码提示只会出现在
/// 提权命令刚敲下回车之后；`grep sudo /etc/x`、`ssh host sudo` 这类把
/// sudo 当参数的命令不算提权。sudo 凭证缓存/免密场景下 `sudo -i` 不产
/// 生提示、输入缓冲不会被命中清空，若按“最近 N 条里有 sudo”判定，残留
/// 提权态会让之后几十条普通命令的冒号输出全部误判（sudo -i 后用 chown
/// 弹填充提示的成因）；提权命令后每敲一条新命令都会自然顶掉提权态。
fn last_input_requests_elevation(input_buf: &[u8]) -> bool {
    last_input_line(input_buf).is_some_and(|line| {
        matches!(
            line.split_whitespace().next(),
            Some("sudo") | Some("sudoedit") | Some("doas")
        )
    })
}

/// 输出末行的冒号是否只是“正在键入的命令”的回显：逐字键入 `chown
/// root:` 的瞬间，输出末行与输入末行（同一文本）都以冒号结尾；真实
/// 密码提示出现时，输入末行是已回车的完整命令，不以冒号结尾。
fn input_line_echoes_colon(input_buf: &[u8]) -> bool {
    last_input_line(input_buf).is_some_and(|line| line.ends_with(':') || line.ends_with('：'))
}

/// 判断输出尾部是否像 sudo/doas 密码提示。
///
/// 原则：宁可不报，不要误报——误报的代价是把 SSH 登录密码明文注入
/// 命令行（回显可见、进 shell history）。
///
/// 强信号：sudo 官方括号锚（`^\[sudo[^\]]*\]`，覆盖两代及未来变体，见
/// [`SUDO_BRACKET_RE`]）且含密码词。不锚定行首时，journalctl 日志行、man 文档、`cat`
/// 文件内容里碰巧同时含 "sudo" 与 "password" 的冒号行（`change your
/// sudo password:` 等）会被当成提示；键入 `sudo grep password x:` 的
/// 回显瞬态同样漏网。`doas` 开头的裸前缀须提权命令佐证。
///
/// 弱信号（裸 `Password:`、`sudo -p` 自定义短提示）层层佐证：
/// - 提权命令是最后一条输入命令的首词（`grep sudo x`、`ssh host sudo`
///   这类把 sudo 当参数的命令不算提权）
/// - 提示行紧跟在含 sudo/doas 的命令回显行之后（sudo 本体要密码时提示
///   紧随回显；`sudo docker login` / `sudo ftp` 先打印自己的输出再要
///   密码，隔着内容的是别家在要密码）
/// - 正在键入的命令回显不命中
/// - 裸提示整行恰为 `password:`；短提示 ≤24 字符且含字母数字
///
/// sudo 提示是否命中（弱置信也算命中）。分层见 [`detect_sudo_prompt_tier`]。
/// 仅测试与误报探针使用（scripts/sudo-fp-probe.sh 按名抽取），正式构建不编译。
#[cfg(test)]
fn detect_sudo_password_prompt(output_buf: &[u8], input_buf: &[u8]) -> bool {
    detect_sudo_prompt_tier(output_buf, input_buf).is_some()
}

/// sudo 官方提示的括号锚正则：`[` + sudo 开头、括号内容不含 `]` 且必须闭合。
/// 一个模式覆盖两代及未来的官方格式——旧版 `[sudo] password for user:`、
/// 新版 sudo（1.9.16+）的 `[sudo: authenticate] Password:`、本地化变体
/// （`[sudo: 认证] 密码:` 等）与未知的后续变体；缺闭合括号的伪形态
/// （`[sudo password:`）不认。检测前 last_line 已转小写，模式无需忽略
/// 大小写。进程内编译一次。
static SUDO_BRACKET_RE: OnceLock<regex::Regex> = OnceLock::new();

fn sudo_bracket_anchored(line: &str) -> bool {
    SUDO_BRACKET_RE
        .get_or_init(|| regex::Regex::new(r"^\[sudo[^\]]*\]").unwrap())
        .is_match(line)
}

/// sudo 提示的置信分层。
///
/// `Some(true)` = 强置信：回车可以直接作为确认键——`[sudo]`/`doas` 行首
/// 锚定的官方提示、紧邻提权命令回显的裸 `Password:`（macOS 默认样式、
/// `sudo su -`），这些要么带权威标记、要么紧贴命令回显，误报几乎不可能。
///
/// `Some(false)` = 弱置信：回车不确认，只认显式动作（点击提示条 /
/// Ctrl+Enter）——`sudo -p 'pwd: '` 自定义短提示等内容不可预测的命中，
/// 回车是最高频按键，弱置信误命中时回车确认会把密码明文注入命令行。
///
/// `None` = 不是密码提示。
fn detect_sudo_prompt_tier(output_buf: &[u8], input_buf: &[u8]) -> Option<bool> {
    // 零分配预检：命中行必须以冒号结尾，而 sanitize_prompt_text 只删控制
    // 字符、不会凭空造出冒号——原始字节里既无 ASCII ':'(0x3A) 也无全角
    // '：'(EF BC 9A) 就必然 None。本函数随每个输出 chunk 执行，常规输出
    // （无冒号）在此一行退出，跳过下方 1KB lossy 解码 + 数次 String
    // 分配的全管线。
    if !output_buf.contains(&b':') && !output_buf.windows(3).any(|w| w == [0xEF, 0xBC, 0x9A]) {
        return None;
    }
    let text = sanitize_prompt_text(output_buf);
    let tail = tail_chars(&text, 320);
    let normalized = tail.trim_end_matches(['\n', '\r', ' ']).to_lowercase();
    if normalized.is_empty() {
        return None;
    }
    let last_line = normalized
        .rsplit('\n')
        .next()
        .unwrap_or(normalized.as_str())
        .trim_end();
    if last_line.is_empty() {
        return None;
    }

    let ends_prompt = last_line.ends_with(':') || last_line.ends_with('：');
    if !ends_prompt {
        return None;
    }

    let mentions_password = [
        "password",
        "密码",
        "contraseña",
        "mot de passe",
        "passwort",
        "senha",
        "пароль",
    ]
    .iter()
    .any(|word| last_line.contains(word));

    // 强信号：官方括号锚（`^\[sudo[^\]]*\]`，见 SUDO_BRACKET_RE）是 sudo
    // 提示的权威标记（各语言 .mo 均保留该前缀，随机文本几乎不会以它
    // 开头），不看输入侧——密码输错重试时输入缓冲已被命中清空，靠它
    // 兜住重试识别。正则一个模式覆盖两代及未来的官方括号格式：旧版
    // `[sudo] password for user:`、新版 sudo（1.9.16+ 世代，新 WSL /
    // Ubuntu 24.04 常见）的 `[sudo: authenticate] Password:` 及本地化、
    // 后续变体。
    // `doas` 裸前缀远不如它独特（普通文本/日志可携带），须有提权
    // 命令佐证才采信
    if sudo_bracket_anchored(last_line) && mentions_password && last_line.chars().count() <= 64 {
        return Some(true);
    }
    let anchored_doas = last_line.starts_with("doas ")
        || last_line.starts_with("doas(")
        || last_line.starts_with("doas:");
    if anchored_doas && mentions_password && last_input_requests_elevation(input_buf) {
        return Some(true);
    }

    // 弱信号只在提权命令是最后一条输入命令的首词时采信，并逐项过护栏：
    if !last_input_requests_elevation(input_buf) {
        return None;
    }
    // 键入回显瞬态：逐字敲 `sudo chown root:` 的途中，输出末行与输入
    // 末行同以冒号结尾，这是命令回显不是提示
    if input_line_echoes_colon(input_buf) {
        return None;
    }
    // 提示行必须紧跟含 sudo/doas 的命令回显行（sanitize 把 `\r\n` 变成
    // 两个 `\n`，跳过空段才取得到回显行）
    let prev_line = normalized
        .rsplit('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .nth(1)
        .unwrap_or("");
    if !(prev_line.contains("sudo") || prev_line.contains("doas")) {
        return None;
    }
    if mentions_password {
        // 紧邻回显的裸 Password: 是 sudo 本体的掩码提示（macOS 默认样式、
        // `sudo su -`），要的正是登录密码 → 强置信。其他带密码词的形态
        // （psql 的 "Password for user ..."、mysql 的 "Enter password:"）
        // 是别家在要密码，宁可不报
        return if last_line == "password:" {
            Some(true)
        } else {
            None
        };
    }
    // `sudo -p 'pwd: '` 这类极短自定义提示：内容不可预测 → 弱置信，回车
    // 不确认。行要像提示符（够短、含字母数字），而不是句子片段或全屏
    // 程序的纯冒号行
    (last_line.chars().count() <= 24 && last_line.chars().any(char::is_alphanumeric))
        .then_some(false)
}

async fn run_terminal(
    socket: WebSocket,
    state: AppState,
    host_id: i64,
    q: TerminalQuery,
    sid: &str,
    owner: u64,
) -> anyhow::Result<()> {
    // 0) 先拆分 socket：SSH 认证失败时需要在建连完成前与前端交互（重新输入密码）
    let (mut ws_tx, mut ws_rx) = socket.split();

    // 1) 取主机并解密凭证
    let mut host =
        match service::host::get_with_credentials(&state.db, &state.config.crypto_key, host_id)
            .await
        {
            Ok(h) => h,
            Err(e) => {
                send_fatal(
                    &mut ws_tx,
                    &format!("加载主机配置失败: {e}"),
                    Some("load_host"),
                )
                .await;
                anyhow::bail!("load host: {e}");
            }
        };

    // 跳板机凭证缓存：认证失败重试时原地更新，避免每轮重新解密加载
    let mut jump_host: Option<Host> = match host.jump_host_id {
        Some(jid) => {
            match service::host::get_with_credentials(&state.db, &state.config.crypto_key, jid)
                .await
            {
                Ok(j) => Some(j),
                Err(e) => {
                    send_fatal(
                        &mut ws_tx,
                        &format!("加载跳板机配置失败: {e}"),
                        Some("load_host"),
                    )
                    .await;
                    anyhow::bail!("load jump host: {e}");
                }
            }
        }
        None => None,
    };

    // 2) 建立 SSH session 并注册到全局（配置了跳板机时经 direct-tcpip 双跳）。
    // 主机密钥未确认时向前端弹窗核对指纹，信任写库后重试；认证失败（典型场景：
    // 服务器上改了密码，本地存的还是旧密码）时向前端弹窗请求新密码，可选记住。
    // attempts 只计认证重试（防暴力猜密码），主机密钥确认不消耗次数。
    let mut attempts: u32 = 0;
    // keyboard-interactive（2FA/TOTP）提示的按位置应答序列：弹窗收集后随
    // 重连重放。跳板机与目标机各自可能要求交互，两序列独立累积——单槽
    // 会互相覆盖，双端都要交互时永远无法收敛；密码重输后旧应答序列失效
    let mut kbd_jump: Vec<String> = Vec::new();
    let mut kbd_target: Vec<String> = Vec::new();
    // 建连阶段旁路通道：connect_prepared 内部同步上报阶段变化（TCP/握手/认证），
    // 这里在 select 中转成 ws progress 帧——对建连 future 只轮询不取消，
    // 保证 select 等待进度时不会中断正在进行的建连
    let (stage_tx, mut stage_rx) = watch::channel(ssh_svc::ConnectStage::Tcp);
    let stage_reporter_impl = |stage| {
        let _ = stage_tx.send(stage);
    };
    let stage_reporter: &ssh_svc::StageReporter<'_> = &stage_reporter_impl;
    let session_arc = loop {
        let (jump_kbd, target_kbd): (&[String], &[String]) =
            (kbd_jump.as_slice(), kbd_target.as_slice());
        // 块作用域内完成建连轮询：future 持有 jump_host/host/kbd_* 的借用，
        // 出块即释放，后续 match 分支才能原地更新这些凭证
        let connect_result = {
            let connect_fut = Session::connect_prepared(
                &state.db,
                jump_host.as_ref(),
                &host,
                jump_kbd,
                target_kbd,
                stage_reporter,
            );
            tokio::pin!(connect_fut);
            let mut stages_alive = true;
            // 建连总超时：TCP 阶段已有 15s 限时，这里兜底握手/认证悬挂。
            // deadline 固定，sleep_until 分支到点即触发；认证的用户交互发生在
            // connect_prepared 返回之后的弹窗循环里，不占此处预算
            let connect_deadline = tokio::time::Instant::now() + CONNECT_TOTAL_TIMEOUT;
            loop {
                tokio::select! {
                    res = &mut connect_fut => break res,
                    _ = tokio::time::sleep_until(connect_deadline) => {
                        break Err(AppError::Ssh(format!(
                            "connect: timed out after {}s overall",
                            CONNECT_TOTAL_TIMEOUT.as_secs()
                        )));
                    }
                    changed = stage_rx.changed(), if stages_alive => {
                        match changed {
                            Ok(()) => {
                                let stage = *stage_rx.borrow_and_update();
                                send_progress(&mut ws_tx, stage.as_str()).await;
                            }
                            // 发送端随闭包存活到建连结束，不会 drop；防御性停用分支避免忙轮询
                            Err(_) => stages_alive = false,
                        }
                    }
                }
            }
        };
        match connect_result {
            Ok(s) => break Arc::new(s),
            Err(AppError::HostKeyVerify {
                host_id: failed_id,
                addr,
                port,
                key_type,
                fingerprint,
                previous,
            }) => {
                let label = format!("{addr}:{port}");
                match request_hostkey_confirm(
                    &mut ws_tx,
                    &mut ws_rx,
                    failed_id,
                    &label,
                    &key_type,
                    &fingerprint,
                    previous.as_deref(),
                )
                .await
                {
                    Some(true) => {
                        if let Err(e) = service::known_host::trust(
                            &state.db,
                            &addr,
                            port,
                            &key_type,
                            &fingerprint,
                        )
                        .await
                        {
                            send_fatal(&mut ws_tx, &format!("保存主机指纹失败: {e}"), None).await;
                            anyhow::bail!("save trusted host key failed: {e}");
                        }
                        log::info!("host key trusted for {label} ({key_type})");
                        // 信任写库后继续循环重试建连
                    }
                    _ => {
                        send_fatal(
                            &mut ws_tx,
                            "主机密钥未被信任，连接已取消",
                            Some("hostkey_rejected"),
                        )
                        .await;
                        anyhow::bail!("host key rejected for {label}");
                    }
                }
            }
            Err(AppError::AuthFailed { host_id: failed_id }) => {
                attempts += 1;
                if attempts >= MAX_AUTH_ATTEMPTS {
                    send_fatal(
                        &mut ws_tx,
                        "多次认证失败，已停止重试",
                        Some("auth_exhausted"),
                    )
                    .await;
                    anyhow::bail!("ssh auth failed after {attempts} attempts");
                }
                let is_jump = jump_host.as_ref().is_some_and(|j| j.id == failed_id);
                let target: &mut Host = if is_jump {
                    jump_host.as_mut().unwrap()
                } else {
                    &mut host
                };
                let label = format!("{}@{}:{}", target.username, target.addr, target.port);
                match request_new_password(&mut ws_tx, &mut ws_rx, failed_id, &label).await {
                    Some((pwd, remember)) => {
                        if remember {
                            if let Err(e) = service::host::update_password_only(
                                &state.db,
                                &state.config.crypto_key,
                                failed_id,
                                &pwd,
                            )
                            .await
                            {
                                log::warn!("save updated password for host {failed_id}: {e}");
                            }
                        }
                        target.password = Some(pwd);
                        // 密码已变更：此前收集的 keyboard-interactive 应答序列失效
                        kbd_jump.clear();
                        kbd_target.clear();
                    }
                    None => {
                        send_fatal(&mut ws_tx, "认证已取消", Some("auth_cancelled")).await;
                        anyhow::bail!("auth cancelled by user");
                    }
                }
            }
            Err(AppError::KeyboardInteractiveRequired {
                host_id: failed_id,
                name,
                instructions,
                prompts,
                given,
            }) => {
                attempts += 1;
                if attempts >= MAX_AUTH_ATTEMPTS {
                    send_fatal(
                        &mut ws_tx,
                        "多次认证失败，已停止重试",
                        Some("auth_exhausted"),
                    )
                    .await;
                    anyhow::bail!("ssh keyboard-interactive failed after {attempts} attempts");
                }
                let is_jump = jump_host.as_ref().is_some_and(|j| j.id == failed_id);
                let target: &mut Host = if is_jump {
                    jump_host.as_mut().unwrap()
                } else {
                    &mut host
                };
                let label = format!("{}@{}:{}", target.username, target.addr, target.port);
                match request_kbd_answers(
                    &mut ws_tx,
                    &mut ws_rx,
                    failed_id,
                    &label,
                    &name,
                    &instructions,
                    &prompts,
                )
                .await
                {
                    Some(answers) => {
                        // 完整重放序列 = 已自动应答项（密码式提示）+ 用户输入，
                        // 与本次连接的提示出现顺序一一对应，按归属机器独立累积
                        let mut full = given;
                        full.extend(answers);
                        if is_jump {
                            kbd_jump = full;
                        } else {
                            kbd_target = full;
                        }
                    }
                    None => {
                        send_fatal(&mut ws_tx, "认证已取消", Some("auth_cancelled")).await;
                        anyhow::bail!("keyboard-interactive auth cancelled by user");
                    }
                }
            }
            Err(AppError::KeyPassphraseRequired { host_id: failed_id }) => {
                attempts += 1;
                if attempts >= MAX_AUTH_ATTEMPTS {
                    send_fatal(
                        &mut ws_tx,
                        "多次认证失败，已停止重试",
                        Some("auth_exhausted"),
                    )
                    .await;
                    anyhow::bail!("ssh key passphrase failed after {attempts} attempts");
                }
                let is_jump = jump_host.as_ref().is_some_and(|j| j.id == failed_id);
                let target: &mut Host = if is_jump {
                    jump_host.as_mut().unwrap()
                } else {
                    &mut host
                };
                let label = format!("{}@{}:{}", target.username, target.addr, target.port);
                let hint = if target.key_passphrase.is_some() {
                    "passphrase 不正确或已变更，请重新输入"
                } else {
                    "该私钥已加密，请输入 passphrase"
                };
                match request_new_passphrase(&mut ws_tx, &mut ws_rx, failed_id, &label, hint).await
                {
                    Some((passphrase, remember)) => {
                        if remember {
                            if let Err(e) = service::host::update_key_passphrase_only(
                                &state.db,
                                &state.config.crypto_key,
                                failed_id,
                                &passphrase,
                            )
                            .await
                            {
                                log::warn!("save updated key passphrase for host {failed_id}: {e}");
                            }
                        }
                        target.key_passphrase = Some(passphrase);
                    }
                    None => {
                        send_fatal(&mut ws_tx, "认证已取消", Some("auth_cancelled")).await;
                        anyhow::bail!("key passphrase prompt cancelled by user");
                    }
                }
            }
            Err(e) => {
                // 未连上的建连失败（拒绝/超时/DNS 等）：分类后下发 fatal 帧，
                // 前端据此做 i18n 全局提示并保留标签页，而不是无声地关掉
                let code = classify_connect_failure(&e);
                // AppError::Ssh 的 Display 自带 "ssh error: " 前缀，剥掉避免与"连接失败"叠词
                let detail = e.to_string();
                let detail = detail.trim_start_matches("ssh error: ");
                send_fatal(&mut ws_tx, &format!("连接失败：{detail}"), code).await;
                return Err(anyhow::anyhow!("ssh connect: {e}"));
            }
        }
    };
    // 把 sid 写入 client handler，使远程转发回连能路由到本会话
    session_arc.attach_sid(sid).await;
    ssh_svc::set_client(sid.to_string(), session_arc.clone(), owner).await;
    log::info!("[{sid}] ssh session established (host {host_id})");

    // 认证前服务器横幅（SSH_MSG_USERAUTH_BANNER）：转发给前端在终端展示，
    // 与 ssh CLI 在输密码前显示的行为对齐
    if let Some(banner) = session_arc.take_banner().await {
        let msg = serde_json::json!({ "kind": "banner", "text": banner }).to_string();
        let _ = ws_tx.send(Message::Text(msg.into())).await;
    }

    // 3) 打开终端 channel 并请求 shell。必须先于 SFTP 子通道：OpenSSH 只对同一
    //    连接上的第一个会话打印 Last login/MOTD，先开 sftp 子系统会让 shell 会话
    //    的欢迎信息（Last login / uname / Welcome...）整体消失，提示符前一片空白
    //    （阿里云 Debian 13 实测复现）。
    send_progress(&mut ws_tx, "shell").await;
    let mut channel = match session_arc.channel_open_session().await {
        Ok(c) => c,
        Err(e) => {
            send_fatal(
                &mut ws_tx,
                &format!("打开终端会话失败: {e}"),
                Some("open_session"),
            )
            .await;
            anyhow::bail!("open session channel: {e}");
        }
    };
    if let Err(e) = channel
        .request_pty(false, &q.term, q.cols, q.rows, 0, 0, &[])
        .await
    {
        send_fatal(
            &mut ws_tx,
            &format!("打开终端会话失败: {e}"),
            Some("open_session"),
        )
        .await;
        anyhow::bail!("request pty: {e}");
    }
    if let Err(e) = channel.request_shell(true).await {
        send_fatal(
            &mut ws_tx,
            &format!("打开终端会话失败: {e}"),
            Some("open_session"),
        )
        .await;
        anyhow::bail!("request shell: {e}");
    }

    // 4) sftp 子通道预热：放后台任务执行。open_sftp 在堡垒机上可能很慢
    //    （GateShell 的 sftp 是惰性仿真代理，后续会话初始化实测 >10s）甚至
    //    挂死（对 subsystem 请求不回应的设备），同步执行会拖住 ready 与
    //    中继循环；预热晚到期间 SFTP 面板列表报未开，比整条终端卡死好得多，
    //    挂死场景由 open_sftp 内部的 SFTP_OPEN_TIMEOUT 兜底。
    // 重连复用同一 sid：先记住此前的提权状态，open_sftp 会把它覆盖成普通会话，
    // 随后在后台任务里恢复提权。
    let sftp_was_elevated = ssh_svc::get_sftp_elevated(sid).await;

    // 创建终端命令注入 / 输出广播通道（供 POST /api/ssh/send/{sid} 使用）
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<String>();
    let (output_tx, _) = broadcast::channel::<String>(64);
    ssh_svc::set_terminal_channels(
        sid,
        cmd_tx,
        output_tx.clone(),
        owner,
        ssh_svc::TerminalMeta {
            kind: "ssh",
            host_id: Some(host_id),
        },
    )
    .await;

    // 把 sid 通知客户端
    let ready = serde_json::to_string(&ReadyMsg { kind: "ready", sid })?;
    let _ = ws_tx.send(Message::Text(ready.into())).await;
    log::debug!("[{sid}] terminal ready sent, probing shell before relay loop");

    // sudo 密码自动填充：检测到密码提示时通知前端，
    // 前端拦截回车发送 sudo_fill，后端注入已保存的密码。
    let sudo_password = host.password.clone();

    // sftp 预热 + 重连提权恢复（后台任务，见上方第 4 步说明）：
    // 该 sid 此前是提权会话时，用主机密码重新提权（NOPASSWD 时
    // open_sftp_elevated 内部走免密分支）。失败仅降级为普通会话并记日志；
    // 提权链路依赖多条 exec，对 exec 不回应的设备由 SFTP_RE_ELEVATE_TIMEOUT 兜底。
    // 堡垒机同样预热：GateShell 类网关的 sftp 根目录是主机列表，进入主机
    // 目录即可代理目标机文件，面板按此手动导航（不随终端选中的主机联动）。
    let warm_task = {
        let warm_session = Arc::clone(&session_arc);
        let warm_sid = sid.to_string();
        let warm_password = sudo_password.clone();
        tokio::spawn(async move {
            // 先取提权目标用户：open_sftp 会清掉映射，恢复须在清除前捕获。
            // 两次提交都带 owner，旧代任务即使晚到也不能覆盖新连接。
            let elevate_user = ssh_svc::get_sftp_elevate_user(&warm_sid).await;
            if let Err(e) = warm_session.open_sftp_owned(&warm_sid, owner).await {
                log::warn!("open sftp for sid={warm_sid} failed: {e}");
            }
            if sftp_was_elevated {
                let re_elevate = tokio::time::timeout(
                    SFTP_RE_ELEVATE_TIMEOUT,
                    warm_session.open_sftp_elevated_owned(
                        &warm_sid,
                        warm_password.as_deref(),
                        elevate_user.as_deref(),
                        None,
                        owner,
                    ),
                )
                .await;
                match re_elevate {
                    Ok(Ok(_)) => {
                        log::info!("sftp session {warm_sid} re-elevated after reconnect")
                    }
                    Ok(Err(e)) => {
                        log::warn!("re-elevate sid={warm_sid} failed: {e}; sftp stays non-elevated")
                    }
                    Err(_) => log::warn!(
                        "[{warm_sid}] sftp re-elevate timed out after {SFTP_RE_ELEVATE_TIMEOUT:?}; \
                         sftp stays non-elevated"
                    ),
                }
            }
        })
    };

    // 每提示符遥测钩子 / 完成标记：探测远端登录 shell（exec 无 pty，不影响
    // 欢迎信息），按 shell 家族决定完成信号方案（见 resolve_completion）。
    // 经 cmd_tx 写入：中继循环启动后它是写进交互 channel 的第一笔数据，
    // 此时用户尚未来得及输入，不会与用户命令行交错。
    //
    // 探测必须带硬超时：部分堡垒机/appliance（GateShell 实测）对 exec 请求
    // 既不回 channel_success 也不关通道，execute 会永久挂起——而探测位于
    // 中继循环启动之前，挂起等于整条转发链路（shell 输出 + 键盘输入）从未
    // 启动，表现为「认证成功但终端全空白」。超时即放弃遥测钩子（降级
    // CompletionMode::None）；探针跑在独立通道上，弃置它不影响交互通道。
    // 建连 hook 与每次命令注入的 marker 回显各有独立生命周期，不能复用同一个
    // 剥离器：后者按注入形态重置，前者仍须继续处理慢启动 shell 的迟到回显。
    let mut hook_echo_strip: Option<CwdEchoStripper> = None;
    let mut marker_echo_strip: Option<CwdEchoStripper> = None;
    // 请求级 9;11 marker 回显的常驻剥离器：认形态不认 uuid，覆盖排队场景下
    // 延迟到后一次注入之后才出现的旧 marker 回显。
    let mut request_marker_filter = RequestMarkerFilter::new();
    let mut loose_echo_filter: Option<LooseEchoFilter> = None;
    // 远端 tmux 可用性（随 shell 探测同一次 exec 顺带得出）；None = 未知
    // （堡垒机跳过探测 / exec 失败或超时 / 输出整体不可用）
    let mut tmux_installed: Option<bool> = None;
    // 堡垒机会话跳过探测与遥测注入：exec 与注入行都落在堡垒机的菜单 shell 上
    // （目标机 shell 在嵌套中继之内，钩子本就够不着），注入反而会往菜单 TUI
    // 打垃圾输入。命令完成检测随之按无遥测降级（与 exec 不响应的设备同路径）。
    if !host.bastion {
        let probe =
            tokio::time::timeout(SHELL_PROBE_TIMEOUT, session_arc.execute(SHELL_PROBE)).await;
        match probe {
            Ok(Ok(res)) => {
                let mut lines = res.stdout.trim().lines();
                let shell = lines.next().unwrap_or("").trim();
                let binsh = lines.next().unwrap_or("").trim();
                let tmux = lines.next().unwrap_or("").trim();
                // 第一行为空说明探测输出整体不可用（csh 等对整行语法报错、
                // 什么都没执行）：tmux 状态按未知处理，前端不据此提示
                tmux_installed = if shell.is_empty() {
                    None
                } else {
                    Some(!tmux.is_empty())
                };
                let (line, mode) = resolve_completion(shell, binsh, q.cwd_report);
                if mode != ssh_svc::CompletionMode::None {
                    ssh_svc::set_terminal_completion(sid, mode, owner).await;
                }
                if let Some(line) = line {
                    match ssh_svc::get_terminal_sender(sid).await {
                        Ok(sender) => {
                            let _ = sender.send(line.clone());
                            // 注入行会被回显进输出流：武装剥离器，转发前移除其首次出现
                            let trimmed = line.trim_end_matches('\n');
                            hook_echo_strip = Some(CwdEchoStripper::new(trimmed).with_label(sid));
                            // 宽松兜底：整行逐字节匹配在流被中继改写或回显迟到
                            // 时会漏，按标记 token 盲吞兜住（见 LooseEchoFilter）
                            loose_echo_filter = LooseEchoFilter::new(trimmed, sid);
                        }
                        Err(e) => log::debug!("terminal sender missing for telemetry hook: {e}"),
                    }
                }
                // marker 会话不在此处武装：剥离目标随每次注入形态不同（后缀
                // 并入式/独立上报行退路），由 cmd_rx 写入时按需重置
            }
            Ok(Err(e)) => log::debug!("detect remote shell for telemetry hook failed: {e}"),
            Err(_) => {
                log::warn!(
                    "[{sid}] shell probe timed out after {SHELL_PROBE_TIMEOUT:?}; \
                     telemetry hooks skipped (exec likely unsupported by server)"
                );
            }
        }
    }

    // 探测结果无条件下发前端（堡垒机/exec 失败或超时 → tmux_installed = None），
    // 前端收到后执行 ssh 会话的初始命令注入（tmux 集成 / 连接后自动执行）。
    // 注意须在探测之后、中继循环启动之前发送：注入行经前端 cmd 帧排队，
    // 中继循环启动后作为交互 channel 的首笔数据写入 PTY
    let env = serde_json::to_string(&EnvMsg {
        kind: "env",
        tmux_installed,
    })?;
    let _ = ws_tx.send(Message::Text(env.into())).await;

    // 会话中断原因（session_end 帧下发给前端展示）：ExitStatus=shell 正常退出，
    // channel 收发错误按 russh 错误细分（心跳超时/服务器断开/网络错误），
    // 前端主动关 ws 的路径置 None 不发帧
    let mut session_end_code: Option<&'static str> = None;
    let mut sudo_buf: Vec<u8> = Vec::with_capacity(PROMPT_BUF_LIMIT);
    let mut terminal_input_buf: Vec<u8> = Vec::with_capacity(INPUT_BUF_LIMIT);
    // sudo 提示待填充状态（Some = 命中时刻）：之后一旦有新输出（下一次
    // 按键回显、命令的后续输出）或新的键盘输入立即作废并通知前端撤条。
    // 真实密码提示等待期间终端静默且用户不该敲键；误报命中后必然跟着
    // 新输出/输入。作废后不再注入，杜绝把密码打进明文回显 / 命令行 /
    // shell history
    let mut sudo_prompt_pending_at: Option<std::time::Instant> = None;
    // 广播（AI 收集副本）的 UTF-8 尾缓冲：多字节字符跨块时扣留待续，
    // 终端 WS 路径仍走原始字节，不受影响
    let mut utf8_tail: Vec<u8> = Vec::new();
    // ZMODEM 会话激活标志：前端检测到 rz/sz 起始帧并发 zmodem_state 置位，
    // 会话结束再撤销。激活期间输出旁路回显剥离与 sudo 提示检测（ZMODEM
    // 二进制流被误吞会损坏传输，被误匹配会弹密码框），空闲保活 NUL 也暂停
    //（混入 rz 的输入流会破坏帧定界）
    let mut zmodem_active = false;

    // idle 定时发送空字符保活：每隔该秒数向 PTY 发送 \x00（对终端无害，可防止
    // NAT/防火墙超时断连，且属 shell 输入可重置 TMOUT 类空闲超时）。生效间隔在
    // select 分支内逐次判定：主机显式配置 idle_send_interval > 0 优先；未配置但
    // 该会话有 AI sidecar 在跑时按 AI_AUTO_IDLE_SECS 自动启用（AI 思考/执行间隙
    // PTY 静默，shell 层空闲超时会杀会话）；其余禁用、低频自醒轮询 sidecar 拉起。
    // 注意：任何状态下都不能给超大 Duration 充当"永不触发"，tokio sleep / reset
    // 内部会算 Instant + duration，超出 Instant 表示范围会直接 panic
    // （overflow when adding duration to instant），表现为会话建立后瞬间
    // WebSocket 1006 断开。timer 本身永远挂着安全占位时长，启用与否只由分支体判定。
    let host_idle_secs = host.idle_send_interval.unwrap_or(0);
    let idle_dur = Duration::from_secs(if host_idle_secs > 0 {
        host_idle_secs as u64
    } else {
        IDLE_POLL_SECS
    });
    let idle_timer = tokio::time::sleep(idle_dur);
    tokio::pin!(idle_timer);
    // EOF 宽限定时器：收到 EOF 才启用（select 分支有 eof_seen 守卫），
    // 到期仍未见 exit-status/close 时按会话结束收尾
    let eof_grace = tokio::time::sleep(SESSION_EOF_GRACE);
    tokio::pin!(eof_grace);
    let mut eof_seen = false;
    // 回显剥离器扣留超时冲刷定时器：任一剥离器在 Data 分支链尾仍扣着跨块
    // 尾部时武装（前缀扣留会误扣用户键入的回显，见 ECHO_HOLD_TTL 注释），
    // 到点由冲刷分支取走扣留字节上屏
    let hold_timer = tokio::time::sleep(ECHO_HOLD_TTL);
    tokio::pin!(hold_timer);
    let mut echo_hold_armed = false;

    let closed = false;
    loop {
        tokio::select! {
            // 外部命令注入（POST /api/ssh/send/{sid}）
            Some(data) = cmd_rx.recv() => {
                // 9;11 请求级 marker 注入后武装常驻剥离器；此前 feed 直通，
                // 普通会话（从未 AI/Agent 注入）的键入回显不做前缀扣留
                if data
                    .trim_end_matches('\n')
                    .lines()
                    .last()
                    .is_some_and(|l| is_request_marker_line(l.trim()))
                {
                    request_marker_filter.arm();
                }
                if let Err(e) = channel.data(data.as_bytes()).await {
                    session_end_code = Some(classify_session_end_err(&e));
                    break;
                }
                // 每次注入的 marker 使用独立剥离器：sh 后缀只剥 `; printf …`
                // （命令文本保留可见），独立上报行与 hooked 请求级结束命令剥整行。
                if let Some(target) = marker_strip_target(&data) {
                    if let Some(old) = marker_echo_strip.as_mut() {
                        let pending = old.take_pending();
                        if !pending.is_empty() {
                            let _ = output_tx.send(String::from_utf8_lossy(&pending).to_string());
                            if ws_tx.send(Message::Binary(pending.into())).await.is_err() { break; }
                        }
                    }
                    marker_echo_strip = Some(CwdEchoStripper::unbounded(target));
                }
                reset_terminal_idle(&mut idle_timer, host_idle_secs, sid);
            }
            msg = ws_rx.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        let s = text.as_str();
                        if s.starts_with('{') && s.ends_with('}') {
                            if let Ok(cm) = serde_json::from_str::<ClientMsg>(s) {
                                match cm {
                                    ClientMsg::Cmd { data } => {
                                        // 命中提示后用户又敲了键：说明当前不是在等
                                        // 密码（或用户选择手输），待填充立即作废
                                        if sudo_prompt_pending_at.take().is_some() {
                                            let _ = ws_tx.send(Message::Text(
                                                "{\"kind\":\"sudo_prompt_gone\"}".to_string().into(),
                                            ))
                                            .await;
                                        }
                                        push_limited(
                                            &mut terminal_input_buf,
                                            data.as_bytes(),
                                            INPUT_BUF_LIMIT,
                                        );
                                        if let Err(e) = channel.data(data.as_bytes()).await {
                                            session_end_code = Some(classify_session_end_err(&e));
                                            break;
                                        }
                                        reset_terminal_idle(&mut idle_timer, host_idle_secs, sid);
                                    }
                                    ClientMsg::Resize { cols, rows } => {
                                        let _ = channel.window_change(cols, rows, 0, 0).await;
                                    }
                                    ClientMsg::Ping => {
                                        let _ = ws_tx.send(Message::Text("{\"kind\":\"pong\"}".to_string().into())).await;
                                    }
                                    ClientMsg::SudoFill => {
                                        // 只有待填充状态仍新鲜（其后无输出/按键，且
                                        // 未超时）才注入。拒绝时回 sudo_fill_result，
                                        // 前端据此撤掉提示条
                                        let accepted = sudo_prompt_pending_at
                                            .take()
                                            .is_some_and(|t| t.elapsed() < SUDO_FILL_MAX_AGE)
                                            && sudo_password
                                                .as_deref()
                                                .is_some_and(|p| !p.is_empty());
                                        if accepted {
                                            let payload =
                                                format!("{}\r", sudo_password.as_deref().unwrap_or(""));
                                            if let Err(e) = channel.data(payload.as_bytes()).await {
                                                session_end_code = Some(classify_session_end_err(&e));
                                                break;
                                            }
                                            reset_terminal_idle(&mut idle_timer, host_idle_secs, sid);
                                        }
                                        let result = serde_json::json!({
                                            "kind": "sudo_fill_result",
                                            "accepted": accepted
                                        })
                                        .to_string();
                                        let _ = ws_tx.send(Message::Text(result.into())).await;
                                    }
                                    ClientMsg::ZmodemState { active } => {
                                        if zmodem_active != active {
                                            zmodem_active = active;
                                            if active {
                                                // 进入传输：清掉 sudo 待填充态与提示
                                                // 缓冲，防历史残留误弹窗
                                                sudo_prompt_pending_at.take();
                                                sudo_buf.clear();
                                            }
                                        }
                                    }
                                    // 会话已建立后迟到的认证/主机密钥帧：忽略
                                    ClientMsg::AuthResponse { .. } | ClientMsg::AuthCancel => {}
                                    ClientMsg::KbdAuthResponse { .. } => {}
                                    ClientMsg::HostKeyResponse { .. } => {}
                                }
                            } else if let Err(e) = channel.data(s.as_bytes()).await {
                                session_end_code = Some(classify_session_end_err(&e));
                                break;
                            } else {
                                reset_terminal_idle(&mut idle_timer, host_idle_secs, sid);
                            }
                        } else if let Err(e) = channel.data(s.as_bytes()).await {
                            session_end_code = Some(classify_session_end_err(&e));
                            break;
                        } else {
                            reset_terminal_idle(&mut idle_timer, host_idle_secs, sid);
                        }
                    }
                    Some(Ok(Message::Binary(b))) => {
                        if let Err(e) = channel.data(&b[..]).await {
                            session_end_code = Some(classify_session_end_err(&e));
                            break;
                        }
                        reset_terminal_idle(&mut idle_timer, host_idle_secs, sid);
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        log::warn!("ws recv error sid={sid}: {e}");
                        break;
                    }
                }
            }
            ssh_msg = channel.wait() => {
                match ssh_msg {
                    Some(ChannelMsg::Data { ref data }) => {
                        log::debug!("[{sid}] ssh→ws {}B", data.len());
                        // ZMODEM 会话期间整体旁路两级回显剥离：二进制帧被误吞
                        // 会直接损坏传输（CRC 重传扛不住持续丢字节）
                        let bytes = if zmodem_active {
                            data.to_vec()
                        } else {
                            // 建连 hook 回显剥离：未武装时原样透传
                            match hook_echo_strip.as_mut() {
                                Some(s) => s.feed(data),
                                None => data.to_vec(),
                            }
                        };
                        // 宽松兜底过滤器接管建连 hook 主剥离器漏掉的回显（迟到/
                        // 预算耗尽/流被改写）
                        let bytes = if zmodem_active {
                            bytes
                        } else {
                            match loose_echo_filter.as_mut() {
                                Some(f) => f.feed(&bytes),
                                None => bytes,
                            }
                        };
                        // 命令 marker 剥离器独立串联，重置它不会丢失建连 hook 状态。
                        let bytes = if zmodem_active {
                            bytes
                        } else {
                            match marker_echo_strip.as_mut() {
                                Some(s) => s.feed(&bytes),
                                None => bytes,
                            }
                        };
                        // 请求级 9;11 回显常驻剥离（认形态不认 uuid），覆盖排队
                        // 场景下延迟到达的旧 marker 回显；ZMODEM 期间同样旁路。
                        let bytes = if zmodem_active {
                            bytes
                        } else {
                            request_marker_filter.feed(&bytes)
                        };
                        // 先完成对 bytes 的全部借用（sudo 检测缓冲 + 有订阅者时的
                        // 广播副本），再把它整体移入 WS 帧——每 chunk 省一次全量
                        // clone（与 serial/telnet 中继同款写法）。广播仅在确有
                        // 订阅者（POST /api/ssh/send 的输出收集）时才做 lossy
                        // 转换，零订阅者的常态下不白白分配 String。
                        // sudo 检测缓冲在 ZMODEM 会话期间不积累：二进制流会污染
                        // 缓冲，退出传输后被 detect 误匹配
                        if !zmodem_active {
                            push_limited(&mut sudo_buf, &bytes, PROMPT_BUF_LIMIT);
                        }
                        if output_tx.receiver_count() > 0 {
                            let _ = output_tx.send(util::utf8_safe(&mut utf8_tail, &bytes));
                        }
                        if !bytes.is_empty()
                            && ws_tx
                                .send(Message::Binary(bytes.into()))
                                .await
                                .is_err()
                        {
                            break;
                        }

                        // ZMODEM 会话期间不做 sudo 提示扫描：二进制流可能被
                        // 误匹配成 "password:" 类提示，在传输中途弹出密码框
                        if !zmodem_active {
                            // 待填充状态失效检查先行：命中后紧随的任何输出都说明
                            // 不是真实提示（真实提示等待期间终端静默），立即作废
                            // 并让前端撤掉提示条，防止之后回车把密码注入明文回显
                            if sudo_prompt_pending_at.take().is_some() {
                                let _ = ws_tx.send(Message::Text(
                                    "{\"kind\":\"sudo_prompt_gone\"}".to_string().into(),
                                ))
                                .await;
                            }
                            let prompt_tier = detect_sudo_prompt_tier(&sudo_buf, &terminal_input_buf)
                                .filter(|_| sudo_password.as_deref().is_some_and(|p| !p.is_empty()));
                            if let Some(strong) = prompt_tier {
                                sudo_buf.clear();
                                // 命中后必须同时清空输入缓冲：否则旧 sudo 命令一直留在
                                // 最近输入里，本次提权完成后命令输出中普通的冒号
                                // 结尾行（apt 的 "The following ... installed:" 等）会被
                                // 反复误判成新的密码提示，前端跟着反复弹出。
                                terminal_input_buf.clear();
                                sudo_prompt_pending_at = Some(std::time::Instant::now());
                                let frame = if strong {
                                    "{\"kind\":\"sudo_prompt\",\"tier\":\"strong\"}"
                                } else {
                                    "{\"kind\":\"sudo_prompt\",\"tier\":\"weak\"}"
                                };
                                let _ = ws_tx
                                    .send(Message::Text(frame.to_string().into()))
                                    .await;
                            }
                        }
                        reset_terminal_idle(&mut idle_timer, host_idle_secs, sid);
                    }
                    Some(ChannelMsg::ExtendedData { ref data, ext: _ }) => {
                        let bytes = data.to_vec();
                        // 同 Data 分支：先借用（sudo 缓冲 + 有订阅者时的广播副本）
                        // 后移入 WS 帧，省一次 clone；广播零订阅者时跳过 lossy 转换
                        if !zmodem_active {
                            push_limited(&mut sudo_buf, &bytes, PROMPT_BUF_LIMIT);
                        }
                        if output_tx.receiver_count() > 0 {
                            let _ = output_tx.send(util::utf8_safe(&mut utf8_tail, &bytes));
                        }
                        if ws_tx.send(Message::Binary(bytes.into())).await.is_err() { break; }

                        // ZMODEM 会话期间不做 sudo 提示扫描（同 Data 分支）；
                        // stderr 文本（lrzsz 报错等）仍然转发上屏
                        if !zmodem_active {
                            // 部分服务端/程序会把密码提示写到 stderr；这里同样参与识别。
                            // 待填充状态失效检查先行：命中后紧随的任何输出都说明
                            // 不是真实提示（真实提示等待期间终端静默），立即作废
                            // 并让前端撤掉提示条，防止之后回车把密码注入明文回显
                            if sudo_prompt_pending_at.take().is_some() {
                                let _ = ws_tx.send(Message::Text(
                                    "{\"kind\":\"sudo_prompt_gone\"}".to_string().into(),
                                ))
                                .await;
                            }
                            let prompt_tier = detect_sudo_prompt_tier(&sudo_buf, &terminal_input_buf)
                                .filter(|_| sudo_password.as_deref().is_some_and(|p| !p.is_empty()));
                            if let Some(strong) = prompt_tier {
                                sudo_buf.clear();
                                terminal_input_buf.clear();
                                sudo_prompt_pending_at = Some(std::time::Instant::now());
                                let frame = if strong {
                                    "{\"kind\":\"sudo_prompt\",\"tier\":\"strong\"}"
                                } else {
                                    "{\"kind\":\"sudo_prompt\",\"tier\":\"weak\"}"
                                };
                                let _ = ws_tx
                                    .send(Message::Text(frame.to_string().into()))
                                    .await;
                            }
                        }
                        // 任一剥离器在链尾仍扣着跨块尾部：武装冲刷定时器。
                        // 前缀扣留会误扣用户键入的回显（见 ECHO_HOLD_TTL 注释），
                        // 只在「无扣留 → 有扣留」的跳变时设定超时点，同一次
                        // burst 的后续块不重置计时，保证扣留最长存续一个 TTL。
                        let any_held = hook_echo_strip.as_ref().is_some_and(CwdEchoStripper::has_pending)
                            || loose_echo_filter.as_ref().is_some_and(LooseEchoFilter::has_pending)
                            || marker_echo_strip.as_ref().is_some_and(CwdEchoStripper::has_pending)
                            || request_marker_filter.has_pending();
                        if any_held {
                            if !echo_hold_armed {
                                echo_hold_armed = true;
                                hold_timer
                                    .as_mut()
                                    .reset(tokio::time::Instant::now() + ECHO_HOLD_TTL);
                            }
                        } else {
                            echo_hold_armed = false;
                        }
                        reset_terminal_idle(&mut idle_timer, host_idle_secs, sid);
                    }
                    // exit-status = 正常退出；exit-signal = 进程被信号杀死
                    // （kill -9 等），sshd 以 exit-signal 代替 exit-status
                    Some(ChannelMsg::ExitStatus { .. }) | Some(ChannelMsg::ExitSignal { .. }) => {
                        // shell 正常退出（用户 exit / 命令结束），非异常断开。
                        // 此分支会主动关闭 ws，session_end 帧必须先于 close 发出
                        session_end_code = Some("session_exited");
                        let _ = ws_tx
                            .send(Message::Text(
                                "{\"kind\":\"session_end\",\"code\":\"session_exited\"}".into(),
                            ))
                            .await;
                        if !closed {
                            let _ = channel.eof().await;
                            let _ = ws_tx.close().await;
                            let _ = channel.close().await;
                        }
                        break;
                    }
                    // EOF 只是远端停止输出：退出流程中 EOF 先于 exit-status 到达，
                    // 在此 break 会把正常 exit 误报成"服务器关闭了会话通道"。
                    // 继续等 ExitStatus / Close，靠 eof 宽限定时器防个别设备只发 EOF
                    Some(ChannelMsg::Eof) => {
                        eof_seen = true;
                        eof_grace.as_mut().reset(tokio::time::Instant::now() + SESSION_EOF_GRACE);
                    }
                    Some(ChannelMsg::Close) | None => {
                        // 已见 EOF = 程序输出已结束（正常退出的兜底，缺 exit-status 帧）；
                        // 未见 EOF 的 Close/None = 服务端突兀关闭（重启/被强杀）
                        session_end_code = Some(if eof_seen {
                            "session_exited"
                        } else {
                            "channel_closed"
                        });
                        break;
                    }
                    _ => {}
                }
            }
            _ = &mut idle_timer => {
                // 生效间隔逐次判定：显式配置 > AI sidecar 自动 > 禁用（轮询自醒，
                // 顺带覆盖 sidecar 中途退出回到禁用态）
                let eff_secs = effective_idle_secs(host_idle_secs, sid);
                if eff_secs > 0 {
                    // sudo 密码提示等待期不发：NUL 会混入密码输入导致认证失败；
                    // ZMODEM 会话期间也不发：NUL 混入 rz 输入流会破坏帧定界
                    if sudo_prompt_pending_at.is_none() && !zmodem_active {
                        if let Err(e) = channel.data(&[0u8][..]).await {
                            session_end_code = Some(classify_session_end_err(&e));
                            break;
                        }
                    }
                    reset_idle(&mut idle_timer, Duration::from_secs(eff_secs));
                } else {
                    reset_terminal_idle(&mut idle_timer, host_idle_secs, sid);
                }
            }
            _ = &mut hold_timer, if echo_hold_armed => {
                echo_hold_armed = false;
                let (bytes, still_held) = flush_echo_pending(
                    &mut hook_echo_strip,
                    &mut loose_echo_filter,
                    &mut marker_echo_strip,
                    &mut request_marker_filter,
                );
                if !bytes.is_empty() {
                    push_limited(&mut sudo_buf, &bytes, PROMPT_BUF_LIMIT);
                    if output_tx.receiver_count() > 0 {
                        let _ = output_tx.send(util::utf8_safe(&mut utf8_tail, &bytes));
                    }
                    if ws_tx.send(Message::Binary(bytes.into())).await.is_err() {
                        session_end_code = Some("channel_closed");
                        break;
                    }
                }
                if still_held {
                    // 下游重新扣住了冲出的字节（如 hook 冲出的 __arc 前缀被
                    // 宽松过滤器再扣）：重新武装定时器，最长再等一个 TTL
                    echo_hold_armed = true;
                    hold_timer
                        .as_mut()
                        .reset(tokio::time::Instant::now() + ECHO_HOLD_TTL);
                }
            }
            _ = &mut eof_grace, if eof_seen => {
                session_end_code = Some("session_exited");
                break;
            }
        }
    }

    // 预热任务不得越过本连接生命周期；owner 提交校验是第二道防线。
    warm_task.abort();
    let _ = warm_task.await;

    // 冲刷 UTF-8 尾缓冲：最后一块可能停在多字节字符中间
    let tail_text = util::utf8_flush(&mut utf8_tail);
    if !tail_text.is_empty() {
        let _ = output_tx.send(tail_text);
    }

    // 会话中断原因下发（session_exited 已在 ExitStatus 分支先行发送）：
    // 前端据此展示本地化断开原因（心跳超时/服务器断开/网络错误/通道关闭），
    // 替代过去只能看到 "连接已关闭（code=1006）" 的盲区
    if let Some(code) = session_end_code {
        if code != "session_exited" {
            let payload = serde_json::json!({ "kind": "session_end", "code": code }).to_string();
            let _ = ws_tx.send(Message::Text(payload.into())).await;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_default_sudo_prompt() {
        let output = b"user@host:~$ sudo -l\r\n[sudo] password for user: ";
        assert!(detect_sudo_password_prompt(output, b"sudo -l\r"));
    }

    #[test]
    fn detects_prompt_with_ansi_sequences() {
        // sudo 的提示独占一行（PS1 行在其前）；本用例验证 ANSI 序列剥离
        let output = b"\x1b[1;32muser@host\x1b[0m:~$ \r\n\x1b[36m[sudo] password for user:\x1b[0m ";
        assert!(detect_sudo_password_prompt(output, b""));
    }

    #[test]
    fn detects_localized_sudo_prompt() {
        let output = "[sudo] user 的密码：".as_bytes();
        assert!(detect_sudo_password_prompt(output, b""));
    }

    #[test]
    fn detects_generic_password_prompt_only_after_elevation_command() {
        // sudo 本体要密码（macOS/doas 风格裸 Password:）紧随命令回显
        let output = b"root@web:~# sudo systemctl restart sshd\r\nPassword: ";
        assert!(detect_sudo_password_prompt(
            output,
            b"sudo systemctl restart sshd\r"
        ));
        // 非提权命令后的裸 Password: 不认
        assert!(!detect_sudo_password_prompt(output, b"mysql -u root -p\r"));
    }

    #[test]
    fn detects_short_custom_sudo_prompt() {
        // 真实 `sudo -p` 提示紧跟在命令回显行之后
        let output = b"root@web:~# sudo -p 'pwd: ' id\r\npwd: ";
        assert!(detect_sudo_password_prompt(output, b"sudo -p 'pwd: ' id\r"));
        // 非 sudo 命令的同类短提示不认
        assert!(!detect_sudo_password_prompt(output, b"read -p 'pwd: ' x\r"));
        // 提示行没紧跟回显行（前面是无关输出）不认
        let deep = b"root@web:~# sudo -p 'pwd: ' id\r\nsome output line\r\npwd: ";
        assert!(!detect_sudo_password_prompt(deep, b"sudo -p 'pwd: ' id\r"));
    }

    #[test]
    fn ignores_non_prompt_output() {
        let output = b"total 0\n-rw-r--r-- 1 root root  0 Jan  1 00:00 file\n";
        assert!(!detect_sudo_password_prompt(output, b"sudo ls\r"));
    }

    /// 回归：函数开头的冒号预检不得因前置输出无冒号而漏检真实提示——
    /// 真实场景里 sudo 提示常跟在大段无冒号输出之后，sudo_buf 前半段一个
    /// 冒号都没有，冒号只出现在末尾的提示行里。半角与全角两条预检分支
    /// （0x3A / EF BC 9A）都要覆盖。
    #[test]
    fn prompt_detected_after_colonless_flood() {
        let mut output = vec![b'x'; PROMPT_BUF_LIMIT];
        output.extend_from_slice(b"\r\n[sudo] password for user: ");
        assert!(detect_sudo_password_prompt(&output, b"sudo -l\r"));

        let mut zh = vec![b'x'; PROMPT_BUF_LIMIT];
        zh.extend_from_slice("\r\n[sudo] user 的密码：".as_bytes());
        assert!(detect_sudo_password_prompt(&zh, b"sudo -l\r"));
    }

    /// 回归：新版 sudo（1.9.16+ 世代，新 WSL / Ubuntu 24.04 常见）把默认
    /// 提示从 `[sudo] password for user:` 换成了 `[sudo: authenticate]
    /// Password:`。旧锚定只认字面 `[sudo]`（第 6 字符必须是 `]`），
    /// `[sudo:` 开头锚不中，弱信号路径又因整行 ≠ 裸 `password:` 被拒——
    /// 实测用户会话原文（WSL）曾因此漏检。用例字节取自该会话。
    /// 锚定已改为括号正则（SUDO_BRACKET_RE）：未来任意括号变体（含
    /// 本地化）都应命中；缺闭合括号的伪形态不得命中。
    #[test]
    fn detects_new_sudo_authenticate_prompt() {
        let output = b"Last login: Sat Nov  7 10:47:31 2026 from 192.168.0.3\r\n\
                       vcyang@MS-PGFQRSZWMAZT:~$ sudo -i\r\n\
                       [sudo: authenticate] Password: ";
        assert_eq!(detect_sudo_prompt_tier(output, b"sudo -i\r"), Some(true));

        // 旧版官方提示必须继续命中
        let legacy = b"vcyang@host:~$ sudo -i\r\n[sudo] password for vcyang: ";
        assert_eq!(detect_sudo_prompt_tier(legacy, b"sudo -i\r"), Some(true));

        // 正则的前瞻性：假想的未来括号变体与本地化变体，同一模式命中
        assert_eq!(
            detect_sudo_prompt_tier("[sudo: verify] 密码: ".as_bytes(), b"sudo -i\r"),
            Some(true)
        );

        // 缺闭合括号的伪形态不认（纯前缀匹配会误中，正则结构收紧）
        assert_eq!(
            detect_sudo_prompt_tier(b"[sudo authenticate Password: ", b"sudo -i\r"),
            None
        );
    }

    /// 回归：弱信号提示（短冒号行）命中后必须清空输入缓冲，否则旧
    /// sudo 命令残留在提权态里。apt 的包列表冒号行是句子片段（超长），
    /// 不再命中；旧逻辑只能靠命中后清缓冲缓解反复误报。
    #[test]
    fn clears_input_elevation_after_hit_to_stop_false_positives() {
        // apt 冒号行 + 提权命令刚输入：不再命中（旧逻辑会误报）
        assert!(!detect_sudo_password_prompt(
            b"The following NEW packages will be installed: ",
            b"sudo apt install foo\r"
        ));

        // 真实短提示 `Password:` 紧随提权命令回显时仍要命中
        assert!(detect_sudo_password_prompt(
            b"root@web:~# sudo systemctl restart foo\r\nPassword: ",
            b"sudo systemctl restart foo\r"
        ));

        // 模拟 handler 命中后清空两个缓冲：后续冒号行不再反复触发
        let empty_input: Vec<u8> = Vec::new();
        assert!(!detect_sudo_password_prompt(b"Password: ", &empty_input));

        // 自带 sudo + password 词的真实提示不依赖输入缓冲：
        // 密码输错重试仍能再次识别
        assert!(detect_sudo_password_prompt(
            b"[sudo] password for user: ",
            &empty_input
        ));
    }

    /* ---------- sudo 误报回归（提权态残留 / 键入回显瞬态） ---------- */

    /// sudo -i 走凭证缓存或免密时不产生密码提示、输入缓冲不会被清空：
    /// 之后普通命令（chown root: 等）逐字键入冒号的回显瞬态不得判成
    /// 密码提示。旧逻辑按"最近 6 条里有 sudo"判定，提权态跨多条命令
    /// 残留，正是线上"sudo -i 后用 chown 弹填充提示"的成因。
    #[test]
    fn cached_sudo_i_residual_does_not_fire_on_colon_typing() {
        // 隔了一条命令：提权态应随新命令过期
        assert!(!detect_sudo_password_prompt(
            b"root@web:/var/www# chown root:",
            b"sudo -i\rcd /var/www\rchown root:"
        ));
        // sudo 是最后一条命令、正在敲后续命令：回显瞬态同样不命中
        assert!(!detect_sudo_password_prompt(
            b"root@web:~# sudo chown root:",
            b"sudo chown root:"
        ));
    }

    /// vim/less 等全屏程序按 `:`：纯冒号行不像任何密码提示；`sudo -p`
    /// 指定的纯符号提示也不认——提示行至少要含字母数字。
    #[test]
    fn bare_colon_line_is_not_a_prompt() {
        assert!(!detect_sudo_password_prompt(
            b":",
            b"sudo vim /etc/hosts\r:"
        ));
        assert!(!detect_sudo_password_prompt(b": ", b"sudo -p ':' id\r"));
    }

    /// 提权命令刚输入时出现的已知非 sudo 密码提示：注入登录密码几乎
    /// 必错（嵌套 ssh / mysql / psql 的密码不是登录密码），不弹填充。
    #[test]
    fn non_sudo_password_prompts_are_not_filled_even_when_elevated() {
        // sudo 内嵌套 ssh：user@host's password:
        assert!(!detect_sudo_password_prompt(
            b"admin@10.0.0.2's password: ",
            b"sudo ssh admin@10.0.0.2\r"
        ));
        // sudo 进 mysql：Enter password:
        assert!(!detect_sudo_password_prompt(
            b"Enter password: ",
            b"sudo mysql -uroot -p\r"
        ));
        // sudo 进 psql：Password for user postgres:
        assert!(!detect_sudo_password_prompt(
            b"Password for user postgres: ",
            b"sudo psql -U postgres\r"
        ));
        // sudo 进 passwd：New password:
        assert!(!detect_sudo_password_prompt(
            b"New password: ",
            b"sudo passwd alice\r"
        ));
    }

    /// 提权命令输出深处的短冒号行（cat 文件末尾的 `TODO:` 标签等）不是
    /// 提示：真实 `sudo -p` 提示紧跟命令回显行，隔着输出内容的按
    /// "宁可不报"原则放弃。
    #[test]
    fn short_colon_line_deep_in_output_is_not_a_prompt() {
        assert!(!detect_sudo_password_prompt(
            b"root@web:~# sudo cat note.txt\r\nmeeting at 10\r\nTODO: ",
            b"sudo cat note.txt\r"
        ));
        // 前一行就是命令回显时才认
        assert!(detect_sudo_password_prompt(
            b"root@web:~# sudo -p 'pwd: ' id\r\npwd: ",
            b"sudo -p 'pwd: ' id\r"
        ));
    }

    /// 新护栏不得挡住真实提示：裸 `Password:`（macOS/doas 风格）紧随
    /// 提权命令回显时仍要命中；本地化提示走行首锚定的强信号不受影响。
    #[test]
    fn real_prompts_still_fire_after_guardrails() {
        assert!(detect_sudo_password_prompt(
            b"root@web:~# sudo systemctl restart sshd\r\nPassword: ",
            b"sudo systemctl restart sshd\r"
        ));
        assert!(detect_sudo_password_prompt(
            "[sudo] 用户 的密码：".as_bytes(),
            b""
        ));
    }

    /* ---------- 伪造提示回归（强信号误报） ---------- */

    /// 行内含 sudo+password 词但不是行首锚定的官方提示：日志行、man
    /// 文档、cat 文件内容，一律不命中——这类误报会把登录密码明文注入
    /// 命令行。行首锚定前，强信号分支完全不看输入上下文。
    #[test]
    fn unanchored_sudo_password_lines_are_not_prompts() {
        // journalctl 日志行
        assert!(!detect_sudo_password_prompt(
            b"Jan 05 web sudo: pam: password: ",
            b""
        ));
        // man sudo 文档
        assert!(!detect_sudo_password_prompt(
            b"change your sudo password: ",
            b""
        ));
        // cat 文本文件
        assert!(!detect_sudo_password_prompt(b"change sudo password:", b""));
        // 子串匹配陷阱：visudo/sudoers 含 sudo 字样不算官方提示
        assert!(!detect_sudo_password_prompt(
            b"run visudo to edit the sudoers password policy: ",
            b"sudo visudo\r"
        ));
        // 提权命令后日志里输出此类行：整行匹配不过，同样不命中
        assert!(!detect_sudo_password_prompt(
            b"root@web:~# sudo journalctl -f\r\nJan 05 web sudo: pam: password: ",
            b"sudo journalctl -f\r"
        ));
    }

    /// 键入含 sudo+password+冒号的命令（`sudo grep password x:`）途中，
    /// 回显末行以冒号结尾：行首锚定前强信号分支会命中。
    #[test]
    fn typing_sudo_grep_password_echo_is_not_a_prompt() {
        assert!(!detect_sudo_password_prompt(
            b"root@web:~# sudo grep password x:",
            b"sudo grep password x:"
        ));
    }

    /// sudo 被当参数的命令不算提权：`grep sudo /etc/x`、`ssh host sudo`
    /// 之后出现的裸 Password: 不注入（可能是别家在要密码）；
    /// `sudo docker login` 先打印自己的输出再要密码，隔着内容的也不认。
    #[test]
    fn sudo_as_argument_is_not_elevation() {
        let output = b"Password: ";
        assert!(!detect_sudo_password_prompt(output, b"grep sudo /etc/x\r"));
        assert!(!detect_sudo_password_prompt(output, b"ssh host sudo\r"));
        assert!(!detect_sudo_password_prompt(
            b"root@web:~# sudo docker login\r\nLogin with your Docker ID...\r\nPassword: ",
            b"sudo docker login\r"
        ));
        // sudo su - 的 Password: 紧随回显（sudo 本体在要密码）：仍要命中
        assert!(detect_sudo_password_prompt(
            b"root@web:~# sudo su -\r\nPassword: ",
            b"sudo su -\r"
        ));
    }

    /// 行首锚定的官方提示不依赖输入上下文：默认提示、中文本地化、密码
    /// 输错重试（输入缓冲已被命中清空）都仍命中；`doas` 裸前缀需提权
    /// 命令佐证。
    #[test]
    fn anchored_official_prompts_still_fire() {
        assert!(detect_sudo_password_prompt(
            b"[sudo] password for user: ",
            b""
        ));
        assert!(detect_sudo_password_prompt(
            "[sudo] user 的密码：".as_bytes(),
            b""
        ));
        assert!(detect_sudo_password_prompt(
            b"doas (user@web) password: ",
            b"doas id\r"
        ));
        // doas 前缀无提权命令佐证：可能是日志/文本巧合，不命中
        assert!(!detect_sudo_password_prompt(
            b"doas (user@web) password: ",
            b"ls\r"
        ));
        assert!(detect_sudo_password_prompt(
            b"[sudo] password for user:\r\nSorry, try again.\r\n[sudo] password for user: ",
            b""
        ));
    }

    /// 置信分层：锚定官方提示与紧邻回显的裸 Password: 为强置信（回车可
    /// 确认）；sudo -p 自定义提示、read -p 脚本提示为弱置信（回车不确认，
    /// 只认点击提示条 / Ctrl+Enter）。
    #[test]
    fn prompt_tier_classification() {
        // [sudo] 锚定 → 强置信
        assert!(matches!(
            detect_sudo_prompt_tier(b"[sudo] password for u: ", b""),
            Some(true)
        ));
        // 紧邻回显的裸 Password:（macOS 默认样式 / sudo su -）→ 强置信
        assert!(matches!(
            detect_sudo_prompt_tier(b"root@web:~# sudo su -\r\nPassword: ", b"sudo su -\r"),
            Some(true)
        ));
        // doas 锚定 + 提权佐证 → 强置信
        assert!(matches!(
            detect_sudo_prompt_tier(b"doas (u@w) password: ", b"doas id\r"),
            Some(true)
        ));
        // sudo -p 自定义短提示 → 弱置信
        assert!(matches!(
            detect_sudo_prompt_tier(
                b"root@web:~# sudo -p 'pwd: ' id\r\npwd: ",
                b"sudo -p 'pwd: ' id\r"
            ),
            Some(false)
        ));
        // sudo 跑脚本后脚本自己的 read 提示 → 弱置信
        assert!(matches!(
            detect_sudo_prompt_tier(
                b"root@web:~# sudo sh deploy.sh\r\nOverwrite? [y/N]: ",
                b"sudo sh deploy.sh\r"
            ),
            Some(false)
        ));
        // 非提示
        assert!(detect_sudo_prompt_tier(b"hello world", b"").is_none());
    }

    /* ---------- cwd 注入行回显剥离 ---------- */

    /// 构造已武装的 RequestMarkerFilter（模拟本会话已发生过 9;11 注入）
    fn armed_request_filter() -> RequestMarkerFilter {
        let mut f = RequestMarkerFilter::new();
        f.arm();
        f
    }

    /// 构造一段「MOTD + 提示符 + 注入行回显 + 新提示符」的输出流
    fn echo_stream(target: &str, wrap_at: Option<usize>) -> Vec<u8> {
        let mut stream = b"Last login: ...".to_vec();
        stream.extend_from_slice(b"\r\nhost:~$ ");
        let t = target.as_bytes();
        match wrap_at {
            // 模拟终端按列宽折行：目标行中段插入 \r\n
            Some(at) => {
                stream.extend_from_slice(&t[..at]);
                stream.extend_from_slice(b"\r\n");
                stream.extend_from_slice(&t[at..]);
            }
            None => stream.extend_from_slice(t),
        }
        stream.extend_from_slice(b"\r\nhost:~$ ");
        stream
    }

    #[test]
    fn cwd_echo_stripped_in_single_chunk() {
        let line = telemetry_line_bash(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        let out = s.feed(&echo_stream(target, None));
        // 提示符后开始的回显：剥掉文字但保留 accept 换行（上移擦除依赖它）
        assert_eq!(
            String::from_utf8_lossy(&out),
            "Last login: ...\r\nhost:~$ \r\nhost:~$ "
        );
    }

    #[test]
    fn cwd_echo_stripped_across_chunks() {
        let line = telemetry_line_zsh(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        let stream = echo_stream(target, None);
        let mid = 20;
        let out1 = s.feed(&stream[..mid]);
        // 尾部 "hos" 不像半截回显开头，立即转发不扣留
        assert_eq!(String::from_utf8_lossy(&out1), "Last login: ...\r\nhos");
        let out2 = s.feed(&stream[mid..]);
        let mut all = out1;
        all.extend_from_slice(&out2);
        assert_eq!(
            String::from_utf8_lossy(&all),
            "Last login: ...\r\nhost:~$ \r\nhost:~$ "
        );
    }

    #[test]
    fn cwd_echo_stripped_with_line_wrap() {
        let line = telemetry_line_bash(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        let out = s.feed(&echo_stream(target, Some(30)));
        assert_eq!(
            String::from_utf8_lossy(&out),
            "Last login: ...\r\nhost:~$ \r\nhost:~$ "
        );
    }

    #[test]
    fn cwd_echo_strip_gives_up_after_timeout() {
        let line = telemetry_line_bash(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::with_timeout(target, Duration::ZERO);
        let data = b"plain output without echo";
        assert_eq!(s.feed(data), data.to_vec());
        // 超时后彻底放行，不再扣留
        assert_eq!(s.feed(b"more"), b"more".to_vec());
    }

    #[test]
    fn cwd_echo_strip_forwards_unrelated_output() {
        let line = telemetry_line_bash(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        // 无关输出立即转发：只有尾部像半截回显开头时才扣留
        assert_eq!(s.feed(b"abc"), b"abc".to_vec());
        assert_eq!(s.feed(&[b'x'; 100]), vec![b'x'; 100]);
    }

    #[test]
    fn short_echo_target_stripped_after_prompt() {
        // 短命令（< 8 字节）回显也要剥：否则 None 模式会把残渣当成输出，
        // 让 sleep 类静默命令被 quiesce 提前切掉。
        let mut s = CwdEchoStripper::new("true");
        let out = s.feed(b"host$ true\r\noutput\r\n");
        assert_eq!(String::from_utf8_lossy(&out), "host$ \r\noutput\r\n");
    }

    #[test]
    fn eight_byte_echo_target_stripped() {
        // 恰好等于锁定长度（8）的目标走长路径，同样要剥。
        let mut s = CwdEchoStripper::new("sleep 20");
        let out = s.feed(b"host$ sleep 20\r\n");
        assert_eq!(String::from_utf8_lossy(&out), "host$ \r\n");
    }

    #[test]
    fn short_echo_target_not_stripped_inside_output() {
        // 防误剥：`true` 出现在真实输出中间、后面不是行尾时必须保留。
        let mut s = CwdEchoStripper::new("true");
        let out = s.feed(b"value is true here\r\n");
        assert_eq!(out, b"value is true here\r\n");
    }

    #[test]
    fn short_echo_target_split_across_chunks() {
        let mut s = CwdEchoStripper::new("true");
        let o1 = s.feed(b"host$ tr");
        // 尾部 "tr" 是 target 前缀，扣留待续
        assert_eq!(String::from_utf8_lossy(&o1), "host$ ");
        let o2 = s.feed(b"ue\r\nout\r\n");
        assert_eq!(String::from_utf8_lossy(&o2), "\r\nout\r\n");
    }

    #[test]
    fn single_char_echo_target_never_stripped() {
        // 单字符目标误剥面不可控，原样透传。
        let mut s = CwdEchoStripper::new("x");
        let out = s.feed(b"host$ x\r\n");
        assert_eq!(out, b"host$ x\r\n");
    }

    #[test]
    fn marker_echo_stripped_byte_by_byte() {
        // readline 接管 tty 后注入行逐字符回显（实测第二条注入起如此）：
        // 单字节前缀必须扣留，否则锁定前缀凑不齐、回显残渣泄进 AI 输出。
        let target = "printf '\\033]9;11;abc123;%s\\007' \"$?\"";
        let mut s = CwdEchoStripper::unbounded(target);
        let line = format!("host$ {target}\r\nout\r\n");
        let mut all = Vec::new();
        for b in line.as_bytes() {
            all.extend_from_slice(&s.feed(&[*b]));
        }
        let text = String::from_utf8_lossy(&all);
        assert!(!text.contains("printf"), "逐字节回显应剥净，实际: {text:?}");
        assert!(text.contains("out"));
    }

    #[test]
    fn short_echo_stripped_byte_by_byte() {
        // 短命令逐字节回显同样要剥（短目标分支 + 单字节扣留配合）。
        let mut s = CwdEchoStripper::new("true");
        let mut all = Vec::new();
        for b in b"host$ true\r\nout\r\n" {
            all.extend_from_slice(&s.feed(&[*b]));
        }
        let text = String::from_utf8_lossy(&all);
        assert!(!text.contains("true"), "短命令逐字节回显应剥净: {text:?}");
    }

    #[test]
    fn request_marker_filter_strips_delayed_old_echo() {
        // 排队场景：前一条的 9;11 回显（uuid 与本次无关）延迟到达，也要剥。
        let mut f = armed_request_filter();
        let old = "printf '\\033]9;11;aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa;%s\\007' \"$?\"";
        let out = f.feed(format!("host$ {old}\r\nout\r\n").as_bytes());
        let text = String::from_utf8_lossy(&out);
        assert!(!text.contains("printf"), "旧 marker 回显应剥: {text:?}");
        assert!(text.contains("out"));
    }

    #[test]
    fn request_marker_filter_byte_by_byte() {
        let mut f = armed_request_filter();
        let m = "printf '\\033]9;11;bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb;%s\\007' \"$?\"";
        let line = format!("host$ {m}\r\nout\r\n");
        let mut all = Vec::new();
        for b in line.as_bytes() {
            all.extend_from_slice(&f.feed(&[*b]));
        }
        let text = String::from_utf8_lossy(&all);
        assert!(!text.contains("printf"), "逐字节回显应剥: {text:?}");
        assert!(text.contains("out"));
    }

    #[test]
    fn request_marker_filter_ignores_normal_output() {
        let mut f = armed_request_filter();
        let data = b"printf 'hello'\r\nnormal output\r\n";
        assert_eq!(f.feed(data), data);
    }

    #[test]
    fn request_marker_filter_passes_through_non_marker_prefix() {
        // 含 9;11 前缀但 id 非 hex：先扣留，下一块证明非 marker 后放行，不误剥。
        let mut f = armed_request_filter();
        let o1 = f.feed(b"printf '\\033]9;11;not-hex");
        let o2 = f.feed(b";%s\\007' \"$?\"\r\n");
        let all = [o1, o2].concat();
        assert!(String::from_utf8_lossy(&all).contains("not-hex"));
    }

    #[test]
    fn request_marker_filter_idle_passes_keystroke_echo_through() {
        // 未武装（本会话尚无 9;11 注入）：行首 p 的逐字节回显原样直通，
        // 不被 printf 前缀扣留——普通会话的 p 键入不再延迟/批量出现。
        let mut f = RequestMarkerFilter::new();
        assert_eq!(f.feed(b"p"), b"p");
        assert!(!f.has_pending());
        // 武装后同一场景回到扣留语义（跨块剥离所需，由中继超时冲刷兜底上屏）
        f.arm();
        assert!(f.feed(b"p").is_empty());
        assert!(f.has_pending());
    }

    #[test]
    fn request_marker_filter_window_expiry_passes_through_and_flushes() {
        // 主链路窗口制：武装窗口内行首 p 回显被前缀扣留；窗口过期后直通，
        // 且此前扣留的字节一并冲刷（不丢显）。
        let mut f = armed_request_filter();
        assert!(f.feed(b"p").is_empty());
        assert!(f.has_pending());
        // 窗口过期（测试内直接拨快截止时间）
        f.armed_until = Some(Instant::now() - Duration::from_secs(1));
        assert_eq!(f.feed(b"p"), b"pp", "过期后应先冲刷扣留再直通新字节");
        assert!(!f.has_pending());
        assert!(!f.armed);
        // 过期后不再剥离：marker 形态原样直通（AI 输出由收集副本兜底）
        let m = "printf '\\033]9;11;bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb;%s\\007' \"$?\"";
        assert_eq!(f.feed(m.as_bytes()), m.as_bytes());
    }

    #[test]
    fn flush_releases_held_single_p_echo() {
        // 行首 p 键入的逐字节回显与 request marker 前缀（printf…）同形被
        // 扣留；中继扣留超时冲刷按流内顺序取走扣留字节上屏，不丢显。
        // 只有最下游扣留时，上游段全空，冲刷必须仍能取到 request 的 pending。
        let mut hook = None;
        let mut loose = None;
        let mut marker = None;
        let mut request = armed_request_filter();
        let out = request.feed(b"p");
        assert!(out.is_empty(), "行首 p 回显应被前缀扣留: {out:?}");
        assert!(request.has_pending());
        let (flushed, still_held) =
            flush_echo_pending(&mut hook, &mut loose, &mut marker, &mut request);
        assert_eq!(flushed, b"p", "扣留的 p 回显应被冲刷上屏");
        assert!(!still_held);
        assert!(!request.has_pending());
    }

    #[test]
    fn flush_replays_marker_held_echo_through_request_and_converges() {
        // marker_echo_strip（printf 前缀目标）同样会扣住 p 回显；冲刷把
        // marker 段补过 request 时会被再次前缀扣留（真实的跨块 marker 回显
        // 也走这条路径），返回 still_held 由中继重新武装定时器，下一轮
        // request 段直出——两轮内必收敛，不丢显。
        let mut hook = None;
        let mut loose = None;
        let mut marker = Some(CwdEchoStripper::unbounded(
            "printf '\\033]9;11;aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa;%s\\007' \"$?\"",
        ));
        let mut request = armed_request_filter();
        // 链路同 Data 分支：marker 在 request 之前，"p" 被先扣在 marker
        assert!(marker.as_mut().unwrap().feed(b"p").is_empty());
        let (flushed, still_held) =
            flush_echo_pending(&mut hook, &mut loose, &mut marker, &mut request);
        assert!(flushed.is_empty(), "p 被 request 再次扣留: {flushed:?}");
        assert!(still_held, "冲出的 p 应被 request 重新扣住");
        let (flushed, still_held) =
            flush_echo_pending(&mut hook, &mut loose, &mut marker, &mut request);
        assert_eq!(flushed, b"p", "第二轮冲刷应直出扣留的 p");
        assert!(!still_held);
    }

    #[test]
    fn flush_replays_loose_held_token_prefix() {
        // 宽松过滤器扣住的 __arc 前缀冲出后补过 marker/request（无匹配）
        // 原样上屏；真正的 token 到齐时仍会被吞（剥离语义不变）。
        let mut hook = None;
        let mut loose = Some(LooseEchoFilter::new("xx __arc(){ local s=$?; } yy", "t").unwrap());
        let mut marker = None;
        let mut request = armed_request_filter();
        let out = loose.as_mut().unwrap().feed(b"echo __ar");
        assert_eq!(out, b"echo ", "尾部 token 前缀应被扣留");
        let (flushed, still_held) =
            flush_echo_pending(&mut hook, &mut loose, &mut marker, &mut request);
        assert_eq!(flushed, b"__ar", "扣留的 token 前缀应冲刷上屏");
        assert!(!still_held);
    }

    #[test]
    fn cwd_echo_double_echo_stripped() {
        // macOS zsh 场景：注入行先被 pty 内核按规范模式回显（首个提示符
        // 之前，独占一行，自带换行一并吃掉），ZLE 就绪后又把缓冲行重显
        // 在提示符处（accept 换行保留），两次文字都要剥掉
        let line = telemetry_line_zsh(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        let t = target.as_bytes();
        let mut stream = b"Last login: ...\r\n".to_vec();
        stream.extend_from_slice(t);
        stream.extend_from_slice(b"\r\nhost:~% ");
        stream.extend_from_slice(t);
        stream.extend_from_slice(b"\r\nhost:~% ");
        let out = s.feed(&stream);
        assert_eq!(
            String::from_utf8_lossy(&out),
            "Last login: ...\r\nhost:~% \r\nhost:~% "
        );
    }

    #[test]
    fn cwd_echo_strips_newline_after_line_start_echo() {
        // 内核规范模式回显独占一行（前面是 MOTD 的换行）：回显自带的回车
        // 换行一并吃掉，不留空行
        let line = telemetry_line_zsh(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        let t = target.as_bytes();
        let mut stream = b"Last login: ...\r\n".to_vec();
        stream.extend_from_slice(t);
        stream.extend_from_slice(b"\r\nhost:~% ");
        let out = s.feed(&stream);
        assert_eq!(String::from_utf8_lossy(&out), "Last login: ...\r\nhost:~% ");
    }

    #[test]
    fn cwd_echo_strips_newline_when_echo_spans_chunk_start() {
        // 内核回显恰好从块边界开始：依据上一块最后转发的字节判断行首
        let line = telemetry_line_zsh(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        let t = target.as_bytes();
        assert_eq!(
            s.feed(b"Last login: ...\r\n"),
            b"Last login: ...\r\n".to_vec()
        );
        let mut rest = t.to_vec();
        rest.extend_from_slice(b"\r\nhost:~% ");
        assert_eq!(s.feed(&rest), b"host:~% ".to_vec());
    }

    #[test]
    fn cwd_echo_strip_stops_after_max_occurrences() {
        // 超出剥离上限的第 11 次出现原样放行（退化为多显示一行）
        let line = telemetry_line_zsh(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        let t = target.as_bytes();
        let mut stream = b"host:~% ".to_vec();
        for _ in 0..(MAX_ECHO_OCCURRENCES + 1) {
            stream.extend_from_slice(t);
            stream.extend_from_slice(b"\r\nhost:~% ");
        }
        let mut expected = b"host:~% ".to_vec();
        for _ in 0..MAX_ECHO_OCCURRENCES {
            expected.extend_from_slice(b"\r\nhost:~% ");
        }
        expected.extend_from_slice(t);
        expected.extend_from_slice(b"\r\nhost:~% ");
        assert_eq!(s.feed(&stream), expected);
    }

    #[test]
    fn cwd_echo_strip_holds_partial_prefix_across_chunks() {
        // 尾部 ≥2 字节像半截回显开头时扣留，跨块补齐后整行剥掉
        let line = telemetry_line_zsh(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        assert_eq!(s.feed(b"hello prin"), b"hello".to_vec());
        assert!(s.feed(&target.as_bytes()[5..]).is_empty());
    }

    #[test]
    fn cwd_echo_strip_does_not_hold_lone_trailing_space() {
        // 提示符结尾的单个空格不算半截回显开头，立即转发不扣留
        let line = telemetry_line_zsh(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        assert_eq!(s.feed(b"host:~% "), b"host:~% ".to_vec());
    }

    #[test]
    fn loose_filter_strips_full_leaked_echo() {
        // 主剥离器放弃后（整行逐字节匹配失败/超时），兜底过滤器按 token
        // 吞掉行尾；token 之前的行头残端留在提示符行上，由注入行首句的
        // 上移擦除随行清掉，因此字节流里保留是正确的
        let line = telemetry_line_bash(true);
        let target = line.trim_end_matches('\n');
        let t = target.as_bytes();
        let off = target.find("__arc(){").unwrap();
        let mut f = LooseEchoFilter::new(target, "t").unwrap();
        let mut stream = b"host:~$ ".to_vec();
        stream.extend_from_slice(t);
        stream.extend_from_slice(b"\r\nhost:~$ ");
        let out = f.feed(&stream);
        let mut expected = b"host:~$ ".to_vec();
        expected.extend_from_slice(&t[..off]);
        expected.extend_from_slice(b"\r\nhost:~$ ");
        assert_eq!(out, expected);
    }

    #[test]
    fn loose_filter_swallows_wrap_crlf() {
        // 折行插入的 \r\n 出现在最短行尾长度之前：视为折行物一并吞掉，
        // 只保留真行尾换行
        let line = telemetry_line_bash(true);
        let target = line.trim_end_matches('\n');
        let t = target.as_bytes();
        let off = target.find("__arc(){").unwrap();
        let mut f = LooseEchoFilter::new(target, "t").unwrap();
        let mut stream = b"host:~$ ".to_vec();
        let wrap_at = off + 40; // 吞没区内，距行尾阈值尚远
        stream.extend_from_slice(&t[..wrap_at]);
        stream.extend_from_slice(b"\r\n");
        stream.extend_from_slice(&t[wrap_at..]);
        stream.extend_from_slice(b"\r\nhost:~$ ");
        let out = f.feed(&stream);
        let mut expected = b"host:~$ ".to_vec();
        expected.extend_from_slice(&t[..off]);
        expected.extend_from_slice(b"\r\nhost:~$ ");
        assert_eq!(out, expected);
    }

    #[test]
    fn loose_filter_completes_token_across_chunks() {
        // 第一块断在 token 中间：尾部扣留，跨块补全后整段吞掉
        let line = telemetry_line_zsh(true);
        let target = line.trim_end_matches('\n');
        let t = target.as_bytes();
        let off = target.find("__arc(){").unwrap();
        let mut f = LooseEchoFilter::new(target, "t").unwrap();
        let mut first = b"host:~% ".to_vec();
        first.extend_from_slice(&t[..off + 3]);
        let out1 = f.feed(&first);
        let mut expected1 = b"host:~% ".to_vec();
        expected1.extend_from_slice(&t[..off]);
        assert_eq!(out1, expected1);
        let mut rest = t[off + 3..].to_vec();
        rest.extend_from_slice(b"\r\nhost:~% ");
        let out2 = f.feed(&rest);
        assert_eq!(out2, b"\r\nhost:~% ".to_vec());
    }

    #[test]
    fn loose_filter_passthrough_after_window() {
        // 窗口关闭后原样透传，不再吞任何内容
        let line = telemetry_line_bash(true);
        let target = line.trim_end_matches('\n');
        let mut f = LooseEchoFilter::with_window(target, "t", Duration::ZERO).unwrap();
        let mut stream = b"host:~$ ".to_vec();
        stream.extend_from_slice(target.as_bytes());
        stream.extend_from_slice(b"\r\n");
        assert_eq!(f.feed(&stream), stream);
        assert_eq!(f.feed(b"more"), b"more".to_vec());
    }

    #[test]
    fn loose_filter_gives_up_over_cap() {
        // 上游删字节类改写会让真行尾提前于阈值：吞没越过兜帽后原样放行，
        // 误吞邻接输出的量压在 SWALLOW_SLACK 内
        let line = telemetry_line_bash(true);
        let target = line.trim_end_matches('\n');
        let off = target.find("__arc(){").unwrap();
        let min_tail = target.len() - off - 8;
        let mut f = LooseEchoFilter::new(target, "t").unwrap();
        let mut stream = b"host:~$ ".to_vec();
        stream.extend_from_slice(target.as_bytes());
        // 改写形态：行尾换行丢失，token 后紧跟无换行的长内容
        stream.extend_from_slice(&vec![b'x'; min_tail + SWALLOW_SLACK + 50]);
        let out = f.feed(&stream);
        // 兜帽吃掉 SWALLOW_SLACK 个 x 后放弃，其余原样转发
        assert_eq!(out.len(), 8 + off + min_tail + 50);
        assert!(out.ends_with(&[b'x'; 50]));
    }

    #[test]
    fn loose_filter_noop_when_primary_stripped() {
        // 双层并存安全：主剥离器剥掉回显后，兜底过滤器扫不到 token，
        // 原样透传不误伤
        let line = telemetry_line_bash(true);
        let target = line.trim_end_matches('\n');
        let mut s = CwdEchoStripper::new(target);
        let mut f = LooseEchoFilter::new(target, "t").unwrap();
        let mut stream = b"host:~$ ".to_vec();
        stream.extend_from_slice(target.as_bytes());
        stream.extend_from_slice(b"\r\nhost:~$ ");
        let stripped = s.feed(&stream);
        assert_eq!(f.feed(&stripped), stripped);
    }
}

#[derive(Debug, Deserialize)]
pub struct SendQuery {
    /// 等待输出的硬上限毫秒数（默认 10s）。bash/zsh 会话在命令完成时
    /// 提前返回；无钩子会话在输出静默后提前返回；本值只兜底挂死场景。
    #[serde(default = "default_wait_ms")]
    pub wait_ms: u64,
}

/// 默认硬上限 30s：常见的长命令（安装、构建、拉取）多数能在 30s 内给出完成
/// 事件；真正挂死的场景由静默软兜底（[`SEND_SOFT_QUIESCE_MS`]）提前收尾，
/// 所以把默认值调大不会让"卡住"的命令陪跑满 30s。
pub(crate) fn default_wait_ms() -> u64 {
    30_000
}

/// wait_ms 硬上限：防止异常大值长时间占住请求与收集锁
pub(crate) const SEND_MAX_WAIT_MS: u64 = 120_000;
/// 无钩子会话的输出静默判定窗口：连续静默该时长视为命令结束（拿不到退出码）
const SEND_QUIESCE_MS: u64 = 400;
/// 有完成扫描器时的静默软兜底窗口：**确认 shell 已回到提示符**（见到每提示符
/// 9;10）之后，等本次请求的结束命令这么久的窗口；仍等不到就按"完成信号丢失"
/// 提前返回（`quiesced`），不再占满 wait_ms。覆盖结束命令被并入坏命令行、
/// 事件落在广播缺口里等场景。
///
/// 准入必须是提示符事件而不是"输出后静默"：后者会把"先打印一行再静默跑
/// 60s"的正常命令误判成拿不到完成信号（实测回归）。反过来说，shell 卡在等
/// 输入（sudo 密码、read、全屏程序）时没有提示符事件，仍会等满 wait_ms——
/// 字节流里无法区分"静默运行中"和"等输入"，只能如实报 timed_out。
const SEND_SOFT_QUIESCE_MS: u64 = 5_000;
/// 返回给调用方的输出字节上限，超出丢弃并置 truncated
const SEND_OUTPUT_CAP: usize = 200_000;

/// `POST /api/ssh/send/{sid}?wait_ms=` 的结构化结果
#[derive(Debug, Serialize)]
pub struct SendResult {
    /// 终端输出（已剥命令回显与 ANSI 转义序列）
    pub output: String,
    /// 退出码：bash/zsh 会话由遥测钩子上报；其余会话为 null
    pub exit_code: Option<u32>,
    /// 是否确认完成（钩子上报的完成事件数达到预期）
    pub completed: bool,
    /// 是否因到达 wait_ms 上限而返回（输出可能不完整）
    pub timed_out: bool,
    /// 是否因"已见输出后静默"而提前返回：没等到完成事件，命令可能仍在运行，
    /// 输出可能不完整。与 timed_out 的区别是它不占满 wait_ms。
    pub quiesced: bool,
    /// 收集期间输出流是否关闭（会话已结束）
    pub session_closed: bool,
    /// 输出是否超上限被截断
    pub truncated: bool,
}

/// OSC 完成事件扫描器。默认识别 sh marker 的 `ESC]9;10;<exit>BEL`；
/// hooked 请求只识别带指定 request id 的 `ESC]9;11;<id>;<exit>BEL`，不再把
/// 每提示符 9;10 或 body 换行数当作本次请求的完成依据。两种事件均兼容 ST。
///
/// 尾部使用字节缓冲而非 String：病态长尾部按任意字节截断时不会切进 UTF-8
/// 字符中间而 panic。事件可能跨块，未解析尾部从最后一个 ESC 扣留并有上限。
struct CompletionScanner {
    tail: Vec<u8>,
    request_id: Option<String>,
    count: usize,
    last_exit: Option<u32>,
    /// 是否见过任意每提示符 9;10 事件。只对请求级扫描器有意义：它证明
    /// shell 已回到提示符（命令不再静默运行），即使本次请求的 9;11 丢了。
    prompt_seen: bool,
}

impl CompletionScanner {
    fn new() -> Self {
        Self {
            tail: Vec::new(),
            request_id: None,
            count: 0,
            last_exit: None,
            prompt_seen: false,
        }
    }

    fn for_request(request_id: &str) -> Self {
        Self {
            request_id: Some(request_id.to_string()),
            ..Self::new()
        }
    }

    fn feed(&mut self, chunk: &[u8]) {
        let mut buf = std::mem::take(&mut self.tail);
        buf.extend_from_slice(chunk);
        let mut i = 0;
        let mut last_esc: Option<usize> = None;
        while i < buf.len() {
            if buf[i] == 0x1b {
                let parsed = match self.request_id.as_deref() {
                    Some(id) => parse_request_completion_at(&buf, i, id),
                    None => parse_completion_at(&buf, i),
                };
                if let Some((code, end)) = parsed {
                    self.count += 1;
                    self.last_exit = Some(code);
                    i = end;
                    last_esc = None;
                    continue;
                }
                // 请求级扫描器顺带识别每提示符 9;10：只作为"shell 已回到
                // 提示符"的证据，不计入完成、不改退出码（本次请求只认自己
                // 的 9;11）。marker 模式的 9;10 本身就是完成事件，走上面分支。
                if self.request_id.is_some() && parse_completion_at(&buf, i).is_some() {
                    self.prompt_seen = true;
                }
                last_esc = Some(i);
            }
            i += 1;
        }
        self.tail = match last_esc {
            Some(p) => {
                let mut tail = buf.split_off(p);
                // 病态守护：尾部长期解析不出且持续增长时截断保留末尾。
                if tail.len() > 8192 {
                    tail = tail.split_off(tail.len() - 32);
                }
                tail
            }
            None => Vec::new(),
        };
    }

    fn completed(&self) -> bool {
        self.count > 0
    }

    /// 是否见过每提示符 9;10 事件——shell 已回到提示符的证据。
    fn prompt_seen(&self) -> bool {
        self.prompt_seen
    }

    /// broadcast Lagged 表示字节流出现缺口，丢弃缺口前的半个事件，禁止与
    /// 后续块拼成伪完成事件；已确认的历史计数与退出码保持不变。
    fn reset_partial(&mut self) {
        self.tail.clear();
    }
}

/// `b[pos]` 为 ESC 时尝试解析 `ESC]9;10;<1-3位数字>(BEL|ESC \)`
fn parse_completion_at(b: &[u8], pos: usize) -> Option<(u32, usize)> {
    const HEAD: &[u8] = b"\x1b]9;10;";
    let rest = b.get(pos..)?;
    if !rest.starts_with(HEAD) {
        return None;
    }
    parse_completion_exit(rest, HEAD.len(), pos)
}

/// 解析 hooked 请求独有的 `ESC]9;11;<request-id>;<exit>(BEL|ESC \)`。
fn parse_request_completion_at(b: &[u8], pos: usize, request_id: &str) -> Option<(u32, usize)> {
    const HEAD: &[u8] = b"\x1b]9;11;";
    let rest = b.get(pos..)?;
    if !rest.starts_with(HEAD) {
        return None;
    }
    let mut i = HEAD.len();
    if !rest.get(i..)?.starts_with(request_id.as_bytes()) {
        return None;
    }
    i += request_id.len();
    if rest.get(i) != Some(&b';') {
        return None;
    }
    parse_completion_exit(rest, i + 1, pos)
}

fn parse_completion_exit(rest: &[u8], mut i: usize, pos: usize) -> Option<(u32, usize)> {
    let mut code: u32 = 0;
    let mut digits = 0;
    while i < rest.len() && rest[i].is_ascii_digit() {
        code = code
            .saturating_mul(10)
            .saturating_add((rest[i] - b'0') as u32);
        digits += 1;
        i += 1;
        if digits > 3 {
            return None; // 退出码 0-255，超长按非事件处理
        }
    }
    if digits == 0 {
        return None;
    }
    match rest.get(i) {
        Some(0x07) => Some((code, pos + i + 1)),
        Some(0x1b) if rest.get(i + 1) == Some(&b'\\') => Some((code, pos + i + 2)),
        // 终止符未到（跨块）或非终止字节：按非事件处理，跨块场景靠尾部扣留重扫
        _ => None,
    }
}

struct SendPreparation {
    payloads: Vec<String>,
    /// Some = 必须等到对应完成事件；None = 本请求只能使用 quiesce 兜底。
    scanner: Option<CompletionScanner>,
    /// 悬空输入/空白 body 从注入起算；完整 body 的 None 模式仍需先见输出。
    quiesce_from_injection: bool,
}

fn prepare_send(mode: ssh_svc::CompletionMode, body: &str) -> SendPreparation {
    let request_id = Uuid::new_v4().simple().to_string();
    prepare_send_with_request_id(mode, body, &request_id)
}

fn prepare_send_with_request_id(
    mode: ssh_svc::CompletionMode,
    body: &str,
    request_id: &str,
) -> SendPreparation {
    let complete_body = body.ends_with('\n') && !body.trim().is_empty();
    let quiesce_from_injection = !body.ends_with('\n') || body.trim().is_empty();
    match mode {
        // 独立结束命令读取整条 body 的最终 $?；每提示符 9;10 仍用于终端遥测，
        // 但本请求只等待带此 request id 的 9;11。
        ssh_svc::CompletionMode::Hooked if complete_body => SendPreparation {
            payloads: vec![body.to_string(), request_marker_line(request_id)],
            scanner: Some(CompletionScanner::for_request(request_id)),
            quiesce_from_injection,
        },
        // sh marker 优先并入最后一个非空命令行；heredoc 终止符等不可并入时
        // 使用独立上报行。只要 marker 已注入，就禁止 quiesce 抢跑。
        ssh_svc::CompletionMode::Marker if complete_body => match merge_marker(body) {
            Some(merged) => SendPreparation {
                payloads: vec![merged],
                scanner: Some(CompletionScanner::new()),
                quiesce_from_injection,
            },
            None => SendPreparation {
                payloads: vec![body.to_string(), SH_MARKER_LINE.to_string()],
                scanner: Some(CompletionScanner::new()),
                quiesce_from_injection,
            },
        },
        // 无尾换行、空白 body 与 None 模式没有可靠完成事件，统一静默兜底。
        _ => SendPreparation {
            payloads: vec![body.to_string()],
            scanner: None,
            quiesce_from_injection,
        },
    }
}

/// 严格按 UTF-8 字节上限追加，返回值表示是否有内容被截断。边界落在多字节
/// 字符中间时向前回退，绝不构造非法 UTF-8，也绝不越过 200KB。
fn append_output_capped(raw: &mut String, text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let remaining = SEND_OUTPUT_CAP.saturating_sub(raw.len());
    if remaining == 0 {
        return true;
    }
    let mut end = text.len().min(remaining);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    raw.push_str(&text[..end]);
    end < text.len()
}

/// 收集的时间参数：注入时刻、硬上限与静默窗口
struct CollectTiming {
    injected_at: tokio::time::Instant,
    wait: Duration,
    quiesce: Duration,
}

/// 收集一次注入的广播输出。完成扫描器存在时优先等匹配事件；等不到时也不
/// 死等上限——但只在**确认 shell 已回到提示符**（见到每提示符 9;10）之后才
/// 允许静默收尾：光看"输出后静默"会把"先打印一行再静默跑 60s"的正常命令
/// 误判成拿不到完成信号。无扫描器的请求沿用更短的静默窗口。悬空输入/空白
/// body 的静默判定从注入起算，即使毫无输出也会返回；完整 body 的无扫描器
/// 模式保持先见输出再静默，无输出等硬上限（静默的长命令不该被提前切掉）。
async fn collect_send_output(
    mut rx: broadcast::Receiver<String>,
    echo_target: &str,
    mut scanner: Option<CompletionScanner>,
    quiesce_from_injection: bool,
    timing: CollectTiming,
    label: &str,
) -> SendResult {
    let mut echo_stripper = CwdEchoStripper::new(echo_target);
    // 收集副本的常驻认形态剥离：主链路剥离已改为注入窗口制（见
    // RequestMarkerFilter.armed_until），窗口外迟到的旧 9;11 marker 回显在
    // 这里兜底剥净，保证 AI 输出干净，与主链路是否直通无关
    let mut request_filter = RequestMarkerFilter::new();
    request_filter.arm_resident();
    let mut got_output = false;
    let mut prompt_seen = false;
    let mut raw = String::new();
    let mut truncated = false;
    let mut session_closed = false;
    let mut timed_out = false;
    let mut quiesced = false;

    let CollectTiming {
        injected_at,
        wait,
        quiesce: quiesce_dur,
    } = timing;
    let deadline = tokio::time::sleep_until(injected_at + wait);
    tokio::pin!(deadline);
    let quiesce = tokio::time::sleep_until(injected_at + quiesce_dur);
    tokio::pin!(quiesce);

    loop {
        // 静默收尾的准入条件：有扫描器时必须是"shell 已回到提示符"（硬证据），
        // 无扫描器时退化为"已见输出"。只看输出会把静默运行中的长命令切掉。
        let soft_ready = if scanner.is_some() {
            prompt_seen
        } else {
            got_output
        };
        tokio::select! {
            msg = rx.recv() => {
                match msg {
                    Ok(chunk) => {
                        let cleaned = echo_stripper.feed(chunk.as_bytes());
                        // 再过认形态 9;11 剥离：当次/迟到的 marker 回显都不进
                        // AI 输出；尾部前缀扣留由收尾统一冲刷
                        let cleaned = request_filter.feed(&cleaned);
                        if cleaned.is_empty() {
                            continue;
                        }
                        let text = String::from_utf8_lossy(&cleaned);
                        // quiesce 准入只看**可见输出**：回显剥净后剩下的换行
                        // （实测 tcsh 回显剥后剩 \r\r\n）、提示符重绘的纯 ANSI
                        // 残渣都不算命令输出。否则 None 模式下 sleep 类静默
                        // 命令会被残渣误判成"有输出"而 400ms 提前收尾。
                        if !util::strip_ansi(&text).trim().is_empty() {
                            got_output = true;
                        }
                        // 任何输出活动都推迟静默判定（含残渣），但准入看可见输出。
                        quiesce.as_mut().reset(tokio::time::Instant::now() + quiesce_dur);
                        let (completed, prompt) = match scanner.as_mut() {
                            Some(s) => {
                                s.feed(text.as_bytes());
                                (s.completed(), s.prompt_seen())
                            }
                            None => (false, false),
                        };
                        if append_output_capped(&mut raw, &text) {
                            truncated = true;
                        }
                        if completed {
                            break;
                        }
                        if prompt && !prompt_seen {
                            // shell 回到了提示符：从此刻起给结束命令一个窗口，
                            // 窗口内仍等不到本次请求的 9;11 就按"完成信号丢失"
                            // 收尾。结束命令紧跟提示符执行，毫秒级就会到。
                            prompt_seen = true;
                            quiesce.as_mut().reset(tokio::time::Instant::now() + quiesce_dur);
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(missed)) => {
                        // broadcast 已丢弃消息，即使后续字节未超 200KB 也不完整。
                        truncated = true;
                        // 缺口两侧不能继续拼回显或 OSC；丢掉各自不完整尾部。
                        let _ = echo_stripper.take_pending();
                        let _ = request_filter.take_pending();
                        if let Some(s) = scanner.as_mut() {
                            s.reset_partial();
                        }
                        // Lagged 本身证明有输出到过；重置静默窗口，避免沿用过期
                        // 定时器立即收尾，也覆盖此前只有半个回显、尚未转发的情况。
                        got_output = true;
                        quiesce.as_mut().reset(tokio::time::Instant::now() + quiesce_dur);
                        log::warn!(
                            "[{label}] send collect lagged: {missed} chunk(s) dropped, output marked truncated"
                        );
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        session_closed = true;
                        break;
                    }
                }
            }
            _ = &mut deadline => {
                timed_out = true;
                log::warn!(
                    "[{label}] send collect timed out after {wait:?}: bytes={} completion_seen={} \
                     prompt_seen={prompt_seen} truncated={truncated} got_output={got_output} scanner={}",
                    raw.len(),
                    scanner.as_ref().is_some_and(|s| s.completed()),
                    if scanner.is_some() { "yes" } else { "no" },
                );
                break;
            }
            // 静默收尾：悬空/空白从注入起算；其余须 soft_ready（扫描器模式 =
            // 已见提示符事件，无扫描器 = 已见输出）。Lagged 也算有输出到过。
            _ = &mut quiesce, if quiesce_from_injection || soft_ready => {
                quiesced = true;
                break;
            }
        }
    }

    let (completed, exit_code) = match scanner {
        Some(s) if s.completed() => (true, s.last_exit),
        // 未收到本次请求的确认事件时，旧事件/部分事件都不能泄漏为退出码。
        _ => (false, None),
    };
    // 收尾冲刷认形态剥离器的扣留：输出若以 printf 前缀字符结尾（如无换行
    // 的 `printf p`），pending 里的字节属于真实输出，必须进结果，不能丢
    let tail = request_filter.take_pending();
    if !tail.is_empty() {
        raw.push_str(&String::from_utf8_lossy(&tail));
    }
    SendResult {
        output: util::strip_ansi(&raw),
        exit_code,
        completed,
        timed_out,
        quiesced,
        session_closed,
        truncated,
    }
}

/// `POST /api/ssh/send/{sid}?wait_ms=` — 向已有终端会话注入命令并收集输出，
/// 核心逻辑见 [`send_to_terminal`]。
pub async fn send_handler(
    Path(sid): Path<String>,
    Query(query): Query<SendQuery>,
    body: String,
) -> Result<impl IntoResponse, crate::errors::AppError> {
    let result = send_to_terminal(&sid, &body, query.wait_ms).await?;
    Ok(handlers::ApiResponse::ok(result))
}

/// 往已激活的终端会话注入一段输入并收集输出。`/api/ssh/send/{sid}` 与 Agent 的
/// 终端复用接口（`handlers::agent::terminal_exec`）共用这一核心。
///
/// bash/zsh 的完整 body 后追加请求内唯一的 OSC 9;11 独立结束命令；dash/ash/ksh
/// 等 POSIX sh 家族追加/并入 9;10 marker。无尾 `\n`、空白 body 与 None 模式只靠
/// 输出静默判定；带完成扫描器的请求优先等事件，等不到时同样以静默软兜底收尾。
/// `wait_ms` 为所有场景的硬上限，同一会话的并发收集按 sid 串行化。
///
/// 拿不到完成事件时不再一律等满上限：已见输出后静默
/// [`SEND_SOFT_QUIESCE_MS`] 即以 `quiesced` 返回（命令可能仍在运行）。只有
/// 毫无输出的长命令才会真正占满 `wait_ms`。
pub(crate) async fn send_to_terminal(
    sid: &str,
    body: &str,
    wait_ms: u64,
) -> crate::errors::AppResult<SendResult> {
    // 同一会话串行化：并发注入的输出在广播流中无法区分归属
    let collect_lock = ssh_svc::acquire_collect_lock(sid).await?;
    let _guard = collect_lock.lock().await;

    // 先订阅输出，再发送命令，避免竞态丢失。局部 sender 必须立即 drop，否则
    // 中继与注册表都释放后，这个克隆仍会让 rx 永远收不到 Closed。
    let output_tx = ssh_svc::get_terminal_output(sid).await?;
    let rx = output_tx.subscribe();
    drop(output_tx);
    let tx = ssh_svc::get_terminal_sender(sid).await?;

    let mode = ssh_svc::get_terminal_completion(sid).await;
    let prepared = prepare_send(mode, body);
    let injected_at = tokio::time::Instant::now();
    for payload in prepared.payloads {
        tx.send(payload)
            .map_err(|_| crate::errors::AppError::Internal("terminal channel closed".into()))?;
    }

    // 原始命令回显仅在收集副本中剥离；marker 回显由中继层独立剥离。
    // 有完成扫描器时用软兜底窗口（只在见到提示符事件后生效），无扫描器沿用
    // 短静默窗口。
    let wait_ms = wait_ms.clamp(1, SEND_MAX_WAIT_MS);
    let quiesce_dur = if prepared.scanner.is_some() {
        SEND_SOFT_QUIESCE_MS
    } else {
        SEND_QUIESCE_MS
    };
    Ok(collect_send_output(
        rx,
        body.trim_end_matches('\n'),
        prepared.scanner,
        prepared.quiesce_from_injection,
        CollectTiming {
            injected_at,
            wait: Duration::from_millis(wait_ms),
            quiesce: Duration::from_millis(quiesce_dur),
        },
        sid,
    )
    .await)
}

#[cfg(test)]
mod send_tests {
    use super::*;

    #[test]
    fn hooked_preparation_uses_unique_request_completion_not_newline_count() {
        let body = "false\necho one\necho two\n";
        let prepared =
            prepare_send_with_request_id(ssh_svc::CompletionMode::Hooked, body, "req-123");
        assert_eq!(prepared.payloads[0], body);
        assert_eq!(prepared.payloads[1], request_marker_line("req-123"));
        assert!(is_request_marker_line(prepared.payloads[1].trim()));

        let mut scanner = prepared.scanner.unwrap();
        // 每个真实命令行都会产生旧 9;10，但它们不能确认本次请求完成。
        for code in [1, 0, 0, 0] {
            scanner.feed(format!("\x1b]9;10;{code}\x07").as_bytes());
        }
        assert!(!scanner.completed());
        scanner.feed(b"\x1b]9;11;other-request;9\x07");
        assert!(!scanner.completed());
        scanner.feed(b"\x1b]9;11;req-123;7\x07");
        assert!(scanner.completed());
        assert_eq!(scanner.last_exit, Some(7));
    }

    #[test]
    fn only_complete_hooked_and_marker_bodies_get_completion_scanners() {
        for body in ["printf partial", "  \n\n", ""] {
            for mode in [
                ssh_svc::CompletionMode::Hooked,
                ssh_svc::CompletionMode::Marker,
                ssh_svc::CompletionMode::None,
            ] {
                let prepared = prepare_send_with_request_id(mode, body, "req");
                assert!(
                    prepared.scanner.is_none(),
                    "body={body:?}, mode={mode:?} 应走 quiesce"
                );
                assert_eq!(prepared.payloads, vec![body.to_string()]);
            }
        }
        let hooked = prepare_send_with_request_id(ssh_svc::CompletionMode::Hooked, "true\n", "req");
        assert!(hooked.scanner.is_some());
        let marker = prepare_send_with_request_id(ssh_svc::CompletionMode::Marker, "true\n", "req");
        assert!(marker.scanner.is_some());
        assert_eq!(marker.payloads, vec![format!("true{MARKER_SUFFIX}\n")]);
        let none = prepare_send_with_request_id(ssh_svc::CompletionMode::None, "true\n", "req");
        assert!(none.scanner.is_none());
    }

    #[test]
    fn request_scanner_joins_split_event_and_rejects_prefix_ids() {
        let mut scanner = CompletionScanner::for_request("abc-123");
        scanner.feed(b"out\x1b]9;11;abc-12;1\x07");
        assert!(!scanner.completed());
        scanner.feed(b"\x1b]9;11;abc-123;12");
        assert!(!scanner.completed());
        scanner.feed(b"7\x1b\\tail");
        assert!(scanner.completed());
        assert_eq!(scanner.last_exit, Some(127));
    }

    #[test]
    fn scanner_byte_tail_truncation_is_unicode_safe() {
        let mut scanner = CompletionScanner::new();
        let malformed = format!("\x1b]9;10;{}", "汉".repeat(3000));
        scanner.feed(malformed.as_bytes());
        assert!(!scanner.completed());
        assert!(scanner.tail.len() <= 8192);
        // 上一次在任意字节处截断后，后续合法事件仍可正常识别。
        scanner.feed(b"\x1b]9;10;9\x07");
        assert!(scanner.completed());
        assert_eq!(scanner.last_exit, Some(9));
    }

    #[test]
    fn empty_echo_target_is_safe_passthrough() {
        let mut stripper = CwdEchoStripper::new("");
        assert_eq!(stripper.feed(b""), b"");
        assert_eq!(
            stripper.feed("中文 output\r\n".as_bytes()),
            "中文 output\r\n".as_bytes()
        );
        assert_eq!(stripper.feed(b"again"), b"again");
    }

    #[test]
    fn output_cap_is_strict_and_never_splits_utf8() {
        let mut raw = String::new();
        assert!(append_output_capped(
            &mut raw,
            &"x".repeat(SEND_OUTPUT_CAP + 10)
        ));
        assert_eq!(raw.len(), SEND_OUTPUT_CAP);

        let mut raw = "x".repeat(SEND_OUTPUT_CAP - 1);
        assert!(append_output_capped(&mut raw, "汉"));
        assert_eq!(raw.len(), SEND_OUTPUT_CAP - 1);
        assert!(raw.is_char_boundary(raw.len()));
        assert!(!append_output_capped(&mut raw, "z"));
        assert_eq!(raw.len(), SEND_OUTPUT_CAP);
        assert!(append_output_capped(&mut raw, "more"));
    }

    #[tokio::test]
    async fn dangling_input_quiesces_from_injection_even_without_output() {
        let (_tx, rx) = broadcast::channel(4);
        let result = collect_send_output(
            rx,
            "",
            None,
            true,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(500),
                quiesce: Duration::from_millis(10),
            },
            "t",
        )
        .await;
        assert!(!result.timed_out, "无输出悬空输入不应占满 wait");
        assert!(result.quiesced);
        assert!(!result.completed);
        assert_eq!(result.exit_code, None);
        assert!(!result.session_closed);
    }

    #[tokio::test]
    async fn complete_none_input_without_output_waits_for_deadline() {
        let (_tx, rx) = broadcast::channel(4);
        let result = collect_send_output(
            rx,
            "sleep 1",
            None,
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(30),
                quiesce: Duration::from_millis(1),
            },
            "t",
        )
        .await;
        assert!(result.timed_out);
        assert!(!result.quiesced, "无输出的长命令不该被静默兜底切掉");
        assert!(!result.completed);
        assert_eq!(result.exit_code, None);
    }

    #[tokio::test]
    async fn none_mode_newline_only_residue_does_not_quiesce() {
        // tcsh 回显剥净后剩 \r\r\n：纯换行残渣不算可见输出，不得触发 quiesce，
        // 否则 sleep 类静默命令会被 400ms 提前切掉。
        let (tx, rx) = broadcast::channel(4);
        tx.send("\r\r\n".to_string()).unwrap();
        let result = collect_send_output(
            rx,
            "",
            None,
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(40),
                quiesce: Duration::from_millis(5),
            },
            "t",
        )
        .await;
        assert!(result.timed_out, "纯换行残渣不应触发静默收尾");
        assert!(!result.quiesced);
    }

    #[tokio::test]
    async fn none_mode_visible_output_still_quiesces() {
        // 可见输出正常触发静默判定（不被上面的残渣过滤误伤）。
        let (tx, rx) = broadcast::channel(4);
        tx.send("real output\r\n".to_string()).unwrap();
        let result = collect_send_output(
            rx,
            "",
            None,
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(2_000),
                quiesce: Duration::from_millis(20),
            },
            "t",
        )
        .await;
        assert!(result.quiesced);
        assert!(!result.timed_out);
    }

    #[tokio::test]
    async fn completion_event_wins_over_soft_quiesce() {
        let (tx, rx) = broadcast::channel(4);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            tx.send("done\r\n\x1b]9;10;42\x07".to_string()).unwrap();
        });
        let result = collect_send_output(
            rx,
            "",
            Some(CompletionScanner::new()),
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(500),
                quiesce: Duration::from_millis(5),
            },
            "t",
        )
        .await;
        assert!(result.completed, "静默软兜底不得在 marker 到达前抢跑");
        assert!(!result.quiesced);
        assert_eq!(result.exit_code, Some(42));
        assert_eq!(result.output, "done\r\n");
        assert!(!result.timed_out);
    }

    #[tokio::test]
    async fn prompt_event_without_request_marker_soft_quiesces() {
        // shell 回到了提示符（9;10）但本次请求的结束命令丢了（被并入坏命令行 /
        // 落在广播缺口里）：给一个窗口后按"完成信号丢失"收尾，不占满 wait_ms。
        let (tx, rx) = broadcast::channel(4);
        tx.send("done\r\n\x1b]9;10;0\x07".to_string()).unwrap();
        let result = collect_send_output(
            rx,
            "",
            Some(CompletionScanner::for_request("mine")),
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(2_000),
                quiesce: Duration::from_millis(20),
            },
            "t",
        )
        .await;
        assert!(result.quiesced);
        assert!(!result.timed_out);
        assert!(!result.completed);
        assert_eq!(result.exit_code, None, "非本次请求的事件不得泄漏为退出码");
        assert_eq!(result.output, "done\r\n");
    }

    #[tokio::test]
    async fn silent_long_command_after_output_still_waits_for_deadline() {
        // 回归：先打印一行再静默跑 60s（echo 开始时间; sleep 60）。没有提示符
        // 事件就说明命令还在跑，绝不能被"输出后静默"提前切掉。
        let (tx, rx) = broadcast::channel(4);
        tx.send("测试开始: 21:43:15\r\n".to_string()).unwrap();
        let result = collect_send_output(
            rx,
            "",
            Some(CompletionScanner::for_request("mine")),
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(60),
                quiesce: Duration::from_millis(5),
            },
            "t",
        )
        .await;
        assert!(result.timed_out, "静默运行中的长命令必须等满上限");
        assert!(!result.quiesced);
        assert!(!result.completed);
        assert_eq!(result.exit_code, None);
        assert_eq!(result.output, "测试开始: 21:43:15\r\n");
    }

    #[tokio::test]
    async fn scanner_mode_without_any_output_still_waits_for_deadline() {
        // 静默长命令（sleep、大文件 tar）不能被软兜底提前切掉。
        let (_tx, rx) = broadcast::channel(4);
        let result = collect_send_output(
            rx,
            "sleep 30",
            Some(CompletionScanner::for_request("mine")),
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(30),
                quiesce: Duration::from_millis(5),
            },
            "t",
        )
        .await;
        assert!(result.timed_out);
        assert!(!result.quiesced);
        assert!(!result.completed);
        assert_eq!(result.exit_code, None);
    }

    #[tokio::test]
    async fn unconfirmed_request_never_leaks_an_exit_code() {
        let (tx, rx) = broadcast::channel(4);
        tx.send("old\x1b]9;10;3\x07\x1b]9;11;other;4\x07".to_string())
            .unwrap();
        let result = collect_send_output(
            rx,
            "",
            Some(CompletionScanner::for_request("mine")),
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(2_000),
                quiesce: Duration::from_millis(5),
            },
            "t",
        )
        .await;
        assert!(result.quiesced);
        assert!(!result.timed_out);
        assert!(!result.completed);
        assert_eq!(result.exit_code, None);
        assert_eq!(result.output, "old");
    }

    #[tokio::test]
    async fn lagged_broadcast_marks_output_truncated() {
        let (tx, rx) = broadcast::channel(1);
        tx.send("lost-1".to_string()).unwrap();
        tx.send("lost-2".to_string()).unwrap();
        tx.send("tail\x1b]9;10;0\x07".to_string()).unwrap();
        let result = collect_send_output(
            rx,
            "",
            Some(CompletionScanner::new()),
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(500),
                quiesce: Duration::from_millis(5),
            },
            "t",
        )
        .await;
        assert!(result.truncated);
        assert!(result.completed);
        assert_eq!(result.output, "tail");
    }

    #[tokio::test]
    async fn collector_enforces_utf8_cap_while_scanning_full_chunk() {
        let (tx, rx) = broadcast::channel(4);
        let chunk = format!("{}\x1b]9;10;0\x07", "汉".repeat(SEND_OUTPUT_CAP / 3 + 10));
        tx.send(chunk).unwrap();
        let result = collect_send_output(
            rx,
            "",
            Some(CompletionScanner::new()),
            false,
            CollectTiming {
                injected_at: tokio::time::Instant::now(),
                wait: Duration::from_millis(500),
                quiesce: Duration::from_millis(5),
            },
            "t",
        )
        .await;
        assert!(result.truncated);
        assert!(result.completed);
        assert!(result.output.len() <= SEND_OUTPUT_CAP);
        assert_eq!(result.exit_code, Some(0));
    }

    #[test]
    fn scanner_parses_bel_terminated_events() {
        let mut s = CompletionScanner::new();
        s.feed(b"out\x1b]9;10;0\x07more");
        assert_eq!(s.count, 1);
        assert_eq!(s.last_exit, Some(0));
    }

    #[test]
    fn scanner_parses_st_terminated_events() {
        let mut s = CompletionScanner::new();
        s.feed(b"out\x1b]9;10;127\x1b\\tail");
        assert_eq!(s.count, 1);
        assert_eq!(s.last_exit, Some(127));
    }

    #[test]
    fn scanner_joins_event_across_chunks() {
        let mut s = CompletionScanner::new();
        s.feed(b"out\x1b]9;10;2");
        assert_eq!(s.count, 0);
        s.feed(b"\x07done");
        assert_eq!(s.count, 1);
        assert_eq!(s.last_exit, Some(2));
    }

    #[test]
    fn scanner_ignores_cwd_reports_and_colors() {
        let mut s = CompletionScanner::new();
        s.feed(b"\x1b]9;9;/home\x07\x1b[31mred\x1b[0m\x1b]9;10;1\x07");
        assert_eq!(s.count, 1);
        assert_eq!(s.last_exit, Some(1));
    }

    #[test]
    fn scanner_counts_multiple_events_and_keeps_last_code() {
        let mut s = CompletionScanner::new();
        s.feed(b"\x1b]9;10;0\x07\x1b]9;10;3\x07");
        assert_eq!(s.count, 2);
        assert_eq!(s.last_exit, Some(3));
    }

    #[test]
    fn scanner_rejects_overlong_and_empty_codes() {
        let mut s = CompletionScanner::new();
        s.feed(b"\x1b]9;10;1234\x07\x1b]9;10;\x07");
        assert_eq!(s.count, 0);
        assert_eq!(s.last_exit, None);
    }

    #[test]
    fn parse_completion_at_matches_exact_boundaries() {
        let b = b"\x1b]9;10;0\x07".as_slice();
        assert_eq!(parse_completion_at(b, 0), Some((0, b.len())));
        // 中间字节不是数字也不是终止符：非事件
        assert_eq!(parse_completion_at(b"\x1b]9;10x0\x07", 0), None);
        // 事件前有杂讯：只认精确头部（含杂讯下标与 BEL 后的结束下标）
        assert_eq!(parse_completion_at(b"x\x1b]9;10;9\x07", 1), Some((9, 10)));
    }

    #[test]
    fn resolve_completion_bash_as_sh_via_readlink() {
        let (line, mode) = resolve_completion("/bin/sh", "/bin/bash", false);
        assert_eq!(mode, ssh_svc::CompletionMode::Hooked);
        assert!(line.unwrap().contains("__arc"));
    }

    #[test]
    fn resolve_completion_zsh_hooked_with_cwd_gate() {
        let (on, mode) = resolve_completion("/bin/zsh", "", true);
        assert_eq!(mode, ssh_svc::CompletionMode::Hooked);
        let on = on.unwrap();
        assert!(on.contains("9;9;"), "cwd 变体应上报 9;9");
        assert!(on.contains("9;10;"), "cwd 变体仍应上报 9;10");
        let (off, _) = resolve_completion("/bin/zsh", "", false);
        let off = off.unwrap();
        assert!(!off.contains("9;9;"), "非 cwd 变体不应上报 9;9");
        assert!(off.contains("9;10;"));
    }

    #[test]
    fn telemetry_lines_stay_short_to_avoid_wrap_residue() {
        // 注入行超过终端列宽会折行，上移擦除只清一行，前面的回显残影
        // 会留在用户终端（255 字符线体在 ~250 列终端露馅的教训）
        for cwd in [true, false] {
            assert!(
                telemetry_line_bash(cwd).len() <= 160,
                "bash 线体过长: {}",
                telemetry_line_bash(cwd)
            );
            assert!(
                telemetry_line_zsh(cwd).len() <= 160,
                "zsh 线体过长: {}",
                telemetry_line_zsh(cwd)
            );
        }
    }

    #[test]
    fn resolve_completion_posix_sh_family_marker() {
        for sh in [
            "/bin/sh",
            "/usr/bin/dash",
            "/bin/ash",
            "/bin/ksh",
            "/bin/mksh",
        ] {
            let (line, mode) = resolve_completion(sh, "", false);
            assert_eq!(mode, ssh_svc::CompletionMode::Marker, "shell={sh}");
            assert!(line.is_none());
        }
    }

    #[test]
    fn resolve_completion_plain_sh_symlink_stays_marker() {
        // macOS /bin/sh 是实体文件：readlink 原样返回，仍走标记模式
        let (_, mode) = resolve_completion("/bin/sh", "/bin/sh", false);
        assert_eq!(mode, ssh_svc::CompletionMode::Marker);
    }

    #[test]
    fn resolve_completion_other_shells_silent() {
        for sh in ["/bin/csh", "/usr/bin/fish", "/usr/bin/pwsh", ""] {
            let (line, mode) = resolve_completion(sh, "", false);
            assert_eq!(mode, ssh_svc::CompletionMode::None, "shell={sh}");
            assert!(line.is_none());
        }
    }

    #[test]
    fn marker_echo_strip_unbounded_survives_many_occurrences() {
        // marker 行每次 AI 注入都回显一次：剥离器无 20s/10 次上限，
        // 会话生命周期内持续生效
        let target = SH_MARKER_LINE.trim_end_matches('\n');
        let mut s = CwdEchoStripper::unbounded(target);
        let t = target.as_bytes();
        for _ in 0..(MAX_ECHO_OCCURRENCES + 5) {
            assert!(s.feed(t).is_empty(), "unbounded 剥离器不应停止剥离");
        }
    }

    #[test]
    fn marker_echo_strip_survives_past_deadline_window() {
        // 与 new() 的 20s 时限对照：unbounded 靠字段豁免时限判断，
        // 构造后立即喂入即可验证（时限路径无法在单测中等待真实时间，
        // 这里验证的是「不因 done 提前放行」这一行为面）
        let target = SH_MARKER_LINE.trim_end_matches('\n');
        let mut s = CwdEchoStripper::unbounded(target);
        let t = target.as_bytes();
        assert!(s.feed(&[b'x'; 64]).starts_with(b"x"));
        assert!(s.feed(t).is_empty());
        assert!(s.feed(t).is_empty());
    }

    #[test]
    fn merge_marker_appends_to_last_command_line() {
        let merged = merge_marker("echo hello\n").unwrap();
        assert_eq!(merged, format!("echo hello{MARKER_SUFFIX}\n"));
        // 多行 body：后缀只依附最后一个非空行
        assert_eq!(
            merge_marker("echo a\necho hello\n").unwrap(),
            format!("echo a\necho hello{MARKER_SUFFIX}\n")
        );
    }

    #[test]
    fn merge_marker_strips_trailing_semicolon_and_blank_lines() {
        assert_eq!(
            merge_marker("echo a;\n").unwrap(),
            format!("echo a{MARKER_SUFFIX}\n")
        );
        assert_eq!(
            merge_marker("echo a\n\n").unwrap(),
            format!("echo a{MARKER_SUFFIX}\n")
        );
    }

    #[test]
    fn merge_marker_rejects_blank_body_and_heredoc_terminator() {
        assert!(merge_marker("  \n\n").is_none());
        // body 含 << 且末行为裸词：疑似 heredoc 终止符，不并入
        assert!(merge_marker("cat <<EOF\nhi\nEOF\n").is_none());
        // 无 << 时裸词末行正常并入
        assert!(merge_marker("EOF\n").unwrap().contains(MARKER_SUFFIX));
    }

    #[test]
    fn marker_strip_target_selects_by_payload_shape() {
        // 后缀并入式：目标为后缀本身（命令文本保留可见）
        assert_eq!(
            marker_strip_target(&format!("echo hello{MARKER_SUFFIX}\n")),
            Some(MARKER_SUFFIX)
        );
        // 独立上报行退路：目标为整行
        assert_eq!(
            marker_strip_target(SH_MARKER_LINE),
            Some(SH_MARKER_LINE.trim())
        );
        // 非 marker 注入（悬空半行等）：不重置
        assert_eq!(marker_strip_target("ls /tmp"), None);
    }
}
