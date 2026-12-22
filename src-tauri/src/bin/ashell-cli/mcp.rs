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

use super::{call, resolve_host, Opts};

const DEFAULT_EXEC_TIMEOUT_MS: u64 = 30_000;
const MAX_EXEC_TIMEOUT_MS: u64 = 120_000;

// ── 工具定义（字段上的文档注释会进入 JSON Schema 的 description）──

#[mcp_tool(
    name = "list_hosts",
    description = "List the hosts this token is authorized to access. Returns id, name, address, port, protocol, username and folder for each host."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
pub struct ListHosts {}

#[mcp_tool(
    name = "connect",
    description = "Open a session to a host and return a session id (sid) for exec. Reuses an existing live session for the same host when there is one (the connection is probed first and a dead one is rebuilt), so calling connect on every turn does not re-handshake SSH; set fresh=true to force a brand-new session. The host must be in the token's scope, and its SSH host key must already be trusted in AShell (first-time connections are rejected, never auto-trusted)."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
pub struct Connect {
    /// Host id (number) or exact host name.
    host: String,
    /// Force a brand-new session instead of reusing an existing one for this host. Default: false.
    fresh: Option<bool>,
}

#[mcp_tool(
    name = "exec",
    description = "Run one command on a session opened with connect and wait for it to finish. Returns the exit code, stdout and stderr. The shell is NOT stateful: cd/export/set do not persist across calls, so use absolute paths or `cd /dir && cmd`. Never run interactive or full-screen commands (vim, top, less, tail -f, mysql): they wait for input you cannot provide. timeout_ms is a hard cap (default 30000, max 120000); timed_out means the command may still be running on the host — do not re-run it blindly."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
pub struct Exec {
    /// Session id returned by connect.
    sid: String,
    /// Command to run on the remote host.
    cmd: String,
    /// Hard cap in milliseconds for waiting on the command (default 30000, max 120000).
    timeout_ms: Option<u64>,
    /// Bypass the dangerous-command guard. Only honored with the global access token; a scoped agent token is never granted this (its own allow_dangerous setting decides). Default: false. Pass true ONLY after the user explicitly approves this specific command in the conversation; otherwise keep false and explain the block (and the risk) to the user.
    allow_dangerous: Option<bool>,
}

#[mcp_tool(
    name = "disconnect",
    description = "Close a session opened with connect."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
pub struct Disconnect {
    /// Session id returned by connect.
    sid: String,
}

#[mcp_tool(
    name = "list_sessions",
    description = "List the sessions currently open for this token (sid, host, idle seconds). Sessions idle for 30 minutes are closed automatically."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
pub struct ListSessions {}

#[mcp_tool(
    name = "list_terminal_sessions",
    description = "List the terminals the user currently has open in AShell that this token may reuse (sid, kind ssh/telnet/serial/local, host, completion signal). The global access token sees every open terminal, including local shells on the machine running AShell; an agent token sees terminals of hosts inside its scope only when the token was created with allow_terminal enabled, never local ones. Prefer connect + exec for ordinary command execution; use a terminal only when you need the user's live shell (state it is already in, sudo already done)."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
pub struct ListTerminalSessions {}

#[mcp_tool(
    name = "terminal_exec",
    description = "Inject a command into a terminal the user has open (sid from list_terminal_sessions) and collect its output. The command is typed into the user's visible terminal: that shell is stateful (cd / export / sudo -s persist between calls and change what the user sees next) and has a TTY. The user is watching this screen — never send passwords, confirmations or full-screen/interactive programs (vim, top, less, tail -f). On terminals with completion=none the exit code is null: judge success from the output. wait_ms is a hard cap (default 30000, max 120000); timed_out or quiesced means the command may still be running — do not re-send it blindly."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
pub struct TerminalExec {
    /// Terminal session id returned by list_terminal_sessions.
    sid: String,
    /// Command to inject into the terminal. Multi-line commands are allowed; the trailing newline is added automatically.
    cmd: String,
    /// Hard cap in milliseconds for waiting on output (default 30000, max 120000).
    wait_ms: Option<u64>,
    /// Bypass the dangerous-command guard. Only honored with the global access token; a scoped agent token is never granted this. Default: false. Pass true ONLY after the user explicitly approves this specific command in the conversation; otherwise keep false and explain the block (and the risk) to the user.
    allow_dangerous: Option<bool>,
}

#[mcp_tool(
    name = "add_host",
    description = "Register a new SSH host in AShell. Requires the host_write capability (or the global access token); an agent token may only create hosts inside the folders it is authorized for (the root folder is never writable by an agent token). The password is stored encrypted by AShell and is never returned — never echo it back to the user. Only SSH hosts can be created. The new host's SSH host key is NOT trusted automatically: the user must trust the fingerprint in AShell before the first connect."
)]
#[derive(Debug, ::serde::Deserialize, ::serde::Serialize, JsonSchema)]
pub struct AddHost {
    /// Display name of the host.
    name: String,
    /// Hostname or IP address.
    addr: String,
    /// Login user name.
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
pub struct RestoreHost {
    /// Id of the soft-deleted host.
    id: i64,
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
        RestoreHost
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

