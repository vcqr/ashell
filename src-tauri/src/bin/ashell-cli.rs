//! AShell CLI —— Agent 授权接口的命令行客户端 + MCP 服务端。
//!
//! 只调用 `/api/agent/*`：能做什么完全由令牌的作用域决定，CLI 本身没有任何
//! 额外权限。典型用法：
//!
//! ```text
//! ashell-cli hosts
//! ashell-cli exec 12 -- uptime
//! ashell-cli exec prod-web --json -- 'cd /srv && git pull'
//! ashell-cli sessions
//! ashell-cli disconnect <sid>
//! ashell-cli mcp                      # stdio MCP 服务端，供 AI Agent 客户端拉起
//! ```
//!
//! 令牌优先级：`--token` > `ASHELL_TOKEN` > `~/.ashell/cli-token`。
//! 服务地址优先级：`--server` > `ASHELL_SERVER` > `http://127.0.0.1:8090`。

#[path = "ashell-cli/mcp.rs"]
mod mcp;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};
use serde_json::{json, Value};

const DEFAULT_SERVER: &str = "http://127.0.0.1:8090";
const DEFAULT_TIMEOUT_SECS: u64 = 30;
const MAX_TIMEOUT_SECS: u64 = 120;

#[derive(Parser, Debug)]
#[command(
    name = "ashell-cli",
    version,
    about = "AShell Agent 授权接口的命令行客户端",
    long_about = None
)]
struct Cli {
    /// 服务地址（默认读 ASHELL_SERVER，再默认 http://127.0.0.1:8090）
    #[arg(long, global = true, env = "ASHELL_SERVER")]
    server: Option<String>,

    /// Agent 令牌（默认读 ASHELL_TOKEN，再默认 ~/.ashell/cli-token）
    #[arg(long, global = true, env = "ASHELL_TOKEN")]
    token: Option<String>,

    /// 输出 JSON
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// 列出令牌授权范围内的主机
    Hosts,

    /// 执行一条命令（默认复用该主机会话并保留，退出码透传远端）
    Exec {
        /// 主机 id 或名称
        host: String,

        /// 执行超时秒数（1-120）
        #[arg(
            long,
            default_value_t = DEFAULT_TIMEOUT_SECS,
            value_parser = clap::value_parser!(u64).range(1..=MAX_TIMEOUT_SECS)
        )]
        timeout: u64,

        /// 强制新建会话（默认复用该主机上已有的会话）
        #[arg(long)]
        fresh: bool,

        /// 执行完立即断开会话（默认保留，供后续命令复用连接）
        #[arg(long)]
        close: bool,

        /// 要在远端执行的命令（写在 `--` 之后，原样传递）
        #[arg(last = true, required = true, num_args = 1..)]
        cmd: Vec<String>,
    },

    /// 列出本令牌名下的会话
    Sessions,

    /// 断开会话
    Disconnect {
        /// 会话 id
        sid: String,
    },

    /// 以 stdio 方式启动 MCP 服务端（由 AI Agent 客户端拉起，协议走标准输入输出）
    Mcp,
}

/// 运行期配置：解析后的服务地址与令牌
#[derive(Debug, Clone)]
pub struct Opts {
    pub server: String,
    pub token: String,
    pub json: bool,
}

fn main() {
    // clap 解析失败时自带用法提示并以 2 退出
    let cli = Cli::parse();

    let opts = match build_opts(&cli) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("ashell-cli: {e:#}");
            std::process::exit(2);
        }
    };

    // MCP 服务端要同时处理 stdio 读写与 HTTP 请求，用多线程运行时
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("ashell-cli: build runtime: {e}");
            std::process::exit(1);
        }
    };

    let code = match rt.block_on(run(&opts, cli.command)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("ashell-cli: {e:#}");
            1
        }
    };
    std::process::exit(code);
}

fn build_opts(cli: &Cli) -> Result<Opts> {
    let server = cli
        .server
        .clone()
        .unwrap_or_else(|| DEFAULT_SERVER.to_string());
    let token = cli.token.clone().or_else(read_token_file).ok_or_else(|| {
        anyhow!("no agent token: pass --token, set ASHELL_TOKEN, or write ~/.ashell/cli-token")
    })?;
    Ok(Opts {
        server: server.trim_end_matches('/').to_string(),
        token: token.trim().to_string(),
        json: cli.json,
    })
}

