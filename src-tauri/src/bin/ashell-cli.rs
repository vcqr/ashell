//! AShell CLI —— Agent 授权接口的命令行客户端 + MCP 服务端。
//!
//! 只调用 `/api/agent/*`：能做什么完全由令牌的作用域决定，CLI 本身没有任何
//! 额外权限。典型用法：
//!
//! ```text
//! ashell-cli hosts
//! ashell-cli exec 12 -- uptime
//! ashell-cli exec prod-web --json -- 'cd /srv && git pull'
//! ashell-cli exec 12 --totp 483920 -- uptime  # 2FA 主机（也可 --kbd-answer / --kbd-stdin）
//! ashell-cli sessions
//! ashell-cli disconnect <sid>
//! ashell-cli terminal-sessions            # 用户在 UI 里打开的终端
//! ashell-cli terminal-exec <sid> -- uptime
//! ashell-cli add-host --name web-1 --addr 10.0.0.5 --user root --gid 3
//! ashell-cli sftp-put 12 ./app.tar.gz /srv/app.tar.gz   # 传文件（需 sftp 能力位）
//! ashell-cli update-host 12 --port 2222      # 未传的字段保持不变
//! ashell-cli delete-host 12 --yes         # 软删除，可恢复
//! ashell-cli restore-host 12
//! ashell-cli job-start 12 -- ./build.sh   # 后台长任务（>120s 用这个）
//! ashell-cli job-logs 12 <job-id>         # 跟进度；job-kill 终止
//! ashell-cli groups                       # 授权目录（拿 --gid）
//! ashell-cli whoami                       # 当前凭据的范围与能力位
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
use ashell_lib::server::{run_serve_blocking, ServeArgs};
use clap::{Args, CommandFactory, Parser, Subcommand};
use clap_complete::{generate, Shell};
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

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

/// 2FA / keyboard-interactive 应答参数（仅在建新会话、首次认证时需要；
/// 一旦会话建立并复用，后续命令无需重复给验证码）
#[derive(Args, Debug, Clone, Default)]
struct KbdArgs {
    /// 单个动态验证码的快捷写法（等价于一个 --kbd-answer；若服务器还要求密码等其他提示，按 401 报错里的 answered=false 提示顺序改用多个 --kbd-answer 或 --kbd-stdin）
    #[arg(long, conflicts_with_all = ["kbd_answer", "kbd_stdin"])]
    totp: Option<String>,

    /// keyboard-interactive 应答（可重复传多个 --kbd-answer，按顺序对应未答提示 prompts 中 answered=false 的项）
    #[arg(long = "kbd-answer", value_name = "VALUE", conflicts_with_all = ["totp", "kbd_stdin"])]
    kbd_answer: Vec<String>,

    /// 遇到 2FA / keyboard-interactive 提示时从标准输入逐行读取答案（提示打印到 stderr，可管道喂入；TTY 下输入不隐藏回显）
    #[arg(long, conflicts_with_all = ["totp", "kbd_answer"])]
    kbd_stdin: bool,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// 列出令牌授权范围内的主机
    Hosts,

    /// 列出令牌授权范围内的目录（add-host / update-host 的 --gid 要用）
    Groups,

    /// 当前凭据是谁、能做什么（名称 / 前缀 / 能力位 / 授权范围 / 过期时间）
    Whoami,