    async fn connect(&self, host: &str, fresh: bool) -> CallToolResult {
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

        match call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            "/api/agent/sessions",
            Some(json!({ "host_id": host_id, "reuse": !fresh })),
        )
        .await
        {
            Ok(v) => ok_text(pretty(&v)),
            Err(e) => err_text(format!("{e:#}")),
        }
    }

    async fn exec(
        &self,
        sid: &str,
        cmd: &str,
        timeout_ms: Option<u64>,
        allow_dangerous: Option<bool>,
    ) -> CallToolResult {
        let timeout = timeout_ms
            .unwrap_or(DEFAULT_EXEC_TIMEOUT_MS)
            .clamp(1, MAX_EXEC_TIMEOUT_MS);

        match call(
            &self.client,
            &self.opts,
            reqwest::Method::POST,
            &format!("/api/agent/sessions/{sid}/exec"),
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
}

#[async_trait]
impl ServerHandler for AgentHandler {
    async fn handle_list_tools_request(
        &self,
        _params: Option<PaginatedRequestParams>,
        _context: &RequestContext,
        _runtime: Arc<dyn McpServer>,
    ) -> std::result::Result<ListToolsResult, RpcError> {
        Ok(ListToolsResult {
            tools: AgentTools::tools(),
            cache_scope: ListToolsResultCacheScope::Private,
            result_type: "complete".to_string(),
            ttl_ms: 0,
            meta: None,
            next_cursor: None,
        })
    }

    async fn handle_call_tool_request(
        &self,
        params: CallToolRequestParams,
        _context: &RequestContext,
        _runtime: Arc<dyn McpServer>,
    ) -> std::result::Result<ServerResult, CallToolError> {
        let tool = AgentTools::try_from(params).map_err(CallToolError::new)?;

        let result = match tool {
            AgentTools::ListHosts(_) => self.list_hosts().await,
            AgentTools::Connect(t) => self.connect(&t.host, t.fresh.unwrap_or(false)).await,
            AgentTools::Exec(t) => {
                self.exec(&t.sid, &t.cmd, t.timeout_ms, t.allow_dangerous)
                    .await
            }
            AgentTools::Disconnect(t) => self.disconnect(&t.sid).await,
            AgentTools::ListSessions(_) => self.list_sessions().await,
            AgentTools::ListTerminalSessions(_) => self.list_terminal_sessions().await,
            AgentTools::TerminalExec(t) => {
                self.terminal_exec(&t.sid, &t.cmd, t.wait_ms, t.allow_dangerous)
                    .await
            }
            AgentTools::AddHost(t) => self.add_host(&t).await,
            AgentTools::DeleteHost(t) => self.delete_host(&t.host, t.confirm).await,
            AgentTools::RestoreHost(t) => self.restore_host(t.id).await,
        };

        Ok(result.into())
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
        instructions: Some(
            "Workflow: list_hosts → connect (returns a sid) → exec(sid, cmd) → disconnect when \
             done. connect reuses a live session for the same host (probed first, rebuilt if \
             dead), so calling it on every turn is fine; pass fresh=true only when you really \
             need a new connection. Only hosts inside the token's scope are visible; everything \
             else fails with a forbidden error. exec runs one command per call in a fresh exec \
             channel: the shell is not stateful, and there is no TTY (sudo needs -n or \
             NOPASSWD). To reuse a terminal the user has open instead, call \
             list_terminal_sessions and then terminal_exec(sid, cmd): that shell is stateful \
             and visible to the user, so never send passwords or interactive/full-screen \
             programs to it. Terminal reuse is opt-in for agent tokens (allow_terminal when \
             the token is created) and always available to the global access token. Dangerous \
             commands (rm -rf, shutdown/reboot, raw block-device writes, …) are blocked unless \
             the token explicitly allows them (with the global access token, per call via \
             allow_dangerous=true), and every command is audited. When a command is blocked, \
             explain the reason and the risk to the user and ask for approval; only pass \
             allow_dangerous=true after the user explicitly agrees. Host management is \
             separate and opt-in: add_host needs the host_write capability, delete_host and \
             restore_host need host_delete, and an agent token may only touch hosts inside the \
             folders it is authorized for (the root folder is never writable by an agent \
             token). Deletion is a soft delete — the host disappears from list_hosts but its \
             credentials are kept and restore_host(id) brings it back — so call delete_host \
             with confirm=true only after the user explicitly approves deleting that specific \
             host, and never echo a password you passed to add_host back to the user."
                .into(),
        ),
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
    #[test]
    fn host_write_tools_are_registered() {
        for name in ["add_host", "delete_host", "restore_host"] {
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
    }
}
