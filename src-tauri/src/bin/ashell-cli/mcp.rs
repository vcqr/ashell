//! `ashell-cli mcp` —— stdio MCP 服务端。
//!
//! 把 `/api/agent/*` 暴露成 MCP 工具，供 AI Agent 客户端（Claude Code 等）拉起。
//! 权限边界完全由 Agent 令牌的作用域决定：这里没有任何绕过服务端校验的能力，
//! 每个工具都是一次普通的 HTTP 调用。
//!
//! 注意：**stdout 是 MCP 协议通道**，本模块任何输出都必须走 stderr。

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use rust_mcp_sdk::macros::{mcp_tool, JsonSchema};
use rust_mcp_sdk::mcp_server::{server_runtime, McpServerOptions, ServerHandler};
use rust_mcp_sdk::schema::{
    schema_utils::CallToolError, CallToolRequestParams, CallToolResult, Implementation,
    ListToolsResult, ListToolsResultCacheScope, PaginatedRequestParams, RpcError,
    ServerCapabilities, ServerCapabilitiesTools, ServerResult, TextContent,
};
use rust_mcp_sdk::{
    tool_box, McpServer, RequestContext, ServerDetails, StdioTransport, ToMcpServerHandler,
    TransportOptions,
};
use serde_json::{json, Value};

use rust_mcp_sdk::schema::{schema_utils::CustomRequest, GenericResult};

use super::{call, call_multipart, call_raw, encode_query, resolve_host, Opts};

/// MCP 侧文件读写只走文本：二进制 / 大文件请用 CLI（sftp-get / sftp-put）
const SFTP_TEXT_CAP: usize = 200_000;
const SFTP_TEXT_CAP_MAX: usize = 1_000_000;

const DEFAULT_EXEC_TIMEOUT_MS: u64 = 30_000;
const MAX_EXEC_TIMEOUT_MS: u64 = 120_000;

// ── 工具定义（字段上的文档注释会进入 JSON Schema 的 description）──

#[mcp_tool(
    name = "list_hosts",
    description = "List the hosts this token is authorized to access. Returns id, name, address, port, protocol, username and folder for each host."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListHosts {}

#[mcp_tool(
    name = "connect",
    description = "Optional pre-warming: open a session to a host and return a session id (sid) for exec. Not required before exec — exec can take host directly. Reuses an existing live session for the same host when there is one (probed first, dead ones rebuilt); set fresh=true to force a brand-new session. The host must be in the token's scope and its SSH host key must already be trusted in AShell. For 2FA/keyboard-interactive hosts, first call returns a 401 keyboard-interactive error listing prompts (answered=false); retry with kbd_answers in that order."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Connect {
    /// Host id (number) or exact host name.
    host: String,
    /// Force a brand-new session instead of reusing an existing one for this host. Default: false.
    fresh: Option<bool>,
    /// Answers for SSH keyboard-interactive prompts (2FA/TOTP), in the exact order of prompts with answered=false from the 401 error. Omit on first call; on 401 ask the user for the codes and retry ONCE. Never guess TOTP codes or loop on 401. Stored passwords are spliced server-side (never returned to you). Once connected, sftp_* and job_* tools reuse this session without needing codes again.
    kbd_answers: Option<Vec<String>>,
}

#[mcp_tool(
    name = "exec",
    description = "Run one command on a host and wait for it to finish. Pass host (id or exact name; opens or reuses a session automatically — connect is not required) or sid (from connect). Returns exit code, stdout and stderr. The shell is NOT stateful: cd/export/set do not persist across calls, so use absolute paths or `cd /dir && cmd`. Never run interactive or full-screen commands (vim, top, less, tail -f, mysql): they wait for input you cannot provide. timeout_ms is a hard cap (default 30000, max 120000); timed_out means the command may still be running on the host — do not re-run it blindly."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Exec {
    /// Host id (number) or exact host name. Preferred: opens or reuses a live session for this host automatically.
    host: Option<String>,
    /// Session id returned by connect (use when you already hold a sid; host takes precedence if both are passed).
    sid: Option<String>,
    /// Command to run on the remote host.
    cmd: String,
    /// Hard cap in milliseconds for waiting on the command (default 30000, max 120000).
    #[serde(alias = "wait_ms")]
    timeout_ms: Option<u64>,
    /// Bypass the dangerous-command guard. Only honored with the global access token; a scoped agent token is never granted this (its own allow_dangerous setting decides). Default: false. Pass true ONLY after the user explicitly approves this specific command in the conversation; otherwise keep false and explain the block (and the risk) to the user.
    allow_dangerous: Option<bool>,
    /// Answers for SSH keyboard-interactive prompts (2FA/TOTP) when opening a new session via host: values for prompts with answered=false in order (from a previous 401 error). Omit for an already connected sid. Ask the user for codes; never guess or loop on 401. Once connected, subsequent calls reuse the session without codes.
    kbd_answers: Option<Vec<String>>,
}

#[mcp_tool(
    name = "disconnect",
    description = "Close a session opened with connect."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Disconnect {
    /// Session id returned by connect (or by exec's JSON output / list_sessions).
    sid: String,
}

#[mcp_tool(
    name = "list_sessions",
    description = "List the sessions currently open for this token (sid, host, idle seconds). Sessions idle for 30 minutes are closed automatically."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListSessions {}

#[mcp_tool(
    name = "list_terminal_sessions",
    description = "List the terminals the user currently has open in AShell that this token may reuse (sid, kind ssh/telnet/serial/local, host, completion signal). The global access token sees every open terminal, including local shells on the machine running AShell; an agent token sees terminals of hosts inside its scope only when the token was created with allow_terminal enabled, never local ones. Prefer connect + exec for ordinary command execution; use a terminal only when you need the user's live shell (state it is already in, sudo already done)."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListTerminalSessions {}

#[mcp_tool(
    name = "terminal_exec",
    description = "Inject a command into a terminal the user has open (sid from list_terminal_sessions) and collect its output. The command is typed into the user's visible terminal: that shell is stateful (cd / export / sudo -s persist between calls and change what the user sees next) and has a TTY. The user is watching this screen — never send passwords, confirmations or full-screen/interactive programs (vim, top, less, tail -f). On terminals with completion=none the exit code is null: judge success from the output. wait_ms is a hard cap (default 30000, max 120000); timed_out or quiesced means the command may still be running — do not re-send it blindly."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TerminalExec {
    /// Terminal session id returned by list_terminal_sessions.
    sid: String,
    /// Command to inject into the terminal. Multi-line commands are allowed; the trailing newline is added automatically.
    cmd: String,
    /// Hard cap in milliseconds for waiting on output (default 30000, max 120000).
    #[serde(alias = "wait_ms")]
    timeout_ms: Option<u64>,
    /// Bypass the dangerous-command guard. Only honored with the global access token; a scoped agent token is never granted this. Default: false. Pass true ONLY after the user explicitly approves this specific command in the conversation; otherwise keep false and explain the block (and the risk) to the user.
    allow_dangerous: Option<bool>,
}