    /// 修改主机（需 host_write 能力位；未传的字段保持不变）
    UpdateHost {
        /// 主机 id 或名称
        host: String,

        /// 新名称
        #[arg(long)]
        name: Option<String>,

        /// 新地址
        #[arg(long)]
        addr: Option<String>,

        /// 新登录用户名
        #[arg(long, visible_alias = "username")]
        user: Option<String>,

        /// 新端口（1-65535）
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..=65535))]
        port: Option<u16>,

        /// 新密码（明文入参，服务端加密存储；会进 shell 历史与进程列表，慎用）
        #[arg(long, conflicts_with = "clear_password")]
        password: Option<String>,

        /// 从标准输入读取一行作为新密码（不进 shell 历史与进程列表；与 --password / --clear-password 互斥）
        #[arg(long, conflicts_with_all = ["password", "clear_password"])]
        password_stdin: bool,

        /// 清除已保存的密码
        #[arg(long)]
        clear_password: bool,

        /// 新私钥文件路径
        #[arg(long)]
        private_key_path: Option<String>,

        /// 移到目录 id（Agent 令牌只能移到授权目录内）
        #[arg(long)]
        gid: Option<i64>,

        /// 新备注
        #[arg(long)]
        desc: Option<String>,

        /// 新跳板机主机 id（必须在令牌范围内）
        #[arg(long, conflicts_with = "no_jump_host")]
        jump_host_id: Option<i64>,

        /// 清除跳板机配置
        #[arg(long)]
        no_jump_host: bool,
    },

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

        /// 从标准输入读取一行作为登录密码（不进 shell 历史与进程列表；与 --password 互斥）
        #[arg(long, conflicts_with = "password")]
        password_stdin: bool,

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

    /// 列远端目录（需 sftp 能力位）
    SftpLs {
        /// 主机 id 或名称
        host: String,

        /// 远端绝对路径（缺省为家目录）
        path: Option<String>,

        /// 用完即断开会话（默认保留，供后续命令复用）
        #[arg(long)]
        close: bool,

        #[command(flatten)]
        kbd: KbdArgs,
    },

    /// 下载远端文件（需 sftp 能力位）
    SftpGet {
        /// 主机 id 或名称
        host: String,

        /// 远端绝对路径
        remote: String,

        /// 写到 CLI 所在机器的路径（缺省取远端文件名写到当前目录）
        #[arg(long, conflicts_with = "to_local")]
        out: Option<PathBuf>,

        /// 改为直接落到 AShell 所在机器的目录（绝对路径，文件名为远端 basename）
        #[arg(long, conflicts_with = "out")]
        to_local: Option<String>,

        /// 目标已存在时覆盖（流式下载与 --to-local 模式均生效；默认拒绝覆盖）
        #[arg(long)]
        force: bool,

        /// 用完即断开会话
        #[arg(long)]
        close: bool,

        #[command(flatten)]
        kbd: KbdArgs,
    },

    /// 上传文件到远端（需 sftp 能力位）
    SftpPut {
        /// 主机 id 或名称
        host: String,

        /// 本地文件路径：默认是 CLI 所在机器的路径；加 --from-local 时是 AShell 所在机器的绝对路径
        local: String,

        /// 远端绝对路径
        remote: String,

        /// 改为读取 AShell 所在机器上的文件（此时 local 必须是绝对路径）
        #[arg(long)]
        from_local: bool,

        /// 远端目标已存在时覆盖（默认拒绝）
        #[arg(long)]
        force: bool,

        /// 用完即断开会话
        #[arg(long)]
        close: bool,

        #[command(flatten)]
        kbd: KbdArgs,
    },

    /// 在远端启动后台长任务（复用 exec 能力位；服务端不存状态，状态在远端文件里）
    JobStart {
        /// 主机 id 或名称
        host: String,

        /// 远端目录（绝对路径或 ~/...；缺省 ~/.ashell-jobs）
        #[arg(long)]
        workdir: Option<String>,

        /// 放行危险命令护栏（仅全局访问令牌生效；Agent 令牌以令牌自身的开关为准）
        #[arg(long)]
        allow_dangerous: bool,

        #[command(flatten)]
        kbd: KbdArgs,

        /// 要在远端后台执行的命令（写在 `--` 之后；多个参数以空格拼接，含引号/管道的命令请整体用一个引号包住）
        #[arg(last = true, required = true, num_args = 1..)]
        cmd: Vec<String>,
    },

    /// 列出远端目录下的后台任务
    Jobs {
        /// 主机 id 或名称
        host: String,

        /// 远端目录（与启动时一致）
        #[arg(long)]
        workdir: Option<String>,

        /// 用完即断开会话
        #[arg(long)]
        close: bool,

        #[command(flatten)]
        kbd: KbdArgs,
    },

    /// 查后台任务状态（运行中 / 已结束含退出码）
    JobStatus {
        /// 主机 id 或名称
        host: String,

        /// 任务 id（job-start 输出）
        job: String,

        /// 远端目录（与启动时一致）
        #[arg(long)]
        workdir: Option<String>,

        /// 用完即断开会话
        #[arg(long)]
        close: bool,

        #[command(flatten)]
        kbd: KbdArgs,
    },

    /// 读后台任务日志（远端 tail -c；默认 200KB，超出部分截断）
    JobLogs {
        /// 主机 id 或名称
        host: String,

        /// 任务 id
        job: String,

        /// 远端目录（与启动时一致）
        #[arg(long)]
        workdir: Option<String>,

        /// 本次最多读取多少字节（默认 200000，上限 1000000）
        #[arg(
            long,
            value_parser = clap::value_parser!(u32).range(1..=1000000)
        )]
        bytes: Option<u32>,

        /// 用完即断开会话
        #[arg(long)]
        close: bool,

        #[command(flatten)]
        kbd: KbdArgs,
    },

    /// 终止后台任务（KILL 任务记录的 shell pid；命令派生的子进程可能存活）
    JobKill {
        /// 主机 id 或名称
        host: String,

        /// 任务 id
        job: String,

        /// 远端目录（与启动时一致）
        #[arg(long)]
        workdir: Option<String>,

        /// 用完即断开会话
        #[arg(long)]
        close: bool,

        #[command(flatten)]
        kbd: KbdArgs,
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

        #[command(flatten)]
        kbd: KbdArgs,

        /// 要在远端执行的命令（写在 `--` 之后；多个参数以空格拼接，含引号/管道的命令请整体用一个引号包住）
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

        /// 要注入的命令（写在 `--` 之后；多个参数以空格拼接，含引号/管道的命令请整体用一个引号包住）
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
        #[command(flatten)]
        args: ServeArgs,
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

    // serve：headless 拉起本机服务，不走客户端令牌解析，直接进共用的 server 入口
    if let Command::Serve { args } = &cli.command {
        if cli.token.is_some() || cli.global_token.is_some() {
            eprintln!(
                "ashell-cli: warning: --token / --global-token on `serve` is ignored \
                 (it is the client Agent token); pass --web-token or set ASHELL_WEB_TOKEN for the server"
            );
        }
        if let Err(e) = run_serve_blocking(args.clone().into_options()) {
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
        // 禁用 keep-alive 复用：服务端回收空闲连接时复用方会偶发
        // "connection closed before message completed"（与 mcp.rs 同源问题）
        .pool_max_idle_per_host(0)
        .build()?;
    // 文件传输专用 client：reqwest 的 timeout 包含响应体/请求体传输全程，不能套用
    // exec 的 180s 总超时（慢链路 / 大文件会被误掐断）。这里只设连接超时，传输不限总时长。
    let transfer_client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .pool_max_idle_per_host(0)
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
        Command::Groups => {
            let data = call(
                &client,
                opts,
                reqwest::Method::GET,
                "/api/agent/groups",
                None,
            )
            .await?;
            print_groups(&data, opts.json);
            Ok(0)
        }
        Command::Whoami => {
            let data = call(
                &client,
                opts,
                reqwest::Method::GET,
                "/api/agent/whoami",
                None,
            )
            .await?;
            print_whoami(&data, opts.json);
            Ok(0)
        }
        Command::UpdateHost {
            host,
            name,
            addr,
            user,
            port,
            password,
            password_stdin,
            clear_password,
            private_key_path,
            gid,
            desc,
            jump_host_id,
            no_jump_host,
        } => {
            let password = if password_stdin {
                Some(read_password_stdin()?)
            } else {
                password
            };
            let hosts = call(
                &client,
                opts,
                reqwest::Method::GET,
                "/api/agent/hosts",
                None,
            )
            .await?;
            let id = resolve_host(&hosts, &host)?;

            // 只发传了的字段：未传即不变（服务端对 desc / private_key_path 等是
            // 「缺省即清空」，少发一个键就会把值抹掉）
            let mut body = json!({});
            if let Some(obj) = body.as_object_mut() {
                if let Some(v) = name {
                    obj.insert("name".into(), json!(v));
                }
                if let Some(v) = addr {
                    obj.insert("addr".into(), json!(v));
                }
                if let Some(v) = user {
                    obj.insert("username".into(), json!(v));
                }
                if let Some(v) = port {
                    obj.insert("port".into(), json!(v.to_string()));
                }
                if let Some(v) = password {
                    obj.insert("password".into(), json!(v));
                }
                if clear_password {
                    obj.insert("clear_password".into(), json!(true));
                }
                if let Some(v) = private_key_path {
                    obj.insert("private_key_path".into(), json!(v));
                }
                if let Some(v) = gid {
                    obj.insert("gid".into(), json!(v));
                }
                if let Some(v) = desc {
                    obj.insert("desc".into(), json!(v));
                }
                if let Some(v) = jump_host_id {
                    obj.insert("jump_host_id".into(), json!(v));
                }
                if no_jump_host {
                    obj.insert("clear_jump_host".into(), json!(true));
                }
            }
            if body.as_object().is_some_and(|o| o.is_empty()) {
                bail!("update-host needs at least one field to change");
            }

            let data = call(
                &client,
                opts,
                reqwest::Method::PUT,
                &format!("/api/agent/hosts/{id}"),
                Some(body),
            )
            .await
            .context("update host")?;
            print_host(&data, opts.json);
            Ok(0)
        }
        Command::AddHost {
            name,
            addr,
            user,
            port,
            password,
            password_stdin,
            private_key_path,
            gid,
            desc,
            jump_host_id,
        } => {
            let password = if password_stdin {
                Some(read_password_stdin()?)
            } else {
                password
            };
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
        Command::SftpLs {
            host,
            path,
            close,
            kbd,
        } => {
            let (sid, _) = open_host_session(&client, opts, &host, false, &kbd).await?;
            let mut query = format!("sid={}", encode_query(&sid));
            if let Some(p) = &path {
                query.push_str(&format!("&path={}", encode_query(p)));
            }
            let result = call(
                &client,
                opts,
                reqwest::Method::GET,
                &format!("/api/agent/sftp/list?{query}"),
                None,
            )
            .await;
            if close {
                close_host_session(&client, opts, &sid).await;
            }
            print_sftp_list(&result.context("sftp ls")?, opts.json);
            Ok(0)
        }
        Command::SftpGet {
            host,
            remote,
            out,
            to_local,
            force,
            close,
            kbd,
        } => {
            let (sid, _) = open_host_session(&client, opts, &host, false, &kbd).await?;
            let result =
                sftp_get(&transfer_client, opts, &sid, &remote, out, to_local, force).await;
            if close {
                close_host_session(&client, opts, &sid).await;
            }
            result.context("sftp get")?;
            Ok(0)
        }
        Command::SftpPut {
            host,
            local,
            remote,
            from_local,
            force,
            close,
            kbd,
        } => {
            let (sid, _) = open_host_session(&client, opts, &host, false, &kbd).await?;
            let result = sftp_put(
                &transfer_client,
                opts,
                &sid,
                &local,
                &remote,
                from_local,
                force,
            )
            .await;
            if close {
                close_host_session(&client, opts, &sid).await;
            }
            let data = result.context("sftp put")?;
            print_transfer(&data, "uploaded", opts.json);
            Ok(0)
        }
        Command::JobStart {
            host,
            workdir,
            allow_dangerous,
            kbd,
            cmd,
        } => {
            let cmd = cmd.join(" ");
            if cmd.trim().is_empty() {
                bail!("job-start needs a command, e.g. `ashell-cli job-start 1 -- ./build.sh`");
            }
            let (sid, _) = open_host_session(&client, opts, &host, false, &kbd).await?;
            let data = call(
                &client,
                opts,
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
            .context("job start")?;
            print_job_started(&data, opts.json, &host, workdir.as_deref());
            Ok(0)
        }
        Command::Jobs {
            host,
            workdir,
            close,
            kbd,
        } => {
            let (sid, _) = open_host_session(&client, opts, &host, false, &kbd).await?;
            let mut query = format!("sid={}", encode_query(&sid));
            if let Some(wd) = &workdir {
                query.push_str(&format!("&workdir={}", encode_query(wd)));
            }
            let result = call(
                &client,
                opts,
                reqwest::Method::GET,
                &format!("/api/agent/jobs?{query}"),
                None,
            )
            .await;
            if close {
                close_host_session(&client, opts, &sid).await;
            }
            let data = result.context("job list")?;
            if opts.json {
                println!("{data}");
            } else {
                let Some(list) = data.as_array() else {
                    println!("(no data)");
                    return Ok(0);
                };
                if list.is_empty() {
                    println!("(no jobs in this workdir)");
                    return Ok(0);
                }
                for j in list {
                    let id = j.get("job_id").and_then(Value::as_str).unwrap_or("-");
                    let finished = j.get("finished").and_then(Value::as_bool).unwrap_or(false);
                    println!(
                        "{id:<36} {}",
                        if finished { "finished" } else { "running?" }
                    );
                }
            }
            Ok(0)
        }
        Command::JobStatus {
            host,
            job,
            workdir,
            close,
            kbd,
        } => {
            let (sid, _) = open_host_session(&client, opts, &host, false, &kbd).await?;
            let result = job_ctrl_query(&client, opts, &sid, &workdir, &job, "/status", None).await;
            if close {
                close_host_session(&client, opts, &sid).await;
            }
            let data = result.context("job status")?;
            if opts.json {
                println!("{data}");
            } else {
                let state = data.get("state").and_then(Value::as_str).unwrap_or("-");
                let exit = data.get("exit_code").and_then(Value::as_i64);
                match exit {
                    Some(code) => println!("{state} (exit {code})"),
                    None => println!("{state}"),
                }
            }
            Ok(0)
        }
        Command::JobLogs {
            host,
            job,
            workdir,
            bytes,
            close,
            kbd,
        } => {
            let (sid, _) = open_host_session(&client, opts, &host, false, &kbd).await?;
            let mut query = String::new();
            if let Some(b) = bytes {
                query.push_str(&format!("&bytes={b}"));
            }
            let result =
                job_ctrl_query(&client, opts, &sid, &workdir, &job, "/logs", Some(query)).await;
            if close {
                close_host_session(&client, opts, &sid).await;
            }
            let data = result.context("job logs")?;
            if opts.json {
                println!("{data}");
                return Ok(0);
            }
            if let Some(out) = data.get("output").and_then(Value::as_str) {
                print!("{out}");
                if !out.is_empty() && !out.ends_with('\n') {
                    println!();
                }
            }
            if data
                .get("truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                eprintln!(
                    "ashell-cli: log truncated at the requested cap ({} bytes shown)",
                    bytes.unwrap_or(200_000)
                );
            }
            Ok(0)
        }
        Command::JobKill {
            host,
            job,
            workdir,
            close,
            kbd,
        } => {
            let (sid, _) = open_host_session(&client, opts, &host, false, &kbd).await?;
            let body = json!({ "sid": sid, "job": job, "workdir": workdir });
            let result = call(
                &client,
                opts,
                reqwest::Method::POST,
                "/api/agent/jobs/kill",
                Some(body),
            )
            .await;
            if close {
                close_host_session(&client, opts, &sid).await;
            }
            let data = result.context("job kill")?;
            if opts.json {
                println!("{data}");
            } else {
                let id = data.get("job_id").and_then(Value::as_str).unwrap_or("-");
                println!("terminated {id} (SIGKILL; child processes may survive)");
            }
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
            kbd,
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
                &kbd,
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
    kbd: &KbdArgs,
) -> Result<i32> {
    // 默认复用该主机上已有的会话（服务端复用前会探活，连接已断就重建），
    // 多轮命令因此不必每次重新 SSH 握手（2FA 也只在首次建连时验一次）
    let (sid, reused) = open_host_session(client, opts, target, fresh, kbd).await?;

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

/// `--kbd-stdin` 允许的最大交互重试轮数（防无限喂错码触发对端 fail2ban / 账号锁）
const MAX_KBD_STDIN_ROUNDS: usize = 3;

/// 解析主机并建立（或复用）会话，返回 `(sid, reused)`。SFTP / 后台任务 / exec 共用：
/// 同一主机已有会话直接复用（复用成功时服务端不要求重复 2FA）。
///
/// 2FA / keyboard-interactive 处理：
/// - 未给答案时首次直接发建连，遇到 401 `keyboard_interactive` 原样返回结构化错误
///   （[`ApiError`] 的 Display 已带 prompts 与可执行的重试指引）；
/// - `--totp` / `--kbd-answer` 作为首次 `kbd_answers` 传入（服务端按缓存的挑战自动对齐位置）；
/// - `--kbd-stdin` 在每次收到 401 `keyboard_interactive` 时，把 `answered=false` 的提示打到
///   stderr，从 stdin 逐行读取对应答案后重试，最多 [`MAX_KBD_STDIN_ROUNDS`] 轮。
async fn open_host_session(
    client: &reqwest::Client,
    opts: &Opts,
    target: &str,
    fresh: bool,
    kbd: &KbdArgs,
) -> Result<(String, bool)> {
    let hosts = call(client, opts, reqwest::Method::GET, "/api/agent/hosts", None).await?;
    let host_id = resolve_host(&hosts, target)?;

    let mut answers: Option<Vec<String>> = if let Some(code) = &kbd.totp {
        Some(vec![code.trim().to_string()])
    } else if !kbd.kbd_answer.is_empty() {
        Some(kbd.kbd_answer.clone())
    } else {
        None
    };

    let mut rounds = 0usize;
    let mut totp_retried_once = false;
    loop {
        let mut body = json!({ "host_id": host_id, "reuse": !fresh });
        if let Some(a) = answers.as_ref().filter(|a| !a.is_empty()) {
            body["kbd_answers"] = json!(a);
        }
        match call(
            client,
            opts,
            reqwest::Method::POST,
            "/api/agent/sessions",
            Some(body),
        )
        .await
        {
            Ok(created) => {
                let sid = created
                    .get("sid")
                    .and_then(Value::as_str)
                    .ok_or_else(|| anyhow!("connect response has no sid"))?
                    .to_string();
                let reused = created
                    .get("reused")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                return Ok((sid, reused));
            }
            Err(e) => {
                let kbd_err = e
                    .downcast_ref::<ApiError>()
                    .filter(|ae| ae.is_kbd_challenge());
                let Some(ae) = kbd_err else {
                    return Err(e).context("connect");
                };
                if !kbd.kbd_stdin {
                    // --totp 快捷模式的唯一一次确定性重试：首连盲发时若服务器把验证码排在
                    // 已存密码之后（密码位置被误填），服务端二次空回放已把它纠正为
                    // 「密码 answered=true + 验证码 answered=false」并缓存。
                    // 此时只剩 1 个未答提示时把同一验证码填进该位置即可一次命令内连通
                    // （注意 PAM 的 TOTP 提示常带 echo=false，不能按 echo 判断是不是验证码）；
                    // 若服务器无已存密码只问一个密码，最多多失败这一次即停（totp_retried_once），
                    // 其余仍缺密码等多提示的情况绝不重试，原样报错让用户看提示补答。
                    let pending = ae.unanswered_prompts();
                    if kbd.totp.is_some() && !totp_retried_once && pending.len() == 1 {
                        totp_retried_once = true;
                        continue;
                    }
                    // 其余情况不盲目重试同一个码（可能是密码提示或码已失效），
                    // 直接把列出剩余提示与替代参数的错误交还给调用方
                    return Err(e).context("connect");
                }
                if rounds >= MAX_KBD_STDIN_ROUNDS {
                    bail!(
                        "{e:#}; too many keyboard-interactive attempts ({MAX_KBD_STDIN_ROUNDS}), giving up"
                    );
                }
                rounds += 1;
                let pending = ae.unanswered_prompts();
                if pending.is_empty() {
                    bail!("{e:#}; keyboard-interactive reported no pending prompts to answer");
                }
                let collected = read_kbd_answers_from_stdin(&pending)?;
                answers = Some(collected);
            }
        }
    }
}

/// `--kbd-stdin` 从标准输入逐行读取未答提示的答案（提示写 stderr，不污染 stdout / --json）。
/// 同步函数内完成 stdin 读取，锁不跨 `.await` 持有（避免 non-Send future）。
fn read_kbd_answers_from_stdin(pending: &[(String, bool)]) -> Result<Vec<String>> {
    use std::io::{BufRead, IsTerminal, Write};

    let stdin = std::io::stdin();
    let is_tty = stdin.is_terminal();
    eprintln!(
        "ashell-cli: keyboard-interactive needs {} answer(s) on stdin (one line per prompt, in order):",
        pending.len()
    );
    let mut reader = stdin.lock();
    let mut out = Vec::with_capacity(pending.len());
    for (prompt, echo) in pending {
        let note = if !*echo && is_tty {
            " [note: input on a TTY will NOT be hidden]"
        } else {
            ""
        };
        eprintln!("  prompt: {prompt}{note}");
        let _ = std::io::stderr().flush();
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .context("read keyboard-interactive answer from stdin")?;
        if n == 0 {
            bail!(
                "stdin closed before all answers were provided (expected {}, got {})",
                pending.len(),
                out.len()
            );
        }
        out.push(line.trim_end_matches(['\r', '\n']).to_string());
    }
    Ok(out)
}

/// `--close`：断开本次用的会话；失败只告警，不影响已经完成的传输
async fn close_host_session(client: &reqwest::Client, opts: &Opts, sid: &str) {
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

/// 下载：默认流式（字节经 CLI 落盘到调用方机器）；`to_local` 时由服务端直接写到
/// AShell 所在机器的目录
#[allow(clippy::too_many_arguments)]
async fn sftp_get(
    client: &reqwest::Client,
    opts: &Opts,
    sid: &str,
    remote: &str,
    out: Option<PathBuf>,
    to_local: Option<String>,
    force: bool,
) -> Result<()> {
    if let Some(dir) = to_local {
        let data = call(
            client,
            opts,
            reqwest::Method::POST,
            "/api/agent/sftp/download-to-local",
            Some(json!({
                "sid": sid,
                "remote_path": remote,
                "local_dir": dir,
                "force": force,
            })),
        )
        .await?;
        print_transfer(&data, "downloaded", opts.json);
        return Ok(());
    }

    let path = format!(
        "/api/agent/sftp/download?sid={}&filename={}",
        encode_query(sid),
        encode_query(remote)
    );
    let resp = call_raw(client, opts, reqwest::Method::GET, &path).await?;
    let target = out.unwrap_or_else(|| {
        PathBuf::from(
            remote
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("download"),
        )
    });
    // 与 sftp-put / --to-local 同一纪律：目标已存在默认拒绝覆盖，--force 才覆盖
    if !force && tokio::fs::try_exists(&target).await? {
        bail!(
            "local file {} already exists; pass --force to overwrite or --out to choose another path",
            target.display()
        );
    }

    // 先写同目录临时文件、成功后再 rename：中途失败/断流不会留下半个「完整文件」，
    // 覆盖已有文件时原文件也保持完整直到新文件写完
    let mut tmp_os = target.as_os_str().to_owned();
    tmp_os.push(format!(".part-{}", std::process::id()));
    let tmp = PathBuf::from(tmp_os);

    let download_result: Result<u64> = async {
        let mut file = tokio::fs::File::create(&tmp)
            .await
            .with_context(|| format!("create {}", target.display()))?;
        let mut written: u64 = 0;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.context("read response body")?;
            file.write_all(&chunk)
                .await
                .with_context(|| format!("write {}", target.display()))?;
            written += chunk.len() as u64;
        }
        file.flush().await?;
        drop(file);
        tokio::fs::rename(&tmp, &target)
            .await
            .with_context(|| format!("rename to {}", target.display()))?;
        Ok(written)
    }
    .await;

    let written = match download_result {
        Ok(w) => w,
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
    };

    if opts.json {
        println!(
            "{}",
            json!({ "local_path": target.to_string_lossy(), "bytes": written })
        );
    } else {
        println!("downloaded {written} bytes -> {}", target.display());
    }
    Ok(())
}

/// 上传：默认流式读取 CLI 所在机器的文件；`from_local` 时由服务端读取 AShell
/// 所在机器的绝对路径文件
async fn sftp_put(
    client: &reqwest::Client,
    opts: &Opts,
    sid: &str,
    local: &str,
    remote: &str,
    from_local: bool,
    force: bool,
) -> Result<Value> {
    if from_local {
        return call(
            client,
            opts,
            reqwest::Method::POST,
            "/api/agent/sftp/upload-from-local",
            Some(json!({
                "sid": sid,
                "local_path": local,
                "remote_path": remote,
                "force": force,
            })),
        )
        .await;
    }

    let part = reqwest::multipart::Part::file(local)
        .await
        .with_context(|| format!("open {local}"))?;
    let form = reqwest::multipart::Form::new().part("file", part);
    let path = format!(
        "/api/agent/sftp/upload?sid={}&filename={}&force={}",
        encode_query(sid),
        encode_query(remote),
        force
    );
    call_multipart(client, opts, &path, form).await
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

/// 带结构化响应体的 HTTP 错误：保留服务端 `kind` / `prompts` 等字段供程序判断
/// （如 401 `keyboard_interactive` 的 stdin 重试），Display 同时给出人类与模型可读的提示。
/// CLI 与 MCP 共用本错误类型，MCP 的 `err_text(format!("{e:#}"))` 会自动带上完整指引。
#[derive(Debug)]
pub struct ApiError {
    pub method: reqwest::Method,
    pub path: String,
    pub status: reqwest::StatusCode,
    pub body: Value,
    pub raw_text: String,
}

impl ApiError {
    pub fn kind(&self) -> Option<&str> {
        self.body.get("kind").and_then(Value::as_str)
    }

    pub fn is_kbd_challenge(&self) -> bool {
        self.status == reqwest::StatusCode::UNAUTHORIZED
            && self.kind() == Some("keyboard_interactive")
    }

    /// 需要调用方补答的提示：`answered=false` 的项（已自动应答的密码不在内）
    pub fn unanswered_prompts(&self) -> Vec<(String, bool)> {
        self.body
            .get("prompts")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter(|p| p.get("answered").and_then(Value::as_bool) != Some(true))
                    .filter_map(|p| {
                        p.get("prompt").and_then(Value::as_str).map(|s| {
                            let echo = p.get("echo").and_then(Value::as_bool).unwrap_or(false);
                            (s.to_string(), echo)
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn message(&self) -> &str {
        self.body
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or(self.raw_text.as_str())
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let msg = self.message();
        if self.is_kbd_challenge() {
            let list = self
                .unanswered_prompts()
                .into_iter()
                .map(|(p, _echo)| format!("{p:?}"))
                .collect::<Vec<_>>()
                .join(", ");
            let instructions = self
                .body
                .get("instructions")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|s| format!(" instructions={s:?}."))
                .unwrap_or_default();
            return write!(
                f,
                "{} {}: keyboard-interactive (2FA/TOTP) verification required (kind=keyboard_interactive);{} prompts needing answers (answered=false) in order: [{}]. \
                 Pass fresh answers in that exact order via --kbd-answer <value> (repeatable; --totp <code> as shorthand for a single code) or use --kbd-stdin to enter them on stdin \
                 (MCP: pass kbd_answers=[...] to connect or exec). Never guess codes or loop on 401 — get a fresh code from the user. \
                 Alternatively connect in the AShell UI and reuse the open terminal via terminal-exec.",
                self.method,
                self.path,
                instructions,
                list,
            );
        }
        // 非 2FA 口径与原 unauthorized_or_bail 完全一致：只有裸 "unauthorized" 才判令牌失效，
        // 其余 401（SSH 密码错误 / 私钥 passphrase 等）原样透出服务端原因，不误导成令牌失效
        if self.status != reqwest::StatusCode::UNAUTHORIZED {
            write!(
                f,
                "{} {} failed ({}): {}",
                self.method,
                self.path,
                self.status.as_u16(),
                msg
            )
        } else if msg.is_empty() || msg.eq_ignore_ascii_case("unauthorized") {
            write!(
                f,
                "{} {}: unauthorized — token invalid, expired or revoked",
                self.method, self.path
            )
        } else {
            write!(f, "{} {}: {}", self.method, self.path, msg)
        }
    }
}

impl std::error::Error for ApiError {}

fn api_err_from_response(
    method: reqwest::Method,
    path: &str,
    status: reqwest::StatusCode,
    text: String,
) -> anyhow::Error {
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    anyhow::Error::new(ApiError {
        method,
        path: path.to_string(),
        status,
        body: value,
        raw_text: text,
    })
}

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

    if !status.is_success() {
        return Err(api_err_from_response(method, path, status, text));
    }

    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok(value.get("data").cloned().unwrap_or(Value::Null))
}

/// 取二进制响应（文件下载）：鉴权与错误口径同 [`call`]，但不解析 JSON
pub async fn call_raw(
    client: &reqwest::Client,
    opts: &Opts,
    method: reqwest::Method,
    path: &str,
) -> Result<reqwest::Response> {
    let url = format!("{}{path}", opts.server);
    let resp = client
        .request(method.clone(), &url)
        .header("Authorization", format!("Bearer {}", opts.token))
        .send()
        .await
        .with_context(|| format!("{method} {url}"))?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(api_err_from_response(method, path, status, text));
    }
    Ok(resp)
}

/// multipart 上传：鉴权与错误口径同 [`call`]。`Part::file` 是流式的，不把文件读进内存
pub async fn call_multipart(
    client: &reqwest::Client,
    opts: &Opts,
    path: &str,
    form: reqwest::multipart::Form,
) -> Result<Value> {
    let url = format!("{}{path}", opts.server);
    let resp = client
        .post(&url)
        .header("Authorization", format!("Bearer {}", opts.token))
        .multipart(form)
        .send()
        .await
        .with_context(|| format!("POST {url}"))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(api_err_from_response(
            reqwest::Method::POST,
            path,
            status,
            text,
        ));
    }
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok(value.get("data").cloned().unwrap_or(Value::Null))
}

/// 查询参数百分号编码（只保留 unreserved 字符）：远端路径里的 `?` `#` `&` 空格
/// 不编码会破坏 query，sid 同理
pub fn encode_query(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for b in v.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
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

fn print_groups(data: &Value, as_json: bool) {
    if as_json {
        println!("{data}");
        return;
    }
    let Some(list) = data.as_array() else {
        println!("(no data)");
        return;
    };
    if list.is_empty() {
        println!("(no folders in this token's scope)");
        return;
    }
    for g in list {
        let id = g.get("id").and_then(Value::as_i64).unwrap_or(0);
        let name = g.get("name").and_then(Value::as_str).unwrap_or("-");
        let parent = g.get("parent_id").and_then(Value::as_i64).unwrap_or(0);
        let level = g.get("level").and_then(Value::as_i64).unwrap_or(0);
        println!("{id:<6} {name:<24} parent {parent:<6} level {level}");
    }
}

/// job-status / job-logs 共用的 query 组装（workdir / job 都要编码）
async fn job_ctrl_query(
    client: &reqwest::Client,
    opts: &Opts,
    sid: &str,
    workdir: &Option<String>,
    job: &str,
    action: &str,
    extra: Option<String>,
) -> Result<Value> {
    let mut query = format!("sid={}", encode_query(sid));
    if let Some(wd) = workdir {
        query.push_str(&format!("&workdir={}", encode_query(wd)));
    }
    query.push_str(&format!("&job={}", encode_query(job)));
    if let Some(extra) = extra {
        query.push_str(&extra);
    }
    call(
        client,
        opts,
        reqwest::Method::GET,
        &format!("/api/agent/jobs{action}?{query}"),
        None,
    )
    .await
}

fn print_job_started(data: &Value, as_json: bool, host: &str, workdir: Option<&str>) {
    if as_json {
        println!("{data}");
        return;
    }
    let id = data.get("job_id").and_then(Value::as_str).unwrap_or("-");
    let pid = data.get("pid").and_then(Value::as_u64);
    let log = data.get("log_path").and_then(Value::as_str).unwrap_or("-");
    match pid {
        Some(p) => println!("job {id} started (pid {p})"),
        None => println!("job {id} started (pid unknown)"),
    }
    println!("log:  {log}");
    let wd_arg = workdir
        .filter(|w| !w.trim().is_empty())
        .map(|w| format!(" --workdir {w}"))
        .unwrap_or_default();
    println!("follow with: ashell-cli job-logs {host}{wd_arg} {id}");
}

fn print_sftp_list(data: &Value, as_json: bool) {
    if as_json {
        println!("{data}");
        return;
    }
    let path = data.get("path").and_then(Value::as_str).unwrap_or(".");
    println!("{path}");
    let Some(files) = data.get("files").and_then(Value::as_array) else {
        println!("(no data)");
        return;
    };
    for f in files {
        let name = f.get("file_name").and_then(Value::as_str).unwrap_or("-");
        let kind = f.get("file_type").and_then(Value::as_str).unwrap_or("-");
        let size = f.get("size").and_then(Value::as_str).unwrap_or("-");
        let link = f
            .get("link_path")
            .and_then(Value::as_str)
            .map(|l| format!(" -> {l}"))
            .unwrap_or_default();
        println!("{size:>10} {kind:<10} {name}{link}");
    }
}

/// 传输结果（上传 / 本机路径下载）：服务端回 `{path|local_path, bytes}`
fn print_transfer(data: &Value, verb: &str, as_json: bool) {
    if as_json {
        println!("{data}");
        return;
    }
    let bytes = data.get("bytes").and_then(Value::as_u64).unwrap_or(0);
    let path = data
        .get("path")
        .or_else(|| data.get("local_path"))
        .and_then(Value::as_str)
        .unwrap_or("-");
    println!("{verb} {bytes} bytes -> {path}");
}

fn print_whoami(data: &Value, as_json: bool) {
    if as_json {
        println!("{data}");
        return;
    }
    let name = data.get("name").and_then(Value::as_str).unwrap_or("-");
    let global = data.get("global").and_then(Value::as_bool).unwrap_or(false);
    if global {
        println!("{name}  (global access token: every host, every capability)");
        return;
    }

    let prefix = data.get("prefix").and_then(Value::as_str).unwrap_or("-");
    println!("{name}  ({prefix})");
    let scopes = data.get("scopes");
    let list = |key: &str| -> String {
        scopes
            .and_then(|s| s.get(key))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|v| match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default()
    };
    let flag = |key: &str| {
        scopes
            .and_then(|s| s.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };

    println!("capabilities:      {}", non_empty(&list("caps"), "(none)"));
    println!(
        "folders:           {}",
        non_empty(&list("groups"), "(none)")
    );
    println!("hosts:             {}", non_empty(&list("hosts"), "(none)"));
    println!("dangerous allowed: {}", flag("allow_dangerous"));
    println!("terminal reuse:    {}", flag("allow_terminal"));
    println!(
        "expires:           {}",
        data.get("expires_at")
            .and_then(Value::as_str)
            .unwrap_or("never")
    );
}

fn non_empty(s: &str, fallback: &str) -> String {
    if s.is_empty() {
        fallback.to_string()
    } else {
        s.to_string()
    }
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

/// 从标准输入读一行密码（只剥末尾换行符，保留密码首尾空格；空输入报错）
fn read_password_stdin() -> Result<String> {
    use std::io::BufRead;
    let mut line = String::new();
    let n = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .context("read password from stdin")?;
    let pass = line.trim_end_matches(['\r', '\n']).to_string();
    if n == 0 || pass.is_empty() {
        bail!("--password-stdin received empty input");
    }
    Ok(pass)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_stdin_conflicts_with_plain_password_and_clear() {
        assert!(Cli::try_parse_from([
            "ashell-cli",
            "add-host",
            "--name",
            "h",
            "--addr",
            "127.0.0.1",
            "--user",
            "root",
            "--password",
            "x",
            "--password-stdin",
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "ashell-cli",
            "update-host",
            "12",
            "--password",
            "x",
            "--password-stdin",
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "ashell-cli",
            "update-host",
            "12",
            "--clear-password",
            "--password-stdin",
        ])
        .is_err());

        let ok = Cli::try_parse_from(["ashell-cli", "update-host", "12", "--password-stdin"])
            .expect("password-stdin alone is valid");
        assert!(matches!(
            ok.command,
            Command::UpdateHost {
                password_stdin: true,
                ..
            }
        ));
    }

    #[test]
    fn serve_subcommand_web_token_flag_works_with_flattened_serve_args() {
        let cli = Cli::try_parse_from([
            "ashell-cli",
            "serve",
            "--bind",
            "127.0.0.1:18090",
            "--web-token",
            "secret-web",
            "--force-key-file",
        ])
        .expect("serve --web-token should parse");
        match cli.command {
            Command::Serve { args } => {
                assert_eq!(args.web_token.as_deref(), Some("secret-web"));
                assert_eq!(args.bind.as_deref(), Some("127.0.0.1:18090"));
                assert!(args.force_key_file);
                let opts = args.into_options();
                assert_eq!(opts.token.as_deref(), Some("secret-web"));
                assert_eq!(opts.bind, "127.0.0.1:18090");
            }
            other => panic!("expected serve, got {other:?}"),
        }

        // 顶层 --token（Agent 令牌）与 serve 的 --web-token 互不干扰
        let cli = Cli::try_parse_from([
            "ashell-cli",
            "--token",
            "ash_agent",
            "serve",
            "--web-token",
            "web-pass",
        ])
        .expect("global token and serve web-token parse");
        assert_eq!(cli.token.as_deref(), Some("ash_agent"));
    }

    #[test]
    fn serve_args_bind_precedence_and_compose() {
        use clap::Parser;
        let args = ServeArgs::try_parse_from(["ashell-server", "--host", "::1", "--port", "9090"])
            .expect("ipv6 host parses");
        assert_eq!(args.into_options().bind, "[::1]:9090");

        let args = ServeArgs::try_parse_from([
            "ashell-server",
            "--host",
            "0.0.0.0",
            "--port",
            "9090",
            "--bind",
            "127.0.0.1:8088",
        ])
        .expect("bind overrides host/port");
        assert_eq!(args.into_options().bind, "127.0.0.1:8088");
    }

    #[test]
    fn kbd_args_flatten_conflicts_and_shared_across_subcommands() {
        let cli = Cli::try_parse_from([
            "ashell-cli",
            "exec",
            "12",
            "--totp",
            "123456",
            "--",
            "uptime",
        ])
        .expect("exec --totp parses");
        assert!(matches!(
            cli.command,
            Command::Exec {
                ref kbd, ..
            } if kbd.totp.as_deref() == Some("123456")
        ));

        let cli = Cli::try_parse_from([
            "ashell-cli",
            "exec",
            "12",
            "--kbd-answer",
            "pw1",
            "--kbd-answer",
            "654321",
            "--",
            "uptime",
        ])
        .expect("multiple --kbd-answer parse");
        assert!(matches!(
            cli.command,
            Command::Exec { ref kbd, .. }
                if kbd.kbd_answer == vec!["pw1".to_string(), "654321".to_string()]
        ));

        // sftp / job 子命令同样支持
        assert!(Cli::try_parse_from([
            "ashell-cli",
            "sftp-get",
            "12",
            "/etc/hosts",
            "--totp",
            "123456",
        ])
        .is_ok());
        assert!(Cli::try_parse_from([
            "ashell-cli",
            "job-start",
            "12",
            "--kbd-stdin",
            "--",
            "./deploy.sh",
        ])
        .is_ok());

        // 互斥组合
        for bad in [
            vec![
                "ashell-cli",
                "exec",
                "12",
                "--totp",
                "1",
                "--kbd-stdin",
                "--",
                "ls",
            ],
            vec![
                "ashell-cli",
                "exec",
                "12",
                "--totp",
                "1",
                "--kbd-answer",
                "2",
                "--",
                "ls",
            ],
            vec![
                "ashell-cli",
                "exec",
                "12",
                "--kbd-stdin",
                "--kbd-answer",
                "2",
                "--",
                "ls",
            ],
        ] {
            assert!(
                Cli::try_parse_from(bad).is_err(),
                "mutually exclusive flags must fail"
            );
        }
    }

    #[test]
    fn api_error_formats_kbd_challenge_and_preserves_non_kbd_401_rules() {
        let kbd = ApiError {
            method: reqwest::Method::POST,
            path: "/api/agent/sessions".into(),
            status: reqwest::StatusCode::UNAUTHORIZED,
            body: json!({
                "kind": "keyboard_interactive",
                "message": "ssh keyboard-interactive auth required (host 12)",
                "instructions": "enter otp",
                "prompts": [
                    {"prompt": "Password:", "echo": false, "answered": true},
                    {"prompt": "Verification code:", "echo": true, "answered": false}
                ]
            }),
            raw_text: String::new(),
        };
        assert!(kbd.is_kbd_challenge());
        assert_eq!(
            kbd.unanswered_prompts(),
            vec![("Verification code:".to_string(), true)]
        );
        let disp = kbd.to_string();
        assert!(disp.contains("keyboard_interactive"), "{disp}");
        assert!(disp.contains("Verification code:"), "{disp}");
        assert!(
            disp.contains("--kbd-answer") && disp.contains("--kbd-stdin"),
            "{disp}"
        );
        assert!(
            !disp.contains("Password:"),
            "auto-answered password prompt should not be listed as pending: {disp}"
        );

        // 非 2FA 口径保持与原来完全一致
        let bare_401 = ApiError {
            method: reqwest::Method::POST,
            path: "/api/agent/sessions".into(),
            status: reqwest::StatusCode::UNAUTHORIZED,
            body: json!({ "code": 401, "message": "unauthorized" }),
            raw_text: "{\"code\":401,\"message\":\"unauthorized\"}".into(),
        };
        assert_eq!(
            bare_401.to_string(),
            "POST /api/agent/sessions: unauthorized — token invalid, expired or revoked"
        );

        let ssh_401 = ApiError {
            method: reqwest::Method::POST,
            path: "/api/agent/sessions".into(),
            status: reqwest::StatusCode::UNAUTHORIZED,
            body: json!({ "message": "ssh authentication failed (host 12)" }),
            raw_text: String::new(),
        };
        assert_eq!(
            ssh_401.to_string(),
            "POST /api/agent/sessions: ssh authentication failed (host 12)"
        );

        let non_json_403 = ApiError {
            method: reqwest::Method::GET,
            path: "/api/agent/hosts".into(),
            status: reqwest::StatusCode::FORBIDDEN,
            body: Value::Null,
            raw_text: "plain text denial".into(),
        };
        assert_eq!(
            non_json_403.to_string(),
            "GET /api/agent/hosts failed (403): plain text denial"
        );
    }
}
