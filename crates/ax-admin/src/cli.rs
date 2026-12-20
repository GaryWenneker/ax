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
    update::{Host, Setup},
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
    /// Get and check the interface of this version, then stop (used by the update)
    Prepare,
    /// Open this AX Admin at a public HTTPS address (a tunnel such as
    /// Cloudflare Tunnel forwarding to the loopback port), behind a sign-in
    #[command(subcommand)]
    Public(PublicCommand),
}

#[derive(Subcommand, Debug, Clone)]
pub enum PublicCommand {
    /// Turn the public address on, or replace its access key. Prints the new
    /// key once and signs out every browser. Restart AX Admin afterwards.
    Enable {
        /// The HTTPS address the tunnel serves, such as https://admin.example.com
        #[arg(long)]
        origin: String,
        /// Write the key to this file (created private) instead of printing it
        #[arg(long)]
        key_file: Option<std::path::PathBuf>,
    },
    /// Turn the public address off and sign out every browser. Restart AX Admin afterwards.
    Disable,
    /// Show whether a public address is on (never the key)
    Status,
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

fn public_command(program: &str, command: PublicCommand) -> Result<(), String> {
    let home = home_dir()?;
    match command {
        PublicCommand::Enable { origin, key_file } => {
            let enabled = crate::public::enable(&home, &origin)?;
            match key_file {
                Some(path) => {
                    write_new_private(&path, format!("{}\n", enabled.key).as_bytes())?;
                    println!("Public address on: {}", enabled.origin);
                    println!(
                        "The access key is in {} (only you can read it).",
                        path.display()
                    );
                }
                None => {
                    println!("Public address on: {}", enabled.origin);
                    println!("Access key (shown once): {}", enabled.key);
                }
            }
            println!("Every browser was signed out. Restart {program} to use the address.");
            Ok(())
        }
        PublicCommand::Disable => {
            if crate::public::disable(&home)? {
                println!("Public address off. Restart {program} to close it.");
            } else {
                println!("No public address was on.");
            }
            Ok(())
        }
        PublicCommand::Status => {
            match crate::public::Public::load(&home)? {
                Some(public) => println!("Public address on: {}", public.origin()),
                None => println!("No public address. AX Admin answers on loopback only."),
            }
            Ok(())
        }
    }
}

/// Writes a new file that only this user can read; an existing file is replaced.
fn write_new_private(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
    std::io::Write::write_all(&mut file, bytes)
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))
}

/// How long open requests may finish after Ctrl+C.
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

/// Binds the port. A restarted AX Admin waits for the old process to let go.
async fn bind_port(port: u16) -> Result<tokio::net::TcpListener, String> {
    if std::env::var(crate::update::RESTARTED_ENV).as_deref() != Ok("1") {
        return bind(port).await;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        match bind(port).await {
            Ok(listener) => return Ok(listener),
            Err(e) if std::time::Instant::now() >= deadline => return Err(e),
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(250)).await,
        }
    }
}

/// The arguments that start this AX Admin again on the same port.
pub fn restart_args(host: &Host, options: &Options, port: u16) -> Vec<String> {
    let mut args = Vec::new();
    if matches!(host, Host::Ax { .. }) {
        args.push("admin".to_owned());
    }
    args.extend([
        "--port".to_owned(),
        port.to_string(),
        "--no-open".to_owned(),
    ]);
    if options.allow_sleep {
        args.push("--allow-sleep".into());
    }
    if options.verbose {
        args.push("--verbose".into());
    }
    args
}

async fn serve(options: &Options, program: &str, ui: Ui, host: Host) -> Result<(), String> {
    let listener = bind_port(options.port).await?;
    let open = !options.no_open;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let app = App::with_ui(
        home_dir()?,
        secret_store(),
        Arc::new(BrowserLogin),
        port,
        ui,
    )?;
    // A program moved aside by an update on Windows can go now.
    if let Ok(exe) = std::env::current_exe() {
        crate::processes::remove_moved_aside(&exe);
    }
    app.updater.configure(Setup {
        restart_args: restart_args(&host, options, port),
        host,
        exe: std::env::current_exe().ok(),
    });
    crate::server::spawn_shared_pulls(app.clone());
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
    run_with(options, program, ui, Host::Standalone).await
}

/// Like [`run`]; `host` says how AX Admin was started, for the update.
pub async fn run_with(options: Options, program: &str, ui: Ui, host: Host) -> Result<(), String> {
    match options.command {
        Some(Command::Prepare) => {
            println!("{program} {VERSION}: the interface is built in");
            Ok(())
        }
        Some(Command::Version) => {
            println!("{program} {VERSION}");
            Ok(())
        }
        Some(Command::Connections) => list_connections(program),
        Some(Command::Public(command)) => public_command(program, command),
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
            serve(&options, program, ui, host).await
        }
    }
}