fn read_token_file() -> Option<String> {
    let path: PathBuf = dirs::home_dir()?.join(".ashell").join("cli-token");
    let content = std::fs::read_to_string(path).ok()?;
    let t = content.trim().to_string();
    (!t.is_empty()).then_some(t)
}

async fn run(opts: &Opts, command: Command) -> Result<i32> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(
            DEFAULT_TIMEOUT_SECS + MAX_TIMEOUT_SECS + 30,
        ))
        .build()?;

    match command {
        Command::Hosts => {
            let data = call(
                &client,
                opts,
                reqwest::Method::GET,
                "/api/agent/hosts",
                None,
            )
            .await?;
            print_hosts(&data, opts.json);
            Ok(0)
        }
        Command::Sessions => {
            let data = call(
                &client,
                opts,
                reqwest::Method::GET,
                "/api/agent/sessions",
                None,
            )
            .await?;
            print_sessions(&data, opts.json);
            Ok(0)
        }
        Command::Disconnect { sid } => {
            call(
                &client,
                opts,
                reqwest::Method::DELETE,
                &format!("/api/agent/sessions/{sid}"),
                None,
            )
            .await?;
            if opts.json {
                println!("{}", json!({ "disconnected": sid }));
            } else {
                println!("disconnected {sid}");
            }
            Ok(0)
        }
        Command::Exec {
            host,
            timeout,
            fresh,
            close,
            cmd,
        } => {
            let cmd = cmd.join(" ");
            if cmd.trim().is_empty() {
                bail!("exec needs a command, e.g. `ashell-cli exec 1 -- uptime`");
            }
            exec(&client, opts, &host, &cmd, timeout, fresh, close).await
        }
        Command::Mcp => {
            mcp::serve(opts.clone()).await?;
            Ok(0)
        }
    }
}

async fn exec(
    client: &reqwest::Client,
    opts: &Opts,
    target: &str,
    cmd: &str,
    timeout_secs: u64,
    fresh: bool,
    close: bool,
) -> Result<i32> {
    let hosts = call(client, opts, reqwest::Method::GET, "/api/agent/hosts", None).await?;
    let host = resolve_host(&hosts, target)?;

    // 默认复用该主机上已有的会话（服务端复用前会探活，连接已断就重建），
    // 多轮命令因此不必每次重新 SSH 握手
    let created = call(
        client,
        opts,
        reqwest::Method::POST,
        "/api/agent/sessions",
        Some(json!({ "host_id": host, "reuse": !fresh })),
    )
    .await
    .context("connect")?;
    let sid = created
        .get("sid")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("connect response has no sid"))?
        .to_string();
    let reused = created
        .get("reused")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let result = call(
        client,
        opts,
        reqwest::Method::POST,
        &format!("/api/agent/sessions/{sid}/exec"),
        Some(json!({ "cmd": cmd, "timeout_ms": timeout_secs * 1000 })),
    )
    .await;

    // 默认保留会话供后续命令复用（服务端 30 分钟空闲自动回收）；
    // --close 才是即用即断。无论执行成败，--close 都要断开
    if close {
        if let Err(e) = call(
            client,
            opts,
            reqwest::Method::DELETE,
            &format!("/api/agent/sessions/{sid}"),
            None,
        )
        .await
        {
            eprintln!("ashell-cli: warning: disconnect {sid} failed: {e:#}");
        }
    }

    let data = result.context("exec")?;
    let stdout = data.get("stdout").and_then(Value::as_str).unwrap_or("");
    let stderr = data.get("stderr").and_then(Value::as_str).unwrap_or("");
    let timed_out = data
        .get("timed_out")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let exit_status = data.get("exit_status").and_then(Value::as_i64);

    if opts.json {
        let mut out = data.clone();
        if let Some(obj) = out.as_object_mut() {
            obj.insert("sid".into(), json!(sid));
            obj.insert("reused".into(), json!(reused));
            obj.insert("kept_alive".into(), json!(!close));
        }
        println!("{out}");
    } else {
        if !stdout.is_empty() {
            print!("{stdout}");
            if !stdout.ends_with('\n') {
                println!();
            }
        }
        if !stderr.is_empty() {
            eprint!("{stderr}");
            if !stderr.ends_with('\n') {
                eprintln!();
            }
        }
        if timed_out {
            eprintln!(
                "ashell-cli: timed out after {timeout_secs}s; the command may still be running on the host"
            );
        }
    }

    // 退出码透传远端退出码；超时用 124（与 GNU timeout 一致）；无退出码按失败处理
    Ok(match exit_status {
        Some(code) => code as i32,
        None if timed_out => 124,
        None => 1,
    })
}

