use std::net::Ipv4Addr;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tokio::net::TcpListener;

#[derive(Parser)]
#[command(name = "zornu", version, about = "ZORNU 本地数字创作资产工作台")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 启动本机 HTTP 服务
    Serve {
        #[arg(long, default_value_t = 4260)]
        port: u16,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Serve { port } => {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
                .await
                .with_context(|| format!("无法监听 127.0.0.1:{port}"))?;
            eprintln!("ZORNU http://{}", listener.local_addr()?);
            axum::serve(listener, zornu_server::router()).await?;
        }
    }
    Ok(())
}
