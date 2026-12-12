//! `ax policy shared …`: shared global locations (a synced folder or a team
//! policy git repo) whose agents, skills and rules every project sees.

use ax_policy::shared_sources;

use crate::ui::{dim, info_line, ok_line, warn_line};

fn when(ms: Option<i64>) -> String {
    let Some(ms) = ms else { return "never".into() };
    let secs = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(ms)
        - ms)
        / 1000;
    match secs {
        s if s < 60 => "just now".into(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86_400),
    }
}

/// Register a location and say what it holds.
pub fn add(location: &str, name: Option<&str>) -> Result<(), String> {
    let s = shared_sources::add(location, name)?;
    let items = ax_policy::shared::scan_global(
        &s.path,
        &ax_policy::shared::Origin {
            route: "global".into(),
            source_id: Some(s.id.clone()),
            ..Default::default()
        },
    );
    println!(
        "{}",
        ok_line(format!(
            "Shared policy `{}` ({}) registered: {} item(s) in {}",
            s.name,
            s.kind,
            items.len(),
            s.path.display()
        ))
    );
    println!(
        "  {}",
        dim("AX Admin shows them under Shared on the Agents, Skills and Rules pages. Adopt one to use it in a project.")
    );
    Ok(())
}

pub fn list(json: bool) -> Result<(), String> {
    let sources = shared_sources::list();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&sources).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    if sources.is_empty() {
        println!(
            "{}",
            info_line("No shared policy locations. Add one with `ax policy shared add <folder or git address>`.")
        );
        return Ok(());
    }
    for s in sources {
        println!(
            "{}  {}  {}  synced {}{}",
            s.id,
            s.kind,
            s.remote
                .clone()
                .unwrap_or_else(|| s.path.display().to_string()),
            when(s.last_synced),
            s.last_error.map(|e| format!("  ({e})")).unwrap_or_default()
        );
    }
    Ok(())
}

pub fn remove(id: &str) -> Result<(), String> {
    let s = shared_sources::remove(id)?;
    println!(
        "{}",
        ok_line(format!(
            "Forgot `{}`. Its files stay in {}.",
            s.name,
            s.path.display()
        ))
    );
    Ok(())
}

pub fn sync(id: Option<&str>) -> Result<(), String> {
    let list = match id {
        Some(id) => vec![shared_sources::sync_one(id)?],
        None => shared_sources::sync(true),
    };
    for s in list {
        match s.last_error {
            Some(e) => eprintln!(
                "{}",
                warn_line(format!("{}: {e} (the last copy is still used)", s.name))
            ),
            None => println!("{}", ok_line(format!("{} synced", s.name))),
        }
    }
    Ok(())
}
