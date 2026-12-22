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
//! ashell-cli terminal-sessions            # 用户在 UI 里打开的终端
//! ashell-cli terminal-exec <sid> -- uptime
//! ashell-cli add-host --name web-1 --addr 10.0.0.5 --user root --gid 3
//! ashell-cli delete-host 12 --yes         # 软删除，可恢复
//! ashell-cli restore-host 12
//! ashell-cli mcp                         # stdio MCP 服务端，供 AI Agent 客户端拉起
//! ```
//!
//! 凭据：`--token`（Agent 令牌）或 `--global-token`（全局访问令牌，范围全开），
//! 也可用环境变量 `ASHELL_TOKEN` / `ASHELL_GLOBAL_TOKEN`。命令行显式传入的值优先于
//! 环境变量；Agent 令牌最后还会回退到 `~/.ashell/cli-token`。全局令牌**只认参数**，
//! 不会去读本机的令牌文件。
//! 服务地址优先级：`--server` > `ASHELL_SERVER` > `http://127.0.0.1:8090`。

#[path = "ashell-cli/mcp.rs"]
mod mcp;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use ashell_lib::server::{self, ServerOptions};
use clap::{CommandFactory, Parser, Subcommand};
use clap_complete::{generate, Shell};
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

    /// Agent 令牌（环境变量 ASHELL_TOKEN；再默认 ~/.ashell/cli-token）
    #[arg(long, global = true)]
    token: Option<String>,

    /// 全局访问令牌（范围全开，只认参数不读文件；与 --token 互斥）。环境变量
    /// ASHELL_GLOBAL_TOKEN。值从「设置 → Agent 集成 → 全局令牌」查看
    #[arg(long, global = true, conflicts_with = "token")]
    global_token: Option<String>,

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

    /// 新增主机（需 host_write 能力位或全局令牌；Agent 令牌只能落在授权目录内）
    AddHost {
        /// 主机名称
        #[arg(long)]
        name: String,

        /// 地址（域名或 IP）
        #[arg(long)]
        addr: String,

        /// 登录用户名
        #[arg(long, visible_alias = "username")]
        user: String,

        /// 端口（默认 22）
        #[arg(
            long,
            default_value_t = 22,
            value_parser = clap::value_parser!(u16).range(1..=65535)
        )]
        port: u16,

        /// 登录密码（明文入参，服务端加密存储；会进 shell 历史与进程列表，慎用）
        #[arg(long)]
        password: Option<String>,

        /// 私钥文件路径（服务端建连时读取文件内容）
        #[arg(long)]
        private_key_path: Option<String>,

        /// 目标目录 id（默认 0 = 根目录，仅全局令牌可写）
        #[arg(long, default_value_t = 0)]
        gid: i64,

        /// 备注
        #[arg(long)]
        desc: Option<String>,

        /// 跳板机主机 id（必须在令牌范围内）
        #[arg(long)]
        jump_host_id: Option<i64>,
    },

    /// 软删除主机（需 host_delete 能力位或全局令牌；必须加 --yes 才执行）
    DeleteHost {
        /// 主机 id 或名称
        host: String,

        /// 确认删除；不加时只回显目标并以退出码 2 结束
        #[arg(long)]
        yes: bool,
    },

    /// 恢复被软删除的主机（需 host_delete 能力位或全局令牌）
    RestoreHost {
        /// 主机 id（软删主机不在列表里，只能按 id 指定）
        id: i64,
    },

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

        /// 放行危险命令护栏（仅全局访问令牌生效；Agent 令牌以令牌自身的开关为准）
        #[arg(long)]
        allow_dangerous: bool,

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

    /// 列出可复用的已激活终端会话（用户在 UI 里打开的终端；本地终端仅全局令牌可见）
    TerminalSessions,

    /// 往已激活的终端会话注入命令（复用用户屏幕上的 shell：有状态、有 TTY）
    TerminalExec {
        /// 终端会话 id（见 terminal-sessions）
        sid: String,

        /// 等待输出的硬上限秒数（1-120）
        #[arg(
            long,
            default_value_t = DEFAULT_TIMEOUT_SECS,
            value_parser = clap::value_parser!(u64).range(1..=MAX_TIMEOUT_SECS)
        )]
        timeout: u64,

        /// 放行危险命令护栏（仅全局访问令牌生效；Agent 令牌以令牌自身的开关为准）
        #[arg(long)]
        allow_dangerous: bool,

        /// 要注入的命令（写在 `--` 之后，原样传递）
        #[arg(last = true, required = true, num_args = 1..)]
        cmd: Vec<String>,
    },

    /// 查看 Agent 操作审计（主人视角数据：仅全局访问令牌可用，Agent 令牌无权读取）
    Audit {
        /// 只看某个令牌（agent_tokens.id）
        #[arg(long)]
        token_id: Option<i64>,

        /// 只看某台主机（hosts.id）
        #[arg(long)]
        host_id: Option<i64>,

        /// 返回条数（1-1000；--follow 模式为首屏与每轮轮询条数）
        #[arg(
            long,
            default_value_t = 50,
            value_parser = clap::value_parser!(i64).range(1..=1000)
        )]
        limit: i64,

        /// 持续轮询新记录（类似 tail -f，Ctrl-C 退出）
        #[arg(short = 'f', long)]
        follow: bool,
    },

    /// 以 stdio 方式启动 MCP 服务端（由 AI Agent 客户端拉起，协议走标准输入输出）
    Mcp,

    /// 以 headless 方式启动本机 AShell 服务（等价 ashell-server：固定端口 + 持久化令牌，
    /// 无需桌面端）。数据目录与桌面版相同（~/.ashell），勿与桌面端同时运行
    Serve {
        /// 监听主机 / IP（默认 127.0.0.1；IPv6 字面量自动加方括号）。
        /// 与 --bind 同时给出时以 --bind 为准
        #[arg(long)]
        host: Option<String>,

        /// 监听端口（默认 8090）
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=65535))]
        port: Option<u16>,

        /// 完整监听地址 host:port 或 [IPv6]:port（环境变量 ASHELL_BIND；优先于 --host/--port）
        #[arg(long, env = "ASHELL_BIND")]
        bind: Option<String>,

        /// 服务端访问令牌（即 ashell-server 的 --token；环境变量 ASHELL_WEB_TOKEN；
        /// 缺省读 ~/.ashell/web-token，无则生成并打印）。区别于客户端的 --token（Agent 令牌）
        #[arg(long, env = "ASHELL_WEB_TOKEN")]
        web_token: Option<String>,

        /// 跳过 OS 钥匙串，强制使用 ~/.ashell/secret.key 文件密钥（无头环境推荐）
        #[arg(long)]
        force_key_file: bool,

        /// 前端 dist 目录（可选；托管后浏览器可直接打开 Web 版）
        #[arg(long)]
        dist: Option<PathBuf>,
    },

    /// 输出 shell 补全脚本（重定向到对应补全目录，安装方法见 README）
    Completions {
        /// 目标 shell
        #[arg(value_parser = ["bash", "zsh", "fish", "powershell", "elvish"])]
        shell: String,
    },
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

    // 补全脚本是纯本地生成：不需要令牌与服务地址，也不需要异步运行时
    if let Command::Completions { shell } = &cli.command {
        let mut cmd = Cli::command();
        generate(
            parse_shell(shell),
            &mut cmd,
            "ashell-cli",
            &mut std::io::stdout(),
        );
        return;
    }

    // serve：headless 拉起本机服务，不走客户端令牌解析，直接进 server 入口
    if let Command::Serve {
        bind,
        host,
        port,
        web_token,
        force_key_file,
        dist,
    } = &cli.command
    {
        init_serve_logging();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to build tokio runtime");
        let mut opts = ServerOptions::default();
        if let Some(b) = bind {
            opts.bind = b.clone();
        } else {
            opts.bind = server::compose_bind(host.as_deref(), *port);
        }
        opts.token = web_token.clone();
        opts.dist = dist.clone();
        opts.force_key_file = *force_key_file;
        if let Err(e) = rt.block_on(server::run(opts)) {
            eprintln!("ashell-cli: serve: fatal: {e:#}");
            std::process::exit(1);
        }
        return;
    }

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

