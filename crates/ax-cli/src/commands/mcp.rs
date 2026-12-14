//! `ax mcp audit` — correlate verbose MCP log with Cursor transcripts.
//! `ax mcp remote key` — create an API key for the remote MCP server.

use std::path::PathBuf;

use ax_usage::{audit_project, format_markdown_report, AuditOptions, DEFAULT_WINDOW_MINUTES};

use crate::commands::resolve_project_root;

pub fn run(
    path: Option<String>,
    session: Option<String>,
    window_minutes: Option<u64>,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let mut opts = AuditOptions {
        window_minutes: Some(window_minutes.unwrap_or(DEFAULT_WINDOW_MINUTES)),
        persist: true,
        ..Default::default()
    };
    if let Some(s) = session {
        let p = PathBuf::from(&s);
        if p.is_file() {
            opts.session_path = Some(p);
            opts.window_minutes = None;
        } else {
            opts.session_id = Some(s);
            opts.window_minutes = None;
        }
    }

    let snap = audit_project(&root, &opts)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&snap).unwrap_or_default()
        );
    } else {
        print!("{}", format_markdown_report(&snap));
    }
    // Exit 2 on critical findings, in text and JSON alike (useful for CI).
    if snap.critical_count > 0 {
        super::exit_with_status(2);
    }
    Ok(())
}

/// `ax mcp remote key`: generate an API key and, with `--config`, add its hash to that
/// configuration. The token is printed once; it is stored nowhere.
/// `ax mcp remote init`: write a configuration for one project and print its key once.
#[allow(clippy::too_many_arguments)]
pub fn run_remote_init(
    config: Option<PathBuf>,
    path: PathBuf,
    project: Option<String>,
    public_url: Option<String>,
    key_id: String,
    grant: String,
    port: u16,
    json: bool,
) -> Result<(), String> {
    use ax_mcp::remote::{config as remote_config, keys, setup};
    let grant: keys::Grant = grant.parse()?;
    let project_default = remote_config::project_config_path(
        &std::path::absolute(&path).unwrap_or_else(|_| path.clone()),
    );
    let config = match config {
        Some(given) => remote_config::resolve_config_path(&given),
        None => project_default.clone(),
    };
    // From the project folder, `ax mcp remote serve` finds this file and port by itself.
    let short_serve = (config == project_default && port == remote_config::DEFAULT_PORT)
        .then(|| "ax mcp remote serve".to_string());
    let done = setup::init(&setup::InitOptions {
        config: &config,
        root: &path,
        project_id: project.as_deref(),
        public_url: public_url.as_deref(),
        key_id: &key_id,
        grant,
    })?;
    let serve = format!(
        "ax mcp remote serve --config {} --port {port}",
        quote_arg(&config.display().to_string())
    );
    let local_url = format!("http://127.0.0.1:{port}/projects/{}/mcp", done.project_id);
    if json {
        println!(
            "{}",
            serde_json::json!({
                "config": config,
                "project": done.project_id,
                "root": done.root,
                "public_url": done.public_url,
                "key_id": done.key.id,
                "grant": done.key.grant.as_str(),
                "token": done.key.token,
                "local_url": local_url,
                "public_urls": done.key.urls,
                "serve": serve,
                "serve_from_project": short_serve,
            })
        );
        return Ok(());
    }
    println!(
        "Created {} for project '{}' ({}).",
        config.display(),
        done.project_id,
        done.root.display()
    );
    println!();
    println!(
        "API key '{}' ({}). Shown once; the configuration keeps only its SHA-256:",
        done.key.id,
        done.key.grant.as_str()
    );
    println!("  {}", done.key.token);
    println!();
    println!("Start the server:");
    println!("  {serve}");
    if let Some(short) = &short_serve {
        println!("  (from {}: just `{short}`)", done.root.display());
    }
    println!();
    println!("Then connect ax-admin, or an IDE, with that key to:");
    println!("  {local_url}");
    if done.public_url != ax_mcp::remote::setup::LOCAL_PUBLIC_URL {
        for url in &done.key.urls {
            println!("  {url}  (through your tunnel or proxy)");
        }
    }
    println!();
    println!(
        "More keys: ax mcp remote key --config {}",
        quote_arg(&config.display().to_string())
    );
    Ok(())
}

/// Quote a path for a copy-paste command when it holds a space.
fn quote_arg(value: &str) -> String {
    if value.contains(char::is_whitespace) {
        format!("\"{value}\"")
    } else {
        value.to_string()
    }
}

pub fn run_remote_key(
    config: Option<PathBuf>,
    id: String,
    grant: String,
    projects: Vec<String>,
    json: bool,
) -> Result<(), String> {
    use ax_mcp::remote::keys;
    let grant: keys::Grant = grant.parse()?;
    let key = match &config {
        Some(path) => keys::add_to_config(path, &id, grant, &projects)?,
        None => keys::generate(&id, grant, &projects)?,
    };
    if json {
        println!(
            "{}",
            serde_json::json!({
                "id": key.id,
                "token": key.token,
                "sha256": key.sha256,
                "grant": key.grant.as_str(),
                "projects": key.projects,
                "urls": key.urls,
                "config": config,
                "added": config.is_some(),
            })
        );
        return Ok(());
    }
    println!("Token (shown once; ax stores only its SHA-256):");
    println!("  {}", key.token);
    println!("SHA-256:");
    println!("  {}", key.sha256);
    match &config {
        Some(path) => {
            println!(
                "Added API key '{}' ({}) to {} for: {}",
                key.id,
                key.grant.as_str(),
                path.display(),
                key.projects.join(", ")
            );
            println!("Restart `ax mcp remote serve` to load it. Connect ax-admin or an IDE with the token to:");
            for url in &key.urls {
                println!("  {url}");
            }
        }
        None => {
            let mut entry = key.entry();
            if entry.projects.is_empty() {
                entry.projects = vec!["PROJECT_ID".to_string()];
            }
            println!("Add this to \"api_keys\" in the remote MCP configuration, or pass --config to have it added:");
            println!(
                "{}",
                serde_json::to_string_pretty(&entry).map_err(|e| e.to_string())?
            );
        }
    }
    Ok(())
}
