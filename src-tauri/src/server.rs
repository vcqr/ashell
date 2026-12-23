//! Web 服务器形态的启动引导（`ashell-server` 二进制使用）。
//!
//! 与桌面壳的 `start_api_server`（随机端口 + Tauri 事件）相对，这里：
//! - 绑定固定地址（默认 127.0.0.1:8090，`ASHELL_BIND` / `--bind` 可覆盖）
//! - 访问令牌持久化（首次启动生成写入 ~/.ashell/web-token，之后沿用），
//!   也可用 `ASHELL_WEB_TOKEN` / `--token` 显式指定
//! - 可选托管前端构建产物 dist/（`ASHELL_DIST` / `--dist`），同源部署
//! - 打印访问地址与令牌，Ctrl+C 优雅退出

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use tower_http::services::ServeDir;

use crate::config::AppConfig;
use crate::service::AppState;

pub struct ServerOptions {
    /// 监听地址，如 "127.0.0.1:8090" 或 "0.0.0.0:8090"
    pub bind: String,
    /// 显式访问令牌（None = 环境变量/持久化文件）
    pub token: Option<String>,
    /// 前端 dist 目录（None = 仅提供 API）
    pub dist: Option<PathBuf>,
    /// 跳过 OS 钥匙串，强制使用文件密钥（无头部署免钥匙串授权弹窗）
    pub force_key_file: bool,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:8090".to_string(),
            token: None,
            dist: None,
            force_key_file: false,
        }
    }
}

/// 监听地址组装：host 默认 127.0.0.1、port 默认 8090；IPv6 字面量自动补方括号。
/// `ashell-cli serve` 与 `ashell-server` 共用，保证两个入口参数语义一致
pub fn compose_bind(host: Option<&str>, port: Option<u16>) -> String {
    let host = host.unwrap_or("127.0.0.1");
    let port = port.unwrap_or(8090);
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

// ── headless CLI 入口（`ashell-server` 与 `ashell-cli serve` 共用，仅 server feature 编译）──

/// 两个启动入口共用的 clap 参数：统一参数语义、env 变量与帮助文案，避免两份解析逻辑分叉。
/// `ashell-server` 直接 `ServeArgs::parse()`；`ashell-cli` 在 `serve` 子命令里 flatten 复用。
#[cfg(feature = "server")]
#[derive(Debug, Clone, clap::Parser)]
#[command(
    name = "ashell-server",
    version,
    about = "AShell Web 服务器（headless 服务；与 ashell-cli serve 同一入口）"
)]
pub struct ServeArgs {
    /// 监听主机 / IP（默认 127.0.0.1；IPv6 字面量自动加方括号）。与 --bind 同时给出时以 --bind 为准
    #[arg(long)]
    pub host: Option<String>,

    /// 监听端口（默认 8090）
    #[arg(long, value_parser = clap::value_parser!(u16).range(1..=65535))]
    pub port: Option<u16>,

    /// 完整监听地址 host:port 或 [IPv6]:port（环境变量 ASHELL_BIND；优先于 --host/--port）
    #[arg(long, env = "ASHELL_BIND")]
    pub bind: Option<String>,

    /// 服务端访问令牌（环境变量 ASHELL_WEB_TOKEN；缺省读 ~/.ashell/web-token，无则生成并打印）。
    /// 区别于 ashell-cli 顶层的 Agent 令牌 --token（ashell-server 独立入口另支持 --token 别名）
    #[arg(long = "web-token", env = "ASHELL_WEB_TOKEN")]
    pub web_token: Option<String>,

    /// 跳过 OS 钥匙串，强制使用 ~/.ashell/secret.key 文件密钥（无头环境推荐）
    #[arg(long)]
    pub force_key_file: bool,

    /// 前端 dist 目录（可选；托管后浏览器可直接打开 Web 版，环境变量 ASHELL_DIST）
    #[arg(long, env = "ASHELL_DIST")]
    pub dist: Option<PathBuf>,
}

#[cfg(feature = "server")]
impl ServeArgs {
    pub fn into_options(self) -> ServerOptions {
        ServerOptions {
            bind: self
                .bind
                .unwrap_or_else(|| compose_bind(self.host.as_deref(), self.port)),
            token: self.web_token,
            dist: self.dist,
            force_key_file: self.force_key_file,
        }
    }
}

