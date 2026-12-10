use ax_admin::cli::{run, Options};
use clap::Parser;

/// Admin application for a remote Ax. It connects through the environment's
/// remote MCP endpoint and serves its interface on this computer only.
#[derive(Parser)]
#[command(name = "ax-admin", version, about)]
struct Cli {
    #[command(flatten)]
    options: Options,
}

#[tokio::main]
async fn main() {
    if let Err(message) = run(Cli::parse().options, "ax-admin").await {
        eprintln!("ax-admin: {message}");
        std::process::exit(1);
    }
}