/// 主机可按 id 或名称指定；名称重复时报错而不是随便挑一台
pub fn resolve_host(hosts: &Value, target: &str) -> Result<i64> {
    let list = hosts
        .as_array()
        .ok_or_else(|| anyhow!("unexpected hosts response"))?;

    if let Ok(id) = target.parse::<i64>() {
        let hit = list
            .iter()
            .find(|h| h.get("id").and_then(Value::as_i64) == Some(id));
        return hit
            .and_then(|h| h.get("id").and_then(Value::as_i64))
            .ok_or_else(|| anyhow!("host {id} is not in this token's scope"));
    }

    let matches: Vec<&Value> = list
        .iter()
        .filter(|h| h.get("name").and_then(Value::as_str) == Some(target))
        .collect();
    match matches.as_slice() {
        [one] => one
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| anyhow!("host {target} has no id")),
        [] => bail!("host {target:?} is not in this token's scope"),
        many => bail!(
            "{} hosts are named {target:?}; use the host id instead",
            many.len()
        ),
    }
}

/// 调用 Agent 接口并解包 `ApiResponse.data`；非 2xx 一律转成带后端文案的错误
pub async fn call(
    client: &reqwest::Client,
    opts: &Opts,
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value> {
    let url = format!("{}{path}", opts.server);
    let mut req = client
        .request(method.clone(), &url)
        .header("Authorization", format!("Bearer {}", opts.token));
    if let Some(b) = body {
        req = req.json(&b);
    }

    let resp = req
        .send()
        .await
        .with_context(|| format!("{method} {url}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);

    if !status.is_success() {
        let msg = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or(text.as_str());
        if status == reqwest::StatusCode::UNAUTHORIZED {
            bail!("{method} {path}: unauthorized — token invalid, expired or revoked");
        }
        bail!("{method} {path} failed ({}): {msg}", status.as_u16());
    }

    Ok(value.get("data").cloned().unwrap_or(Value::Null))
}

fn print_hosts(data: &Value, as_json: bool) {
    if as_json {
        println!("{data}");
        return;
    }
    let Some(list) = data.as_array() else {
        println!("(no data)");
        return;
    };
    if list.is_empty() {
        println!("(no hosts in this token's scope)");
        return;
    }
    for h in list {
        let id = h.get("id").and_then(Value::as_i64).unwrap_or(0);
        let name = h.get("name").and_then(Value::as_str).unwrap_or("-");
        let user = h.get("username").and_then(Value::as_str).unwrap_or("-");
        let addr = h.get("addr").and_then(Value::as_str).unwrap_or("-");
        let port = h.get("port").and_then(Value::as_str).unwrap_or("22");
        let proto = h.get("protocol").and_then(Value::as_str).unwrap_or("ssh");
        let group = h.get("group_name").and_then(Value::as_str).unwrap_or("-");
        println!("{id:<6} {name:<24} {user}@{addr}:{port}  [{proto}]  {group}");
    }
}

fn print_sessions(data: &Value, as_json: bool) {
    if as_json {
        println!("{data}");
        return;
    }
    let Some(list) = data.as_array() else {
        println!("(no data)");
        return;
    };
    if list.is_empty() {
        println!("(no sessions)");
        return;
    }
    for s in list {
        let sid = s.get("sid").and_then(Value::as_str).unwrap_or("-");
        let host = s.get("host_name").and_then(Value::as_str).unwrap_or("-");
        let idle = s.get("idle_secs").and_then(Value::as_u64).unwrap_or(0);
        println!("{sid}  {host:<24} idle {idle}s");
    }
}
