use clap::Parser;
use media_crawler_mcp::{serve_stdio, McpServer};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use tokio::io::BufReader;

#[derive(Parser)]
#[command(
    name = "media-crawler-mcp",
    about = "MCP (Model Context Protocol) stdio server for Flumebox"
)]
struct Args {
    /// Path to app_data directory (defaults to <exe_dir>/app_data for portable runs, else ./app_data)
    #[arg(long)]
    app_data: Option<PathBuf>,
}

fn default_mcp_app_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let exe_str = exe.to_string_lossy().to_ascii_lowercase();
        let is_cargo_dev =
            exe_str.contains(r"\target\debug\") || exe_str.contains(r"\target\release\");
        if !is_cargo_dev {
            if let Some(dir) = exe.parent() {
                return dir.join("app_data");
            }
        } else {
            let mut cur = exe.parent();
            for _ in 0..4 {
                if let Some(dir) = cur {
                    if dir.join("Cargo.toml").is_file() && dir.join("Tools").is_dir() {
                        return dir.join("app_data");
                    }
                    cur = dir.parent();
                } else {
                    break;
                }
            }
        }
    }
    PathBuf::from("./app_data")
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let app_data = args.app_data.unwrap_or_else(default_mcp_app_data_dir);
    eprintln!(
        "[media-crawler-mcp v{}] starting stdio MCP server (app_data={})",
        env!("CARGO_PKG_VERSION"),
        app_data.display()
    );

    let server = Arc::new(McpServer::new(app_data));
    let stdin = BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();

    if let Err(err) = serve_stdio(stdin, stdout, server).await {
        eprintln!("[media-crawler-mcp] stdio error: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