/// serve 日志初始化：tracing 事件 + log 宏，均读 `RUST_LOG`，关闭 ANSI 颜色
#[cfg(feature = "server")]
pub fn init_serve_logging() {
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

/// 阻塞运行 headless 服务直到退出（构建多线程 tokio 运行时后进入 [`run`]）
#[cfg(feature = "server")]
pub fn run_serve_blocking(opts: ServerOptions) -> anyhow::Result<()> {
    init_serve_logging();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| anyhow::anyhow!("build tokio runtime: {e}"))?;
    rt.block_on(run(opts))
}

/// 运行 Web 服务器（阻塞直到 Ctrl+C / SIGTERM）。
pub async fn run(opts: ServerOptions) -> anyhow::Result<()> {
    if opts.force_key_file {
        // config::keyring_entry 依据此环境变量跳过 OS 钥匙串
        std::env::set_var("ASHHELL_FORCE_KEY_FILE", "1");
    }

    // 1) 初始化配置
    let mut cfg: AppConfig = crate::config::init()?;

    // 1.1) 内置默认图标按需写入 ~/.ashell/icons/（失败不阻塞）
    if let Err(e) = crate::service::icons::ensure_defaults() {
        log::warn!("ensure default icons: {e}");
    }

    // 1.1.1) 微信远程：有已登录凭证则恢复长轮询保活（未登录跳过，失败不阻塞）
    crate::service::weixin::init_polling();

    // 1.2) 解析访问令牌：显式参数 > 环境变量 > 持久化文件（首次生成）
    let token = resolve_web_token(opts.token)?;
    cfg.token = token;

    // 2) 初始化 DB
    let pool = crate::models::init_pool(&cfg.db_path)
        .await
        .map_err(|e| anyhow::anyhow!("init db: {e}"))?;

    // 3) 绑定监听地址
    let listener = tokio::net::TcpListener::bind(&opts.bind).await?;
    let local_addr: SocketAddr = listener.local_addr()?;
    cfg.api_addr = local_addr.to_string();

    let token = cfg.token.clone();
    let cfg_arc = Arc::new(cfg.clone());

    // 4) 注入全局
    crate::config::set_global(cfg);

    let state = AppState {
        db: pool,
        config: cfg_arc,
    };

    let app: Router = crate::routers::build_router(state);

    // 5) 可选托管前端静态资源（同源部署：base_url = ''）
    let app = match opts.dist {
        Some(dist) if dist.exists() => {
            log::info!("serving frontend from {}", dist.display());
            app.fallback_service(ServeDir::new(dist).append_index_html_on_directories(true))
        }
        Some(dist) => {
            anyhow::bail!("dist directory not found: {}", dist.display());
        }
        None => app,
    };

    log::info!("==============================================");
    log::info!("  AShell Web Server v{}", env!("CARGO_PKG_VERSION"));
    log::info!("  listening on http://{}", local_addr);
    log::info!("  access token: {}", token);
    log::info!("==============================================");

    // 6) 优雅退出
    // into_make_service_with_connect_info：向 handler 注入对端 SocketAddr
    // （登录端点据此按来源 IP 做防爆破限流）
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    // 清理 sidecar 子进程，避免僵尸进程
    crate::sidecar::kill_all_sidecars();
    Ok(())
}

/// 解析 Web 访问令牌。
///
/// 与桌面端"每次启动随机生成"不同，服务器场景下浏览器需要稳定的登录密码：
/// 首次生成后写入 ~/.ashell/web-token（0600），后续启动沿用；重启不影响已登录客户端。
fn resolve_web_token(explicit: Option<String>) -> anyhow::Result<String> {
    // 1) 命令行参数
    if let Some(t) = explicit.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        return Ok(t.to_string());
    }
    // 2) 环境变量
    if let Ok(t) = std::env::var("ASHELL_WEB_TOKEN") {
        let t = t.trim().to_string();
        if !t.is_empty() {
            return Ok(t);
        }
    }
    // 3) 持久化文件（不存在则生成）
    let path = crate::config::app_dir()?.join("web-token");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let t = existing.trim().to_string();
        if !t.is_empty() {
            return Ok(t);
        }
    }
    let token = generate_token();
    std::fs::write(&path, &token).map_err(|e| anyhow::anyhow!("write {:?}: {e}", path))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    log::info!("generated access token, saved to {:?}", path);
    Ok(token)
}

fn generate_token() -> String {
    use rand::RngExt;
    let mut buf = [0u8; 32];
    rand::rng().fill(&mut buf);
    hex::encode(buf)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    log::info!("shutdown signal received");
}
