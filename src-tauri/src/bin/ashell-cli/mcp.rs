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

tool_box!(
    AgentTools,
    [
        ListHosts,
        Connect,
        Exec,
        Disconnect,
        ListSessions,
        ListTerminalSessions,
        TerminalExec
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
             allow_dangerous=true after the user explicitly agrees."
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