/// serve 的日志初始化：与 ashell-server 相同（tracing 事件 + log 宏，均读 RUST_LOG）
fn init_serve_logging() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_ansi(false)
        .init();
    env_logger::Builder::from_env(env_logger::Env::default().filter_or("RUST_LOG", "info"))
        .write_style(env_logger::WriteStyle::Never)
        .init();
}

fn build_opts(cli: &Cli) -> Result<Opts> {
    let server = cli
        .server
        .clone()
        .unwrap_or_else(|| DEFAULT_SERVER.to_string());
    // 命令行显式传入 > 环境变量 > ~/.ashell/cli-token。环境变量手工读取而不交给
    // clap：clap 把 env 来源的值也算「已传入」，会让 --global-token 与环境里的
    // ASHELL_TOKEN 误报互斥
    let token = cli
        .global_token
        .clone()
        .or_else(|| cli.token.clone())
        .or_else(|| env_token("ASHELL_GLOBAL_TOKEN"))
        .or_else(|| env_token("ASHELL_TOKEN"))
        .or_else(read_token_file)
        .ok_or_else(|| {
            anyhow!(
                "no token: pass --token / --global-token, set ASHELL_TOKEN, \
                 or write ~/.ashell/cli-token"
            )
        })?;
    Ok(Opts {
        server: server.trim_end_matches('/').to_string(),
        token: token.trim().to_string(),
        json: cli.json,
    })
}

