//! The command line that `ax-admin` and `ax admin` share.
//!
//! The standalone program and the `admin` subcommand of the headless ax parse
//! the same options and call [`run`], so both serve the same interface from
//! the same saved connections (`AX_ADMIN_HOME`, or `~/.ax-admin`) and the same
//! key store. They differ in where the interface files come from: ax-admin has
//! them built in, `ax admin` hands over a folder it downloaded and verified.
use crate::{
    login::BrowserLogin,
    secrets::{KeyringStore, MemoryStore, SecretStore},
    server::{bind, router, App, Ui},
    store::{home_dir, AuthKind, Store},
};
use clap::{Args, Subcommand};
use std::sync::Arc;

/// Options of the admin interface.
#[derive(Args, Debug, Clone)]
pub struct Options {
    /// Loopback port for the interface (0 picks a free port)
    #[arg(long, default_value_t = 7080)]
    pub port: u16,
    /// Do not open the browser
    #[arg(long)]
    pub no_open: bool,
    /// Let the computer sleep and lock while ax-admin runs (by default it
    /// stays awake). AX_ADMIN_ALLOW_SLEEP=1 does the same.
    #[arg(long)]
    pub allow_sleep: bool,
    /// Log ax-admin's own debug diagnostics (default: WARN and ERROR only).
    /// AX_ADMIN_LOG takes a full filter, such as `ax_admin=trace`.
    #[arg(long)]
    pub verbose: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug, Clone)]
pub enum Command {
    /// List saved connections (names and addresses; never keys)
    Connections,
    /// Print the version
    Version,
}

/// The version of the admin interface in this program.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn secret_store() -> Arc<dyn SecretStore> {
    // In-memory secrets are for automated UI tests: nothing is written, and
    // saved connections lose their key when the process exits.
    if std::env::var("AX_ADMIN_SECRET_STORE").as_deref() == Ok("memory") {
        eprintln!("ax-admin: keys are kept in memory only (AX_ADMIN_SECRET_STORE=memory)");
        Arc::new(MemoryStore::default())
    } else {
        Arc::new(KeyringStore)
    }
}

fn list_connections(program: &str) -> Result<(), String> {
    let store = Store::open(&home_dir()?)?;
    if store.list().is_empty() {
        println!("No saved connections. Start {program} and add one.");
        return Ok(());
    }
    for connection in store.list() {
        let marker = if store.active_id() == Some(connection.id.as_str()) {
            "*"
        } else {
            " "
        };
        let auth = match connection.auth {
            AuthKind::ApiKey => "API key",
            AuthKind::Oauth => "browser sign-in",
        };
        println!("{marker} {}\t{}\t{auth}", connection.name, connection.url);
    }
    Ok(())
}

/// How long open requests may finish after Ctrl+C.
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

async fn serve(port: u16, open: bool, program: &str, ui: Ui) -> Result<(), String> {
    let listener = bind(port).await?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let app = App::with_ui(
        home_dir()?,
        secret_store(),
        Arc::new(BrowserLogin),
        port,
        ui,
    )?;
    let url = format!("http://127.0.0.1:{port}/");
    println!("{program} is running at {url}");
    println!("Press Ctrl+C to stop.");
    if open {
        ax_remote_client::client::open_browser(&url);
    }
    axum::serve(listener, router(app))
        .with_graceful_shutdown(async {
            if tokio::signal::ctrl_c().await.is_err() {
                // Without a signal handler, keep serving until the process is killed.
                std::future::pending::<()>().await;
            }
            // Open requests (a long tool call, a server restart) get a short grace
            // period; a second Ctrl+C, or the end of that period, stops at once.
            println!("Stopping…");
            tokio::spawn(async {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = tokio::time::sleep(SHUTDOWN_GRACE) => {}
                }
                std::process::exit(0);
            });
        })
        .await
        .map_err(|e| e.to_string())
}

/// Runs the admin interface, or one of its subcommands. `program` is how the
/// person started it (`ax-admin` or `ax admin`); it is the name in what this
/// prints. `ui` is the browser interface to serve; the subcommands do not use it.
pub async fn run(options: Options, program: &str, ui: Ui) -> Result<(), String> {
    match options.command {
        Some(Command::Version) => {
            println!("{program} {VERSION}");
            Ok(())
        }
        Some(Command::Connections) => list_connections(program),
        None => {
            crate::diagnostics::init(options.verbose);
            let _awake = if crate::keep_awake::allowed_to_sleep(options.allow_sleep) {
                None
            } else {
                let (hold, how) = crate::keep_awake::KeepAwake::start();
                match how {
                    Ok(how) => tracing::info!("keeping the computer awake ({how})"),
                    Err(error) => {
                        eprintln!("{program}: could not keep the computer awake: {error}")
                    }
                }
                Some(hold)
            };
            serve(options.port, !options.no_open, program, ui).await
        }
    }
}