#[mcp_tool(
    name = "add_host",
    description = "Register a new SSH host in AShell. Requires the host_write capability (or the global access token); an agent token may only create hosts inside the folders it is authorized for (the root folder is never writable by an agent token). The password is stored encrypted by AShell and is never returned — never echo it back to the user. Only SSH hosts can be created. The new host's SSH host key is NOT trusted automatically: the user must trust the fingerprint in AShell before the first connect."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddHost {
    /// Display name of the host.
    name: String,
    /// Hostname or IP address.
    addr: String,
    /// Login user name.
    #[serde(alias = "user")]
    username: String,
    /// SSH port. Default: 22.
    port: Option<u32>,
    /// Login password, stored encrypted by AShell. Omit for key-based or password-prompt logins.
    password: Option<String>,
    /// Path of a private key file on the machine running AShell (read at connect time).
    private_key_path: Option<String>,
    /// Target folder id. Default 0 (root) — only the global access token may write there.
    gid: Option<i64>,
    /// Free-form note.
    desc: Option<String>,
    /// Id of an existing SSH host to use as a jump host. It must be inside the token's scope.
    jump_host_id: Option<i64>,
}

#[mcp_tool(
    name = "delete_host",
    description = "Soft-delete a host from AShell (credentials are kept, so the user can restore it). Requires the host_delete capability (or the global access token) and the host must be inside the token's scope. Deletion is refused while another host uses this one as its jump host. Pass confirm=true ONLY after the user has explicitly approved deleting this specific host in the conversation; with confirm=false nothing is deleted and the target is only reported back."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteHost {
    /// Host id (number) or exact host name.
    host: String,
    /// Must be true to actually delete. Set it only after the user explicitly approves this deletion.
    confirm: bool,
}

#[mcp_tool(
    name = "restore_host",
    description = "Restore a host that was soft-deleted (the inverse of delete_host). Requires the host_delete capability (or the global access token) and the host must be inside the token's scope. Takes the host id only: deleted hosts are not listed by list_hosts. Restoring fails when the host's folder was deleted or when its jump host is still deleted."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreHost {
    /// Id of the soft-deleted host.
    id: i64,
}

#[mcp_tool(
    name = "list_groups",
    description = "List the folders this token is authorized for (id, parent_id, name, level). Use a folder id as gid when calling add_host or update_host — hosts only carry the folder name, and empty folders are invisible in list_hosts. The root folder (gid 0) is never writable by an agent token."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListGroups {}

#[mcp_tool(
    name = "whoami",
    description = "Describe the credential in use: token name and prefix, capabilities, authorized folders and hosts, the dangerous-command and terminal-reuse switches, and the expiry. Call it when something is refused with 403 to see what this token may actually do. The token itself is never returned."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Whoami {}

#[mcp_tool(
    name = "update_host",
    description = "Change an existing SSH host. Requires the host_write capability (or the global access token); the host must be inside the token's scope, and a new gid / jump host must be in scope too. Fields you do NOT pass are left unchanged. Pass clear_password=true to drop the stored password and clear_jump_host=true to drop the jump host — never pass both a new value and its clear flag. The password is stored encrypted by AShell and never returned: do not echo it back to the user. Only SSH hosts can be updated."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateHost {
    /// Host id (number) or exact host name.
    host: String,
    /// New display name.
    name: Option<String>,
    /// New hostname or IP address.
    addr: Option<String>,
    /// New login user name.
    #[serde(alias = "user")]
    username: Option<String>,
    /// New SSH port.
    port: Option<u32>,
    /// New login password, stored encrypted by AShell.
    password: Option<String>,
    /// Remove the stored password. Mutually exclusive with password.
    clear_password: Option<bool>,
    /// New path of a private key file on the machine running AShell.
    private_key_path: Option<String>,
    /// Move the host to this folder id.
    gid: Option<i64>,
    /// New free-form note.
    desc: Option<String>,
    /// New jump host id. Mutually exclusive with clear_jump_host.
    jump_host_id: Option<i64>,
    /// Remove the jump host. Mutually exclusive with jump_host_id.
    clear_jump_host: Option<bool>,
}

#[mcp_tool(
    name = "sftp_list",
    description = "List a remote directory (name, type, size, symlink target) over SFTP. Requires the sftp capability (or the global access token); the host must be inside the token's scope. path must be an absolute remote path; omit to list the home directory."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SftpList {
    /// Host id (number) or exact host name.
    host: String,
    /// Absolute remote path. Defaults to the session's home directory.
    #[serde(alias = "remote")]
    path: Option<String>,
}

#[mcp_tool(
    name = "sftp_download",
    description = "Read a remote file over SFTP and return its content as text (UTF-8 lossy). Requires the sftp capability (or the global access token) and an absolute remote path. Output is capped at max_bytes (default 200000, max 1000000) — for large or binary files use the ashell-cli sftp-get command instead. Do not use this on files that are not text."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SftpDownload {
    /// Host id (number) or exact host name.
    host: String,
    /// Absolute remote path.
    #[serde(alias = "path")]
    remote: String,
    /// Cap in bytes for the returned content (default 200000, max 1000000); content beyond the cap is cut and reported as truncated.
    max_bytes: Option<u32>,
}

#[mcp_tool(
    name = "sftp_upload",
    description = "Write text content to a remote file over SFTP. Requires the sftp capability (or the global access token) and an absolute remote path. The target is never overwritten unless force=true; ask the user before overwriting an existing file. For binary or large files use the ashell-cli sftp-put command instead."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SftpUpload {
    /// Host id (number) or exact host name.
    host: String,
    /// Absolute remote path.
    #[serde(alias = "path")]
    remote: String,
    /// File content written as UTF-8 text.
    content: String,
    /// Overwrite the target if it already exists. Default: false.
    force: Option<bool>,
}

#[mcp_tool(
    name = "job_start",
    description = "Start a long-running background job on a remote host (>120s commands that would exceed the exec timeout). Requires the exec capability. The command runs detached from the session (nohup): its stdout/stderr go to a log file and the exit code is written to a file in workdir (default ~/.ashell-jobs) on the REMOTE host. Returns job_id and paths; follow progress with job_logs, finish state with job_status, stop it with job_kill. The service keeps no state: always pass the same host and workdir you started with. The command goes through the same dangerous-command guard as exec, including inside nohup/sh -c wrappers — do not try to bypass it. When blocked, explain the reason and risk to the user; only pass allow_dangerous=true (global token) after the user explicitly approves this command. Remember the returned job_id: nothing on the server tracks it for you."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobStart {
    /// Host id (number) or exact host name.
    host: String,
    /// Command to run in the background.
    cmd: String,
    /// Remote directory for log/exit/pid files. Absolute path or ~/... Default: ~/.ashell-jobs. Must match across job_logs / job_status / job_kill calls.
    workdir: Option<String>,
    /// Bypass the dangerous-command guard. Only honored with the global access token; a scoped agent token uses its own allow_dangerous setting. Default: false. Pass true ONLY after the user explicitly approves this specific command in the conversation.
    allow_dangerous: Option<bool>,
}