/// 环境变量形式的令牌；未设置或为空视为没有
fn env_token(name: &str) -> Option<String> {
    let t = std::env::var(name).ok()?;
    (!t.trim().is_empty()).then_some(t)
}

/// `completions` 的 shell 参数 → clap_complete 生成器；取值已被 value_parser 限定
fn parse_shell(shell: &str) -> Shell {
    match shell {
        "zsh" => Shell::Zsh,
        "fish" => Shell::Fish,
        "powershell" => Shell::PowerShell,
        "elvish" => Shell::Elvish,
        _ => Shell::Bash,
    }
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
        Command::AddHost {
            name,
            addr,
            user,
            port,
            password,
            private_key_path,
            gid,
            desc,
            jump_host_id,
        } => {
            let mut body = json!({
                "name": name,
                "addr": addr,
                "username": user,
                "port": port.to_string(),
                "gid": gid,
            });
            if let Some(obj) = body.as_object_mut() {
                if let Some(v) = password {
                    obj.insert("password".into(), json!(v));
                }
                if let Some(v) = private_key_path {
                    obj.insert("private_key_path".into(), json!(v));
                }
                if let Some(v) = desc {
                    obj.insert("desc".into(), json!(v));
                }
                if let Some(v) = jump_host_id {
                    obj.insert("jump_host_id".into(), json!(v));
                }
            }
            let data = call(
                &client,
                opts,
                reqwest::Method::POST,
                "/api/agent/hosts",
                Some(body),
            )
            .await
            .context("add host")?;
            print_host(&data, opts.json);
            Ok(0)
        }
        Command::DeleteHost { host, yes } => {
            // 先按 id / 名称解析出目标，确认环节要能回显「将要删的是哪一台」
            let hosts = call(
                &client,
                opts,
                reqwest::Method::GET,
                "/api/agent/hosts",
                None,
            )
            .await?;
            let id = resolve_host(&hosts, &host)?;
            let target = hosts
                .as_array()
                .and_then(|list| {
                    list.iter()
                        .find(|h| h.get("id").and_then(Value::as_i64) == Some(id))
                })
                .cloned()
                .unwrap_or(Value::Null);

            if !yes {
                eprintln!("ashell-cli: refusing to delete without --yes; the target is:");
                print_host(&target, opts.json);
                return Ok(2);
            }

            let data = call(
                &client,
                opts,
                reqwest::Method::DELETE,
                &format!("/api/agent/hosts/{id}"),
                None,
            )
            .await
            .context("delete host")?;
            if opts.json {
                println!("{data}");
            } else {
                let name = data.get("name").and_then(Value::as_str).unwrap_or("-");
                println!("deleted host {id} ({name}); restore with `ashell-cli restore-host {id}`");
            }
            Ok(0)
        }
        Command::RestoreHost { id } => {
            let data = call(
                &client,
                opts,
                reqwest::Method::POST,
                &format!("/api/agent/hosts/{id}/restore"),
                None,
            )
            .await
            .context("restore host")?;
            print_host(&data, opts.json);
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
            allow_dangerous,
            cmd,
        } => {
            let cmd = cmd.join(" ");
            if cmd.trim().is_empty() {
                bail!("exec needs a command, e.g. `ashell-cli exec 1 -- uptime`");
            }
            exec(
                &client,
                opts,
                &host,
                &cmd,
                timeout,
                fresh,
                close,
                allow_dangerous,
            )
            .await
        }
        Command::TerminalSessions => {
            let data = call(
                &client,
                opts,
                reqwest::Method::GET,
                "/api/agent/terminal-sessions",
                None,
            )
            .await?;
            print_terminal_sessions(&data, opts.json);
            Ok(0)
        }
        Command::TerminalExec {
            sid,
            timeout,
            allow_dangerous,
            cmd,
        } => {
            let cmd = cmd.join(" ");
            if cmd.trim().is_empty() {
                bail!("terminal-exec needs a command, e.g. `ashell-cli terminal-exec <sid> -- uptime`");
            }
            terminal_exec(&client, opts, &sid, &cmd, timeout, allow_dangerous).await
        }
        Command::Audit {
            token_id,
            host_id,
            limit,
            follow,
        } => {
            // 审计挂在 api 路由器（全局令牌门禁），是 CLI 唯一的非 /api/agent 调用：
            // 审计是主人视角数据，全局令牌即主人；Agent 令牌无权读取（防提权），
            // 因此也不作为 MCP 工具暴露。
            let mut path = format!("/api/agent-audit?limit={limit}");
            if let Some(t) = token_id {
                path.push_str(&format!("&token_id={t}"));
            }
            if let Some(h) = host_id {
                path.push_str(&format!("&host_id={h}"));
            }

            let data = match call(&client, opts, reqwest::Method::GET, &path, None).await {
                Ok(d) => d,
                Err(e) => {
                    let msg = format!("{e:#}");
                    if msg.contains("unauthorized") {
                        bail!(
                            "{msg}\n审计为主人视角数据，需要全局令牌：\
                             ashell-cli --global-token <token> audit ..."
                        );
                    }
                    bail!("{msg}");
                }
            };
            if opts.json {
                println!("{data}");
                return Ok(0);
            }

            let mut last_seen = print_audit(&data, None);
            if !follow {
                if last_seen.is_none() {
                    println!("(no audit records)");
                }
                return Ok(0);
            }
            eprintln!("following audit log, Ctrl-C to stop");
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                match call(&client, opts, reqwest::Method::GET, &path, None).await {
                    Ok(d) => last_seen = print_audit(&d, last_seen),
                    Err(e) => eprintln!("poll failed: {e:#}"),
                }
            }
        }
        Command::Mcp => {
            mcp::serve(opts.clone()).await?;
            Ok(0)
        }
        // main() 在构建运行时之前就处理了；此分支只为穷尽匹配
        Command::Completions { .. } => unreachable!("completions handled in main"),
        Command::Serve { .. } => unreachable!("serve handled in main"),
    }
}

