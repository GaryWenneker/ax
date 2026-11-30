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
