//! AShell Web Server —— AShell 的 Web 服务器形态。
//!
//! 复用桌面版同一套核心业务层（SSH/SFTP/本地终端/Telnet/串口/AI sidecar 等
//! 全部经 axum REST/WS 暴露），以固定端口对外提供服务，并可选托管前端
//! 静态资源（dist/）实现同源部署。
//!
//! 参数主体与 `ashell-cli serve` 完全共用（`ashell_lib::server::ServeArgs`），
//! 本入口额外保留 `--token` 作为 `--web-token` 的兼容别名（历史用法不变）：
//!   ashell-server [--bind 127.0.0.1:8090] [--host 127.0.0.1] [--port 8090]
//!                 [--token <token>] [--web-token <token>] [--dist ./dist] [--force-key-file]
//!
//! 访问令牌优先级：--token / --web-token > ASHELL_WEB_TOKEN > ~/.ashell/web-token（首次自动生成）。
//! 数据目录与桌面版相同（~/.ashell/），请勿与桌面版同时运行以免 SQLite 争用。

use ashell_lib::server::{run_serve_blocking, ServeArgs};
use clap::Parser;

#[derive(Debug, Parser)]
#[command(
    name = "ashell-server",
    version,
    about = "AShell Web 服务器（headless 服务；与 ashell-cli serve 同一入口）"
)]
struct ServerCli {
    #[command(flatten)]
    args: ServeArgs,

    /// 服务端访问令牌（--web-token 的兼容别名，二者互斥）
    #[arg(long = "token", conflicts_with = "web_token")]
    legacy_token: Option<String>,
}

impl ServerCli {
    fn into_options(self) -> ashell_lib::server::ServerOptions {
        let mut opts = self.args.into_options();
        if self.legacy_token.is_some() {
            opts.token = self.legacy_token;
        }
        opts
    }
}

fn main() {
    let opts = ServerCli::parse().into_options();
    if let Err(e) = run_serve_blocking(opts) {
        eprintln!("ashell-server: fatal: {e:#}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_accepts_token_and_web_token_flags() {
        for flag in ["--token", "--web-token"] {
            let cli = ServerCli::try_parse_from([
                "ashell-server",
                "--bind",
                "0.0.0.0:8091",
                flag,
                "s3cret",
            ])
            .expect("token flag parses");
            let opts = cli.into_options();
            assert_eq!(opts.token.as_deref(), Some("s3cret"));
            assert_eq!(opts.bind, "0.0.0.0:8091");
        }
        let cli = ServerCli::try_parse_from([
            "ashell-server",
            "--token",
            "a",
            "--web-token",
            "b",
        ]);
        assert!(cli.is_err(), "--token and --web-token must conflict");
    }
}