/// 往用户已打开的终端注入命令。与 [`exec`] 不同，这里借用的是用户屏幕上的那条
/// shell：有状态、有 TTY，命令对用户可见。
async fn terminal_exec(
    client: &reqwest::Client,
    opts: &Opts,
    sid: &str,
    cmd: &str,
    timeout_secs: u64,
    allow_dangerous: bool,
) -> Result<i32> {
    let data = call(
        client,
        opts,
        reqwest::Method::POST,
        &format!("/api/agent/terminal-sessions/{sid}/exec"),
        Some(json!({
            "cmd": cmd,
            "wait_ms": timeout_secs * 1000,
            "allow_dangerous": allow_dangerous,
        })),
    )
    .await
    .context("terminal exec")?;

    let output = data.get("output").and_then(Value::as_str).unwrap_or("");
    let flag = |name: &str| data.get(name).and_then(Value::as_bool).unwrap_or(false);
    let (timed_out, quiesced, session_closed, truncated) = (
        flag("timed_out"),
        flag("quiesced"),
        flag("session_closed"),
        flag("truncated"),
    );
    let exit_code = data.get("exit_code").and_then(Value::as_i64);
    let no_signal = data.get("completion").and_then(Value::as_str) == Some("none");

    if opts.json {
        println!("{data}");
    } else {
        print!("{output}");
        if !output.is_empty() && !output.ends_with('\n') {
            println!();
        }
        if timed_out {
            eprintln!(
                "ashell-cli: timed out after {timeout_secs}s; the command may still be running in the terminal"
            );
        } else if session_closed {
            eprintln!("ashell-cli: the terminal session closed while collecting; output may be incomplete");
        } else if exit_code.is_none() {
            // 拿不到退出码不当作失败：无完成信号的终端（本地 / Telnet / 串口、
            // csh / fish）本就没有；有钩子却没等到事件才需要提醒命令可能还在跑
            if no_signal {
                eprintln!("ashell-cli: exit code unavailable on this terminal (no completion signal); judge the result from the output");
            } else if quiesced {
                eprintln!("ashell-cli: completion signal not observed; the command may still be running in the terminal");
            } else {
                eprintln!("ashell-cli: exit code unavailable; judge the result from the output");
            }
        }
        if truncated {
            eprintln!("ashell-cli: output truncated at the 200KB cap");
        }
    }

    // 有完成信号时透传退出码；超时 124（与 GNU timeout 一致）；拿不到退出码不算失败
    Ok(match exit_code {
        Some(code) => code as i32,
        None if timed_out => 124,
        None => 0,
    })
}

