use crate::commands::resolve_project_root;
use crate::ui::{dim, info_line, kv_line, ok_line, warn_line, SpinnerGuard};

pub async fn run(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    ax_usage::log_cli(Some(&root), "cmd=status start");
    let _spinner = SpinnerGuard::new("Loading index stats...", json);
    let ax = match ax_core::Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            ax_usage::log_cli(Some(&root), "cmd=status fail stage=open");
            return Err(e.to_string());
        }
    };
    let stats = ax.get_stats().await.map_err(|e| e.to_string())?;
    let last = ax.get_last_indexed_at().await.map_err(|e| e.to_string())?;
    let pending = ax.get_pending_files().await;
    drop(_spinner);
    ax_usage::log_cli(
        Some(&root),
        format!(
            "cmd=status ok nodes={} pending={}",
            stats.node_count,
            pending.len()
        ),
    );
    let incident = ax_core::database_incident_value(&root);
    let notice = ax_core::database_incident_notice(&root);
    let due = ax_utils::init_stamp::due(&root, env!("CARGO_PKG_VERSION"));
    if json {
        let (pending, pending_total) = ax_core::stats_format::listed_pending(&pending);
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "stats": stats,
                "lastIndexedAt": last,
                "pendingFiles": pending,
                "pendingFilesTotal": pending_total,
                "integrity": incident,
                "initDue": due.as_ref().map(|d| d.json()),
            }))
            .unwrap_or_default()
        );
    } else {
        let mut text = ax_core::stats_format::format_status_text(&stats, last, &pending);
        if let Some(note) = notice {
            text.push_str(&note);
        }
        print_colored_status(&text);
        if let Some(due) = &due {
            println!("{}", warn_line(crate::commands::welcome::due_line(due)));
        }
    }
    Ok(())
}

fn print_colored_status(text: &str) {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            println!("{}", info_line(rest));
        } else if let Some(rest) = line.strip_prefix("### ") {
            println!("{}", warn_line(rest));
        } else if let Some(rest) = line.strip_prefix("- ") {
            println!("  {}", dim(rest));
        } else if line.contains("up to date") {
            println!("{}", ok_line(line));
        } else if let Some((label, value)) = line.split_once(':') {
            if !label.contains(' ') || label.split(' ').count() <= 4 {
                println!("{}", kv_line(label, value.trim()));
                continue;
            }
            println!("{line}");
        } else if line.is_empty() {
            println!();
        } else {
            println!("{line}");
        }
    }
}