#[mcp_tool(
    name = "list_jobs",
    description = "List background jobs (job ids) found in a remote workdir. finished=true means the .exit file exists (the command ended; get its exit code with job_status). The service keeps no state — this just lists files, so jobs survive AShell restarts."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListJobs {
    /// Host id (number) or exact host name.
    host: String,
    /// Remote directory. Default: ~/.ashell-jobs.
    workdir: Option<String>,
}

#[mcp_tool(
    name = "job_status",
    description = "Check a background job: running / done (with exit code) / gone (pid dead, no exit code — the shell may have been killed or the host rebooted)."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobStatus {
    /// Host id (number) or exact host name.
    host: String,
    /// Job id returned by job_start.
    job: String,
    /// Remote directory the job was started in. Default: ~/.ashell-jobs.
    workdir: Option<String>,
}

#[mcp_tool(
    name = "job_logs",
    description = "Read the tail of a background job's log (last `bytes` bytes, default 200000, max 1000000). Returns output, total size and truncated flag. Poll it instead of re-running the job when you need more output."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobLogs {
    /// Host id (number) or exact host name.
    host: String,
    /// Job id returned by job_start.
    job: String,
    /// Remote directory the job was started in. Default: ~/.ashell-jobs.
    workdir: Option<String>,
    /// Cap in bytes for this read (default 200000, max 1000000).
    bytes: Option<u32>,
}

#[mcp_tool(
    name = "job_kill",
    description = "Stop a background job: sends SIGKILL to the shell pid recorded at start, so the job reports gone afterwards (no exit code). Child processes the command spawned may survive. Only kill jobs you started or that the user explicitly asks you to stop."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JobKill {
    /// Host id (number) or exact host name.
    host: String,
    /// Job id returned by job_start.
    job: String,
    /// Remote directory the job was started in. Default: ~/.ashell-jobs.
    workdir: Option<String>,
}

tool_box!(
    AgentTools,
    [
        ListHosts,
        Connect,
        Exec,
        Disconnect,
        ListSessions,
        ListTerminalSessions,
        TerminalExec,
        AddHost,
        DeleteHost,
        RestoreHost,
        ListGroups,
        Whoami,
        UpdateHost,
        SftpList,
        SftpDownload,
        SftpUpload,
        JobStart,
        ListJobs,
        JobStatus,
        JobLogs,
        JobKill
    ]
);

// ── 结果封装 ──

fn ok_text(text: impl Into<String>) -> CallToolResult {
    CallToolResult::text_content(vec![TextContent::from(text.into())])
}