#[allow(clippy::too_many_arguments)]
async fn exec(
    client: &reqwest::Client,
    opts: &Opts,
    target: &str,
    cmd: &str,
    timeout_secs: u64,
    fresh: bool,
    close: bool,
    allow_dangerous: bool,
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
        Some(json!({
            "cmd": cmd,
            "timeout_ms": timeout_secs * 1000,
            "allow_dangerous": allow_dangerous,
        })),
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

/// 打印审计行（服务端按 id 降序返回）；`since` 给定时只打印 id 更大的新行。
/// 返回本轮见到的最大 id（无新行时沿用传入值），供 `--follow` 增量轮询。
fn print_audit(data: &Value, since: Option<i64>) -> Option<i64> {
    let list = data.as_array()?;
    let mut max = since;
    for r in list {
        let id = r.get("id").and_then(Value::as_i64).unwrap_or(0);
        if let Some(seen) = since {
            if id <= seen {
                break; // 降序列表：碰到已见过的行即可停止
            }
        }
        let created = r.get("created_at").and_then(Value::as_str).unwrap_or("-");
        let outcome = r.get("outcome").and_then(Value::as_str).unwrap_or("-");
        let token = r.get("token_name").and_then(Value::as_str).unwrap_or("-");
        let host = r.get("host_name").and_then(Value::as_str).unwrap_or("-");
        let addr = r.get("host_addr").and_then(Value::as_str).unwrap_or("-");
        // 远程执行行显示命令；本地会话事件行 command 为空，退回 detail 说明
        let cmd = r.get("command").and_then(Value::as_str).unwrap_or("");
        let detail = r.get("detail").and_then(Value::as_str).unwrap_or("");
        let what = if cmd.is_empty() { detail } else { cmd };
        let exit = r
            .get("exit_status")
            .and_then(Value::as_i64)
            .map(|e| format!("exit {e}"))
            .unwrap_or_default();
        println!(
            "{id:<6} {created:<19} {outcome:<8} {token:<12} {host:<14} {addr:<18} {} {exit}",
            truncate_str(what, 48)
        );
        if max.is_none_or(|m| id > m) {
            max = Some(id);
        }
    }
    max
}

/// 按字符数截断并加省略号，避免超长命令破坏终端排版（字符边界安全）
fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    s.chars().take(max_chars - 1).collect::<String>() + "…"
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
        print_host_row(h);
    }
}

/// 打印单台主机（新增 / 恢复 / 删除确认回显用），列格式同 [`print_hosts`]
fn print_host(data: &Value, as_json: bool) {
    if as_json {
        println!("{data}");
        return;
    }
    if data.is_null() {
        println!("(no data)");
        return;
    }
    print_host_row(data);
}

fn print_host_row(h: &Value) {
    let id = h.get("id").and_then(Value::as_i64).unwrap_or(0);
    let name = h.get("name").and_then(Value::as_str).unwrap_or("-");
    let user = h.get("username").and_then(Value::as_str).unwrap_or("-");
    let addr = h.get("addr").and_then(Value::as_str).unwrap_or("-");
    let port = h.get("port").and_then(Value::as_str).unwrap_or("22");
    let proto = h.get("protocol").and_then(Value::as_str).unwrap_or("ssh");
    let group = h.get("group_name").and_then(Value::as_str).unwrap_or("-");
    println!("{id:<6} {name:<24} {user}@{addr}:{port}  [{proto}]  {group}");
}

fn print_terminal_sessions(data: &Value, as_json: bool) {
    if as_json {
        println!("{data}");
        return;
    }
    let Some(list) = data.as_array() else {
        println!("(no data)");
        return;
    };
    if list.is_empty() {
        println!("(no active terminal sessions)");
        return;
    }
    for s in list {
        let sid = s.get("sid").and_then(Value::as_str).unwrap_or("-");
        let kind = s.get("kind").and_then(Value::as_str).unwrap_or("-");
        let host = s
            .get("host_name")
            .and_then(Value::as_str)
            .unwrap_or("(local)");
        let completion = s.get("completion").and_then(Value::as_str).unwrap_or("-");
        println!("{sid}  {kind:<6} {host:<24} [{completion}]");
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