/// 工具级错误：按 MCP 规范放进结果并置 isError，让模型能看到原因并自我纠正，
/// 而不是变成协议层错误
fn err_text(text: impl Into<String>) -> CallToolResult {
    CallToolResult::with_error(CallToolError::from_message(text.into()))
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

/// 取 `bytes[..min(len, cap)]` 中最长的合法 UTF-8 前缀（切点落在多字节字符中间时退到该字符首字节前）
fn utf8_prefix(bytes: &[u8], cap: usize) -> &str {
    let slice = &bytes[..bytes.len().min(cap)];
    match std::str::from_utf8(slice) {
        Ok(s) => s,
        Err(e) => std::str::from_utf8(&slice[..e.valid_up_to()]).unwrap_or(""),
    }
}

/// exec 结果 → 状态行 + stdout（+ stderr），与 sidecar cmd_exec 的口径一致
fn format_exec(v: &Value) -> String {
    let stdout = v.get("stdout").and_then(Value::as_str).unwrap_or("");
    let stderr = v.get("stderr").and_then(Value::as_str).unwrap_or("");
    let timed_out = v.get("timed_out").and_then(Value::as_bool).unwrap_or(false);
    let exit = v.get("exit_status").and_then(Value::as_i64);

    let mut out = String::new();
    match exit {
        Some(code) => out.push_str(&format!("exit_code: {code}\n")),
        None if timed_out => out.push_str(
            "timed_out: the command did not finish within the cap; output below may be partial \
             and the command may still be running on the host — do not re-run it blindly\n",
        ),
        None => out.push_str("exit_code: unavailable\n"),
    }
    out.push('\n');
    out.push_str(stdout);
    if !stderr.is_empty() {
        out.push_str("\n--- stderr ---\n");
        out.push_str(stderr);
    }
    out
}

/// terminal_exec 结果 → 状态行 + 终端输出。退出码只在会话有完成信号时才有
fn format_terminal(v: &Value) -> String {
    let output = v.get("output").and_then(Value::as_str).unwrap_or("");
    let flag = |name: &str| v.get(name).and_then(Value::as_bool).unwrap_or(false);
    let exit = v.get("exit_code").and_then(Value::as_i64);

    let mut out = String::new();
    if flag("timed_out") {
        out.push_str(
            "timed_out: the command did not finish within the cap; output below may be partial \
             and the command may still be running in the terminal — do not re-send it blindly\n",
        );
    } else if flag("session_closed") {
        out.push_str(
            "exit_code: unavailable (the terminal session closed while collecting; output may \
             be incomplete)\n",
        );
    } else {
        let no_signal = v.get("completion").and_then(Value::as_str) == Some("none");
        match exit {
            Some(code) => out.push_str(&format!("exit_code: {code}\n")),
            None if no_signal => out.push_str(
                "exit_code: unavailable (this terminal has no completion signal; judge success \
                 from the output)\n",
            ),
            None if flag("quiesced") => out.push_str(
                "exit_code: unavailable (completion signal not observed; the command may still \
                 be running in the terminal)\n",
            ),
            None => out.push_str("exit_code: unavailable\n"),
        }
    }
    if flag("truncated") {
        out.push_str("output_truncated: true (200KB cap)\n");
    }
    out.push('\n');
    out.push_str(output);
    out
}

// ── Handler ──

struct AgentHandler {
    client: reqwest::Client,
    opts: Opts,
}

impl AgentHandler {
    async fn list_hosts(&self) -> CallToolResult {
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            "/api/agent/hosts",
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn connect(
        &self,
        host: &str,
        fresh: bool,
        kbd_answers: Option<&[String]>,
    ) -> CallToolResult {
        let hosts = match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            "/api/agent/hosts",
            None,
        )
        .await
        {
            Ok(v) => v,
            Err(e) => return err_text(format!("{e:#}")),
        };
        let host_id = match resolve_host(&hosts, host) {
            Ok(id) => id,
            Err(e) => return err_text(format!("{e:#}")),
        };

        let mut body = json!({ "host_id": host_id, "reuse": !fresh });
        if let Some(a) = kbd_answers.filter(|a| !a.is_empty()) {
            body["kbd_answers"] = json!(a);
        }

        match call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            "/api/agent/sessions",
            Some(body),
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn exec(
        &self,
        host: Option<&str>,
        sid: Option<&str>,
        cmd: &str,
        timeout_ms: Option<u64>,
        allow_dangerous: Option<bool>,
        kbd_answers: Option<&[String]>,
    ) -> CallToolResult {
        let timeout = timeout_ms
            .unwrap_or(DEFAULT_EXEC_TIMEOUT_MS)
            .clamp(1, MAX_EXEC_TIMEOUT_MS);

        let session_id = match host.map(str::trim).filter(|h| !h.is_empty()) {
            Some(h) => match self.open_session(h, kbd_answers).await {
                Ok(id) => id,
                Err(e) => return err_text(e),
            },
            None => match sid.map(str::trim).filter(|s| !s.is_empty()) {
                Some(s) => s.to_string(),
                None => {
                    return err_text(
                        "exec needs either host (host id or exact name) or sid (from connect)",
                    )
                }
            },
        };

        match call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            &format!("/api/agent/sessions/{session_id}/exec"),
            Some(json!({
                "cmd": cmd,
                "timeout_ms": timeout,
                "allow_dangerous": allow_dangerous.unwrap_or(false),
            })),
        )
        .await
        {
            Ok(v) => ok_text(format_exec(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn list_terminal_sessions(&self) -> CallToolResult {
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            "/api/agent/terminal-sessions",
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn terminal_exec(
        &self,
        sid: &str,
        cmd: &str,
        wait_ms: Option<u64>,
        allow_dangerous: Option<bool>,
    ) -> CallToolResult {
        let wait = wait_ms
            .unwrap_or(DEFAULT_EXEC_TIMEOUT_MS)
            .clamp(1, MAX_EXEC_TIMEOUT_MS);

        match call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            &format!("/api/agent/terminal-sessions/{sid}/exec"),
            Some(json!({
                "cmd": cmd,
                "wait_ms": wait,
                "allow_dangerous": allow_dangerous.unwrap_or(false),
            })),
        )
        .await
        {
            Ok(v) => ok_text(format_terminal(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn disconnect(&self, sid: &str) -> CallToolResult {
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::DELETE,
            &format!("/api/agent/sessions/{sid}"),
            None,
        )
        .await
        {
            Ok(_) => ok_text(format!("disconnected {sid}")),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn list_sessions(&self) -> CallToolResult {
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            "/api/agent/sessions",
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn add_host(&self, t: &AddHost) -> CallToolResult {
        let mut body = json!({
            "name": t.name,
            "addr": t.addr,
            "username": t.username,
        });
        if let Some(obj) = body.as_object_mut() {
            if let Some(v) = t.port {
                obj.insert("port".into(), json!(v.to_string()));
            }
            if let Some(v) = &t.password {
                obj.insert("password".into(), json!(v));
            }
            if let Some(v) = &t.private_key_path {
                obj.insert("private_key_path".into(), json!(v));
            }
            if let Some(v) = t.gid {
                obj.insert("gid".into(), json!(v));
            }
            if let Some(v) = &t.desc {
                obj.insert("desc".into(), json!(v));
            }
            if let Some(v) = t.jump_host_id {
                obj.insert("jump_host_id".into(), json!(v));
            }
        }

        match call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            "/api/agent/hosts",
            Some(body),
        )
        .await
        {
            // 只回主机脱敏信息：密码由服务端加密存储，不会出现在结果里
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn delete_host(&self, host: &str, confirm: bool) -> CallToolResult {
        let hosts = match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            "/api/agent/hosts",
            None,
        )
        .await
        {
            Ok(v) => v,
            Err(e) => return err_text(format!("{e:#}")),
        };
        let id = match resolve_host(&hosts, host) {
            Ok(id) => id,
            Err(e) => return err_text(format!("{e:#}")),
        };
        let target = hosts
            .as_array()
            .and_then(|list| {
                list.iter()
                    .find(|h| h.get("id").and_then(Value::as_i64) == Some(id))
            })
            .cloned()
            .unwrap_or(Value::Null);

        if !confirm {
            return err_text(format!(
                "not deleted: confirm=true is required. Ask the user to approve deleting this \
                 host, then call delete_host again with confirm=true.\n{}",
                pretty(&target)
            ));
        }

        match call(
            &self.client,
            &self.opts,
            reqwest::Method::DELETE,
            &format!("/api/agent/hosts/{id}"),
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn restore_host(&self, id: i64) -> CallToolResult {
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            &format!("/api/agent/hosts/{id}/restore"),
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn list_groups(&self) -> CallToolResult {
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            "/api/agent/groups",
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn whoami(&self) -> CallToolResult {
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            "/api/agent/whoami",
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn update_host(&self, t: &UpdateHost) -> CallToolResult {
        let hosts = match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            "/api/agent/hosts",
            None,
        )
        .await
        {
            Ok(v) => v,
            Err(e) => return err_text(format!("{e:#}")),
        };
        let id = match resolve_host(&hosts, &t.host) {
            Ok(id) => id,
            Err(e) => return err_text(format!("{e:#}")),
        };

        // 只发传了的字段：服务端对 desc / private_key_path 等是「缺省即清空」
        let mut body = json!({});
        if let Some(obj) = body.as_object_mut() {
            if let Some(v) = &t.name {
                obj.insert("name".into(), json!(v));
            }
            if let Some(v) = &t.addr {
                obj.insert("addr".into(), json!(v));
            }
            if let Some(v) = &t.username {
                obj.insert("username".into(), json!(v));
            }
            if let Some(v) = t.port {
                obj.insert("port".into(), json!(v.to_string()));
            }
            if let Some(v) = &t.password {
                obj.insert("password".into(), json!(v));
            }
            if t.clear_password == Some(true) {
                obj.insert("clear_password".into(), json!(true));
            }
            if let Some(v) = &t.private_key_path {
                obj.insert("private_key_path".into(), json!(v));
            }
            if let Some(v) = t.gid {
                obj.insert("gid".into(), json!(v));
            }
            if let Some(v) = &t.desc {
                obj.insert("desc".into(), json!(v));
            }
            if let Some(v) = t.jump_host_id {
                obj.insert("jump_host_id".into(), json!(v));
            }
            if t.clear_jump_host == Some(true) {
                obj.insert("clear_jump_host".into(), json!(true));
            }
        }
        if body.as_object().is_some_and(|o| o.is_empty()) {
            return err_text("nothing to change: pass at least one field");
        }

        match call(
            &self.client,
            &self.opts,
            reqwest::Method::PUT,
            &format!("/api/agent/hosts/{id}"),
            Some(body),
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    /// 解析主机并建立（或复用）会话，返回 sid（SFTP / job 复用 exec 的会话模型：
    /// 先用 connect / exec(host, kbd_answers) 过一次 2FA 建立会话后，这里直接复用已活会话）
    async fn open_session(
        &self,
        host: &str,
        kbd_answers: Option<&[String]>,
    ) -> std::result::Result<String, String> {
        let hosts = call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            "/api/agent/hosts",
            None,
        )
        .await
        .map_err(|e| format!("{e:#}"))?;
        let host_id = resolve_host(&hosts, host).map_err(|e| format!("{e:#}"))?;
        let mut body = json!({ "host_id": host_id, "reuse": true });
        if let Some(a) = kbd_answers.filter(|a| !a.is_empty()) {
            body["kbd_answers"] = json!(a);
        }
        let created = call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            "/api/agent/sessions",
            Some(body),
        )
        .await
        .map_err(|e| format!("{e:#}"))?;
        created
            .get("sid")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| "connect response has no sid".to_string())
    }

    async fn sftp_list(&self, host: &str, path: Option<&str>) -> CallToolResult {
        let sid = match self.open_session(host, None).await {
            Ok(sid) => sid,
            Err(e) => return err_text(e),
        };
        let mut query = format!("sid={}", encode_query(&sid));
        if let Some(p) = path.filter(|p| !p.is_empty()) {
            query.push_str(&format!("&path={}", encode_query(p)));
        }
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            &format!("/api/agent/sftp/list?{query}"),
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn sftp_download(
        &self,
        host: &str,
        remote: &str,
        max_bytes: Option<u32>,
    ) -> CallToolResult {
        let sid = match self.open_session(host, None).await {
            Ok(sid) => sid,
            Err(e) => return err_text(e),
        };
        let cap = max_bytes
            .unwrap_or(SFTP_TEXT_CAP as u32)
            .clamp(1, SFTP_TEXT_CAP_MAX as u32) as usize;
        let path = format!(
            "/api/agent/sftp/download?sid={}&filename={}",
            encode_query(&sid),
            encode_query(remote)
        );
        let resp = match call_raw(&self.client, &self.opts, reqwest::Method::GET, &path).await {
            Ok(v) => v,
            Err(e) => return err_text(format!("{e:#}")),
        };
        let total_size = resp.content_length();
        // 流式读到 cap 就停（多收的一个 chunk 用来确认确实还有后续字节），
        // 不再把整个远端文件拉进内存
        let mut bytes: Vec<u8> = Vec::with_capacity(cap.min(65_536));
        let mut has_more = false;
        let mut stream = resp.bytes_stream();
        while !has_more {
            match stream.next().await {
                Some(Ok(chunk)) => {
                    bytes.extend_from_slice(&chunk);
                    if bytes.len() > cap {
                        has_more = true;
                    }
                }
                Some(Err(e)) => return err_text(format!("read body: {e}")),
                None => break,
            }
        }

        if has_more {
            let content = utf8_prefix(&bytes, cap);
            let size_hint = match total_size {
                Some(n) => format!("file is at least {n} bytes"),
                None => format!("file exceeds {cap} bytes"),
            };
            return ok_text(format!(
                "truncated at {cap} bytes ({size_hint}; use ashell-cli sftp-get for the full file)\n{content}"
            ));
        }
        ok_text(String::from_utf8_lossy(&bytes))
    }

    async fn sftp_upload(
        &self,
        host: &str,
        remote: &str,
        content: &str,
        force: bool,
    ) -> CallToolResult {
        let sid = match self.open_session(host, None).await {
            Ok(sid) => sid,
            Err(e) => return err_text(e),
        };
        let part = match reqwest::multipart::Part::text(content.to_string())
            .file_name(
                remote
                    .rsplit('/')
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("upload")
                    .to_string(),
            )
            .mime_str("text/plain; charset=utf-8")
        {
            Ok(part) => part,
            Err(e) => return err_text(format!("mime: {e}")),
        };
        let form = reqwest::multipart::Form::new().part("file", part);
        let path = format!(
            "/api/agent/sftp/upload?sid={}&filename={}&force={}",
            encode_query(&sid),
            encode_query(remote),
            force
        );
        match call_multipart(&self.client, &self.opts, &path, form).await {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }
    async fn job_start(
        &self,
        host: &str,
        cmd: &str,
        workdir: Option<&str>,
        allow_dangerous: bool,
    ) -> CallToolResult {
        let sid = match self.open_session(host, None).await {
            Ok(sid) => sid,
            Err(e) => return err_text(e),
        };
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            "/api/agent/jobs",
            Some(json!({
                "sid": sid,
                "cmd": cmd,
                "workdir": workdir,
                "allow_dangerous": allow_dangerous,
            })),
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    /// job 状态 / 日志共用：GET + sid/workdir/job query
    async fn job_get(
        &self,
        action: &str,
        host: &str,
        job: &str,
        workdir: Option<&str>,
        extra: Option<String>,
    ) -> CallToolResult {
        let sid = match self.open_session(host, None).await {
            Ok(sid) => sid,
            Err(e) => return err_text(e),
        };
        let mut query = format!("sid={}", encode_query(&sid));
        if let Some(wd) = workdir.filter(|w| !w.is_empty()) {
            query.push_str(&format!("&workdir={}", encode_query(wd)));
        }
        query.push_str(&format!("&job={}", encode_query(job)));
        if let Some(extra) = extra {
            query.push_str(&extra);
        }
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            &format!("/api/agent/jobs{action}?{query}"),
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn list_jobs(&self, host: &str, workdir: Option<&str>) -> CallToolResult {
        let sid = match self.open_session(host, None).await {
            Ok(sid) => sid,
            Err(e) => return err_text(e),
        };
        let mut query = format!("sid={}", encode_query(&sid));
        if let Some(wd) = workdir.filter(|w| !w.is_empty()) {
            query.push_str(&format!("&workdir={}", encode_query(wd)));
        }
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::GET,
            &format!("/api/agent/jobs?{query}"),
            None,
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn job_kill(&self, host: &str, job: &str, workdir: Option<&str>) -> CallToolResult {
        let sid = match self.open_session(host, None).await {
            Ok(sid) => sid,
            Err(e) => return err_text(e),
        };
        match call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            "/api/agent/jobs/kill",
            Some(json!({ "sid": sid, "job": job, "workdir": workdir })),
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    /// 工具分发唯一入口：2026-07-28 标准分支与旧协议 custom 分支共用
    async fn execute_tool(&self, tool: AgentTools) -> CallToolResult {
        match tool {
            AgentTools::ListHosts(_) => self.list_hosts().await,
            AgentTools::Connect(t) => {
                self.connect(&t.host, t.fresh.unwrap_or(false), t.kbd_answers.as_deref())
                    .await
            }
            AgentTools::Exec(t) => {
                self.exec(
                    t.host.as_deref(),
                    t.sid.as_deref(),
                    &t.cmd,
                    t.timeout_ms,
                    t.allow_dangerous,
                    t.kbd_answers.as_deref(),
                )
                .await
            }
            AgentTools::Disconnect(t) => self.disconnect(&t.sid).await,
            AgentTools::ListSessions(_) => self.list_sessions().await,
            AgentTools::ListTerminalSessions(_) => self.list_terminal_sessions().await,
            AgentTools::TerminalExec(t) => {
                self.terminal_exec(&t.sid, &t.cmd, t.timeout_ms, t.allow_dangerous)
                    .await
            }
            AgentTools::AddHost(t) => self.add_host(&t).await,
            AgentTools::DeleteHost(t) => self.delete_host(&t.host, t.confirm).await,
            AgentTools::RestoreHost(t) => self.restore_host(t.id).await,
            AgentTools::ListGroups(_) => self.list_groups().await,
            AgentTools::Whoami(_) => self.whoami().await,
            AgentTools::UpdateHost(t) => self.update_host(&t).await,
            AgentTools::SftpList(t) => self.sftp_list(&t.host, t.path.as_deref()).await,
            AgentTools::SftpDownload(t) => {
                self.sftp_download(&t.host, &t.remote, t.max_bytes).await
            }
            AgentTools::SftpUpload(t) => {
                self.sftp_upload(&t.host, &t.remote, &t.content, t.force.unwrap_or(false))
                    .await
            }
            AgentTools::JobStart(t) => {
                self.job_start(
                    &t.host,
                    &t.cmd,
                    t.workdir.as_deref(),
                    t.allow_dangerous.unwrap_or(false),
                )
                .await
            }
            AgentTools::ListJobs(t) => self.list_jobs(&t.host, t.workdir.as_deref()).await,
            AgentTools::JobStatus(t) => {
                self.job_get("/status", &t.host, &t.job, t.workdir.as_deref(), None)
                    .await
            }
            AgentTools::JobLogs(t) => {
                let extra = t.bytes.map(|b| format!("&bytes={b}"));
                self.job_get("/logs", &t.host, &t.job, t.workdir.as_deref(), extra)
                    .await
            }
            AgentTools::JobKill(t) => self.job_kill(&t.host, &t.job, t.workdir.as_deref()).await,
        }
    }

    /// 按当前令牌能力位过滤工具列表：减少上下文占用，避免模型看到注定 403 的工具。
    /// whoami 查询失败 / 超时（如 AShell 未启动）时回退全量列表，让 tools/call 返回真实错误。
    async fn allowed_tools(&self) -> Vec<rust_mcp_sdk::schema::Tool> {
        let all = AgentTools::tools();
        let fetched = tokio::time::timeout(
            Duration::from_secs(5),
            call(
                &self.client,
                &self.opts,
                reqwest::Method::GET,
                "/api/agent/whoami",
                None,
            ),
        )
        .await;
        match fetched {
            Ok(Ok(whoami)) => all
                .into_iter()
                .filter(|t| tool_allowed_for_whoami(&t.name, &whoami))
                .collect(),
            _ => all,
        }
    }
}

/// 按 `whoami` 返回的主体能力位判定工具是否可见（纯函数，便于单测）
fn tool_allowed_for_whoami(tool_name: &str, whoami: &Value) -> bool {
    if whoami
        .get("global")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return true;
    }
    let scopes = whoami.get("scopes");
    let has_cap = |cap: &str| {
        scopes
            .and_then(|s| s.get("caps"))
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|v| v.as_str() == Some(cap)))
    };
    let allow_terminal = scopes
        .and_then(|s| s.get("allow_terminal"))
        .and_then(Value::as_bool)
        .unwrap_or(false);

    match tool_name {
        "list_hosts" | "list_groups" | "whoami" => true,
        "connect" | "exec" | "disconnect" | "list_sessions" | "job_start" | "list_jobs"
        | "job_status" | "job_logs" | "job_kill" => has_cap("exec"),
        "list_terminal_sessions" => allow_terminal,
        "terminal_exec" => has_cap("exec") && allow_terminal,
        "add_host" | "update_host" => has_cap("host_write"),
        "delete_host" | "restore_host" => has_cap("host_delete"),
        "sftp_list" | "sftp_download" | "sftp_upload" => has_cap("sftp"),
        _ => true,
    }
}

/// 把任意可序列化结果包装成 `GenericResult`（供 custom 分支的旧协议响应使用）。
/// `resultType: "complete"` 是 2026-07-28 `GenericResult` 的必填序列化字段，旧客户端
/// 按 MCP 结果对象的 passthrough 规则忽略未知字段，不影响解析。
fn into_generic_result<T: serde::Serialize>(value: &T) -> GenericResult {
    let v = serde_json::to_value(value).unwrap_or(Value::Null);
    let extra = v
        .as_object()
        .map(|obj| {
            obj.iter()
                .filter(|(k, _)| k.as_str() != "_meta" && k.as_str() != "resultType")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<serde_json::Map<String, Value>>()
        })
        .filter(|m| !m.is_empty());
    GenericResult {
        meta: None,
        result_type: "complete".to_string(),
        extra,
    }
}

const SERVER_INSTRUCTIONS: &str = "Workflow: call exec(host, cmd) directly with a host id or exact name (from \
list_hosts if needed) — exec opens or reuses a live session automatically and sessions idle out after 30 \
minutes, so you do NOT need connect before every command or disconnect after each one. Use connect only to \
pre-warm a connection or when you explicitly want a sid, and disconnect only to release connections early. \
If a host requires 2FA / keyboard-interactive, the first connect or exec(host, ...) fails with a 401 error listing \
the prompts needing answers (answered=false); ask the user for the codes and retry ONCE with kbd_answers in that \
order — never guess TOTP codes or loop on 401. Once a session is open, later calls (including sftp_* and job_*) \
reuse the live session and do not need codes again. \
exec runs one command per call in a fresh exec channel: the shell is not stateful (use `cd /dir && cmd` or \
absolute paths) and there is no TTY (sudo needs -n or NOPASSWD). To reuse a terminal the user has open instead, \
call list_terminal_sessions and then terminal_exec(sid, cmd): that shell is stateful and visible to the user, \
so never send passwords or interactive/full-screen programs to it. Terminal reuse is opt-in for agent tokens \
(allow_terminal when the token is created) and always available to the global access token. Dangerous commands \
(rm -rf, shutdown/reboot, raw block-device writes, ...) are blocked unless the token explicitly allows them \
(with the global access token, per call via allow_dangerous=true on exec / terminal_exec / job_start), and every \
command is audited. When a command is blocked, explain the reason and the risk to the user and ask for approval; \
only pass allow_dangerous=true after the user explicitly agrees. Host management is separate and opt-in: add_host \
and update_host need the host_write capability, delete_host and restore_host need host_delete, and an agent \
token may only touch hosts inside the folders it is authorized for (the root folder is never writable by an \
agent token). Deletion is a soft delete — the host disappears from list_hosts but its credentials are kept and \
restore_host(id) brings it back — so call delete_host with confirm=true only after the user explicitly approves \
deleting that specific host, and never echo a password you passed to add_host back to the user. list_groups \
returns the folder ids to use as gid (hosts only carry the folder name, and empty folders are invisible in \
list_hosts); update_host changes an existing host and leaves every field you omit untouched (clear_password / \
clear_jump_host remove them explicitly); whoami tells you what this token may actually do — call it when a \
request is refused with 403. File transfer (sftp capability): sftp_list / sftp_download / sftp_upload handle \
remote text files (download is streamed up to a cap and returned as text; upload writes text content and never \
overwrites unless force=true) — use the ashell-cli sftp-get / sftp-put commands for binary or large files. \
Long-running commands (>120s): job_start runs them detached on the remote host with a log file in workdir \
(default ~/.ashell-jobs); follow with job_logs, check with job_status, stop with job_kill. The service keeps no \
job state — remember the job_id and always pass the same host and workdir. Note: tools/list only lists tools \
enabled by this token's capabilities.";

#[async_trait]
impl ServerHandler for AgentHandler {
    async fn handle_list_tools_request(
        &self,
        _params: Option<PaginatedRequestParams>,
        _context: &RequestContext,
        _runtime: Arc<dyn McpServer>,
    ) -> std::result::Result<ListToolsResult, RpcError> {
        Ok(ListToolsResult {
            tools: self.allowed_tools().await,
            cache_scope: ListToolsResultCacheScope::Private,
            result_type: "complete".to_string(),
            ttl_ms: 0,
            meta: None,
            next_cursor: None,
        })
    }

    /// SDK 的 custom 分支承接两类请求：
    /// 1. 旧协议客户端（带 `initialize` 握手、后续请求不带 `_meta`，覆盖 2024-11-05 ~ 2025-11-25）：
    ///    这里完整应答 `initialize` / `ping` / `tools/list` / `tools/call`，使只支持传统握手的
    ///    客户端（Claude Code、Cursor、默认 legacy 配置的客户端）开箱即用。
    /// 2. 其余非标准方法：返回带可行动提示的 -32601（含新协议 `_meta` 写法）。
    async fn handle_custom_request(
        &self,
        request: CustomRequest,
        _context: &RequestContext,
        _runtime: Arc<dyn McpServer>,
    ) -> std::result::Result<GenericResult, RpcError> {
        match request.method.as_str() {
            "initialize" => {
                let version = request
                    .params
                    .as_ref()
                    .and_then(|p| p.get("protocolVersion"))
                    .and_then(Value::as_str)
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or("2025-06-18");
                Ok(into_generic_result(&json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": {
                        "name": "ashell-agent",
                        "version": env!("CARGO_PKG_VERSION"),
                        "title": "AShell Agent",
                    },
                    "instructions": SERVER_INSTRUCTIONS,
                })))
            }
            "ping" => Ok(into_generic_result(&json!({}))),
            "tools/list" => {
                let tools = self.allowed_tools().await;
                Ok(into_generic_result(&json!({ "tools": tools })))
            }
            "tools/call" => {
                let mut map = request.params.unwrap_or_default();
                map.entry("_meta".to_string()).or_insert_with(|| {
                    json!({
                        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                        "io.modelcontextprotocol/clientCapabilities": {},
                    })
                });
                let params: CallToolRequestParams =
                    serde_json::from_value(Value::Object(map)).map_err(|e| {
                        RpcError::invalid_params()
                            .with_message(format!("invalid tools/call params: {e}"))
                    })?;
                let tool = AgentTools::try_from(params).map_err(RpcError::from)?;
                Ok(into_generic_result(&self.execute_tool(tool).await))
            }
            method => Err(RpcError::method_not_found().with_message(format!(
                "method '{method}' is not supported. Supported: legacy MCP handshake (initialize, ping, \
                 tools/list, tools/call) and 2026-07-28 stateless requests (include params._meta with \
                 io.modelcontextprotocol/protocolVersion = \"2026-07-28\" and \
                 io.modelcontextprotocol/clientCapabilities). Use server/discover for 2026-07-28 discovery."
            ))),
        }
    }

    async fn handle_call_tool_request(
        &self,
        params: CallToolRequestParams,
        _context: &RequestContext,
        _runtime: Arc<dyn McpServer>,
    ) -> std::result::Result<ServerResult, CallToolError> {
        let tool = AgentTools::try_from(params).map_err(CallToolError::new)?;
        Ok(self.execute_tool(tool).await.into())
    }
}

/// 启动 stdio MCP 服务端并阻塞直到客户端关闭连接
pub async fn serve(opts: Opts) -> anyhow::Result<()> {
    // 关闭空闲连接池：MCP 工具调用间隔不可控，复用半开连接会偶发
    // "connection closed before message completed"；每次调用新建连接的开销可忽略
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(200))
        .pool_max_idle_per_host(0)
        .build()?;

    let server_details = ServerDetails {
        server_info: Implementation {
            name: "ashell-agent".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            title: Some("AShell Agent".into()),
            description: Some(
                "Run commands on the hosts an AShell agent token is authorized to access.".into(),
            ),
            icons: vec![],
            website_url: Some("https://github.com/vcqr/ashell".into()),
        },
        capabilities: ServerCapabilities {
            tools: Some(ServerCapabilitiesTools {
                list_changed: Some(false),
            }),
            ..Default::default()
        },
        instructions: Some(SERVER_INSTRUCTIONS.into()),
        meta: None,
    };

    // SDK 的错误类型含 `Box<dyn Any + Send>`，不是 Sync，不能直接 `?` 进 anyhow
    let transport = StdioTransport::new(TransportOptions::default())
        .map_err(|e| anyhow::anyhow!("stdio transport: {e}"))?;
    let handler = AgentHandler { client, opts }.to_mcp_server_handler();
    let server = server_runtime::create_server(McpServerOptions {
        transport,
        handler,
        server_details,
        message_observer: None,
    });

    server
        .start()
        .await
        .map_err(|e| anyhow::anyhow!("mcp server: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造 tools/call 入参。2026-07-28 无状态协议要求每个请求在 `_meta` 里声明
    /// 协议版本与客户端能力，缺了会被 SDK 当成自定义请求；这里按需补上，
    /// 旧协议版本（不要求 `_meta`）保持原样
    fn call_params(name: &str, arguments: Value) -> CallToolRequestParams {
        let mut v = json!({ "name": name, "arguments": arguments });
        if serde_json::from_value::<CallToolRequestParams>(v.clone()).is_err() {
            v["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": {},
            });
        }
        serde_json::from_value(v).expect("valid tools/call params")
    }

    fn tool_json(name: &str) -> Value {
        let tool = AgentTools::tools()
            .into_iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("tool {name} is not registered"));
        serde_json::to_value(tool).expect("serializable tool")
    }

    fn required_fields(name: &str) -> Vec<String> {
        tool_json(name)["inputSchema"]["required"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 主机写操作的三个工具必须注册，且必填项与 CLI 子命令口径一致
    /// exec 可直接传 host（不要求 sid / 必填项只有 cmd），超时别名与未知字段拒绝生效
    #[test]
    fn exec_accepts_host_and_timeout_aliases_rejects_typos() {
        assert_eq!(required_fields("exec"), vec!["cmd".to_string()]);

        match AgentTools::try_from(call_params(
            "exec",
            json!({ "host": "web-1", "cmd": "uptime" }),
        ))
        .expect("exec by host")
        {
            AgentTools::Exec(t) => {
                assert_eq!(t.host.as_deref(), Some("web-1"));
                assert!(t.sid.is_none());
            }
            _ => panic!("expected exec"),
        }

        // 旧参数名 wait_ms 别名仍可用（exec 与 terminal_exec 同口径）
        match AgentTools::try_from(call_params(
            "terminal_exec",
            json!({ "sid": "t1", "cmd": "ls", "wait_ms": 5000 }),
        ))
        .expect("terminal_exec wait_ms alias")
        {
            AgentTools::TerminalExec(t) => assert_eq!(t.timeout_ms, Some(5000)),
            _ => panic!("expected terminal_exec"),
        }

        // 拼错参数名不能被静默忽略（否则会悄悄退回默认 30s 超时）
        assert!(AgentTools::try_from(call_params(
            "exec",
            json!({ "host": "web-1", "cmd": "ls", "timout_ms": 5000 }),
        ))
        .is_err());
    }

    #[test]
    fn tools_are_filtered_by_token_capabilities() {
        let global = json!({ "global": true, "scopes": null });
        for t in AgentTools::tools() {
            assert!(
                tool_allowed_for_whoami(&t.name, &global),
                "global sees {}",
                t.name
            );
        }

        // 只有 exec + 不开终端复用：只见 exec / job / 基础只读工具
        let exec_only = json!({
            "global": false,
            "scopes": { "caps": ["exec"], "allow_terminal": false }
        });
        assert!(tool_allowed_for_whoami("exec", &exec_only));
        assert!(tool_allowed_for_whoami("job_start", &exec_only));
        assert!(!tool_allowed_for_whoami("terminal_exec", &exec_only));
        assert!(!tool_allowed_for_whoami(
            "list_terminal_sessions",
            &exec_only
        ));
        assert!(!tool_allowed_for_whoami("sftp_upload", &exec_only));
        assert!(!tool_allowed_for_whoami("add_host", &exec_only));
        assert!(!tool_allowed_for_whoami("delete_host", &exec_only));
        assert!(tool_allowed_for_whoami("whoami", &exec_only));

        // 全开能力位 + 终端复用：全部 21 个工具可见
        let full = json!({
            "global": false,
            "scopes": {
                "caps": ["exec", "sftp", "host_write", "host_delete"],
                "allow_terminal": true
            }
        });
        for t in AgentTools::tools() {
            assert!(
                tool_allowed_for_whoami(&t.name, &full),
                "full caps sees {}",
                t.name
            );
        }
        assert_eq!(AgentTools::tools().len(), 21);
    }

    /// 2FA 参数：connect 只必填 host，kbd_answers 可选；exec 同样接受 kbd_answers
    #[test]
    fn kbd_answers_optional_on_connect_and_exec() {
        let c_req = required_fields("connect");
        assert_eq!(c_req, vec!["host".to_string()]);

        match AgentTools::try_from(call_params(
            "connect",
            json!({ "host": "mfa-host", "kbd_answers": ["123456"] }),
        ))
        .expect("connect with kbd_answers")
        {
            AgentTools::Connect(t) => {
                assert_eq!(t.kbd_answers.as_deref(), Some(&["123456".to_string()][..]));
            }
            _ => panic!("expected connect"),
        }

        match AgentTools::try_from(call_params(
            "exec",
            json!({ "host": "mfa-host", "cmd": "uptime", "kbd_answers": ["pw", "123456"] }),
        ))
        .expect("exec with kbd_answers")
        {
            AgentTools::Exec(t) => {
                assert_eq!(
                    t.kbd_answers,
                    Some(vec!["pw".to_string(), "123456".to_string()])
                );
            }
            _ => panic!("expected exec"),
        }
    }

    #[test]
    fn utf8_prefix_never_splits_multibyte_char() {
        let s = "ab中文cd";
        let bytes = s.as_bytes();
        assert_eq!(utf8_prefix(bytes, 100), s);
        assert_eq!(utf8_prefix(bytes, 2), "ab");
        // '中' 是 UTF-8 3 字节，位于字节下标 2..5（第 3/4/5 个字节）：
        // cap 为 2 / 3 / 4 时都在该字符中间或之前，应截到 'ab'；cap=5 刚好收完整 '中'
        for cap in [2, 3, 4] {
            assert_eq!(utf8_prefix(bytes, cap), "ab", "cap={cap}");
        }
        assert_eq!(utf8_prefix(bytes, 5), "ab中");
        assert_eq!(utf8_prefix(bytes, 0), "");
    }

    #[test]
    fn all_tool_definitions_are_registered() {
        for name in [
            "add_host",
            "delete_host",
            "restore_host",
            "list_groups",
            "whoami",
            "update_host",
            "sftp_list",
            "sftp_download",
            "sftp_upload",
            "job_start",
            "list_jobs",
            "job_status",
            "job_logs",
            "job_kill",
        ] {
            tool_json(name);
        }

        let add = required_fields("add_host");
        for field in ["name", "addr", "username"] {
            assert!(add.iter().any(|f| f == field), "add_host requires {field}");
        }
        // 密码等敏感项只能是可选参数
        assert!(!add.iter().any(|f| f == "password"));

        // 删除必须显式确认，避免模型误删
        let del = required_fields("delete_host");
        assert!(del.iter().any(|f| f == "host"));
        assert!(del.iter().any(|f| f == "confirm"));

        assert!(required_fields("restore_host").iter().any(|f| f == "id"));

        // 更新只要求定位主机，其余字段全部可选（未传即不变）
        let upd = required_fields("update_host");
        assert_eq!(upd, vec!["host".to_string()]);
        assert!(upd.iter().all(|f| f == "host"));

        // 只读工具没有必填项
        assert!(required_fields("list_groups").is_empty());
        assert!(required_fields("whoami").is_empty());
    }

    /// tools/call 的参数能落到工具结构上（字段名与 JSON Schema 一致）
    #[test]
    fn host_write_tool_arguments_deserialize() {
        match AgentTools::try_from(call_params(
            "add_host",
            json!({ "name": "web-1", "addr": "10.0.0.5", "username": "root", "port": 2222 }),
        ))
        .expect("add_host params")
        {
            AgentTools::AddHost(t) => {
                assert_eq!(t.name, "web-1");
                assert_eq!(t.addr, "10.0.0.5");
                assert_eq!(t.username, "root");
                assert_eq!(t.port, Some(2222));
                assert!(t.password.is_none());
            }
            _ => panic!("expected add_host"),
        }

        match AgentTools::try_from(call_params(
            "delete_host",
            json!({ "host": "web-1", "confirm": false }),
        ))
        .expect("delete_host params")
        {
            AgentTools::DeleteHost(t) => {
                assert_eq!(t.host, "web-1");
                assert!(!t.confirm);
            }
            _ => panic!("expected delete_host"),
        }

        match AgentTools::try_from(call_params("restore_host", json!({ "id": 7 })))
            .expect("restore_host params")
        {
            AgentTools::RestoreHost(t) => assert_eq!(t.id, 7),
            _ => panic!("expected restore_host"),
        }

        // 更新：未传的字段保持 None（= 不修改），清除开关是独立布尔
        match AgentTools::try_from(call_params(
            "update_host",
            json!({ "host": "web-1", "port": 2222, "clear_jump_host": true }),
        ))
        .expect("update_host params")
        {
            AgentTools::UpdateHost(t) => {
                assert_eq!(t.host, "web-1");
                assert_eq!(t.port, Some(2222));
                assert_eq!(t.clear_jump_host, Some(true));
                assert!(t.name.is_none() && t.addr.is_none() && t.password.is_none());
                assert!(t.clear_password.is_none());
            }
            _ => panic!("expected update_host"),
        }

        assert!(matches!(
            AgentTools::try_from(call_params("list_groups", json!({}))).expect("list_groups"),
            AgentTools::ListGroups(_)
        ));
        assert!(matches!(
            AgentTools::try_from(call_params("whoami", json!({}))).expect("whoami"),
            AgentTools::Whoami(_)
        ));
    }
}
