use ax_types::{NodeKind, SearchOptions};
use serde_json::json;

use crate::commands::resolve_project_root;
use crate::ui::{accent, dim, SpinnerGuard};

pub async fn run(
    text: String,
    kind: Option<String>,
    limit: Option<u32>,
    meaning: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(None);
    let trace = ax_usage::ToolTrace::begin(
        Some(&root),
        "ax_search",
        &json!({ "query": text, "limit": limit }),
    );
    let _spinner = SpinnerGuard::new(format!("Searching for \"{}\"...", text), json);
    let ax = match ax_core::Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            trace.finish_err(&e.to_string());
            return Err(e.to_string());
        }
    };
    let results = match ax
        .search_nodes(&text, &search_options(kind.as_deref(), limit)?)
        .await
    {
        Ok(r) => r,
        Err(e) => {
            trace.finish_err(&e.to_string());
            return Err(e.to_string());
        }
    };
    drop(_spinner);
    if meaning {
        return run_meaning(&ax, &text, limit, &results, json, trace).await;
    }
    let structured = serde_json::to_value(&results).unwrap_or(json!({}));
    if json {
        let out = serde_json::to_string_pretty(&results).unwrap_or_default();
        println!("{out}");
        trace.finish_ok(&out);
        crate::commands::stash_cli_graph("ax_search", &structured, &out);
    } else if results.is_empty() {
        let msg = "No matching symbols.";
        println!("{}", dim(msg));
        trace.finish_ok(msg);
        crate::commands::stash_cli_graph("ax_search", &structured, msg);
    } else {
        let mut lines = Vec::with_capacity(results.len());
        for r in &results {
            let line = format!(
                "{} {} {}:{}",
                accent(r.node.kind.as_str()),
                r.node.name,
                dim(&r.node.file_path),
                r.node.start_line
            );
            println!("{line}");
            lines.push(format!(
                "{} {} {}:{}",
                r.node.kind.as_str(),
                r.node.name,
                r.node.file_path,
                r.node.start_line
            ));
        }
        let text = lines.join("\n");
        trace.finish_ok(&text);
        crate::commands::stash_cli_graph("ax_search", &structured, &text);
    }
    Ok(())
}

/// Symbols the CLI embeds before a search by meaning; a later run embeds more.
const CLI_BACKFILL: usize = 400;

/// `ax query --meaning`: the word hits, then the hits by meaning (the same block as
/// `ax_search {semantic:true}`). Symbols without a vector are embedded first, a few
/// hundred per run, so the first runs on a large project see part of it.
async fn run_meaning(
    ax: &ax_core::Ax,
    text: &str,
    limit: Option<u32>,
    results: &[ax_types::SearchResult],
    json: bool,
    trace: ax_usage::ToolTrace,
) -> Result<(), String> {
    use ax_neural::semantic::{self, code};
    if let Some(spec) = semantic::search_active() {
        let _spinner = SpinnerGuard::new("Indexing symbols by meaning...".to_string(), json);
        let mut left = CLI_BACKFILL;
        while left > 0 {
            let n = code::backfill(ax.db_pool(), spec, left.min(code::BATCH * 4)).await?;
            if n == 0 {
                break;
            }
            left = left.saturating_sub(n);
        }
    }
    let mut out = json!({
        "text": ax_mcp_text(text, results),
        "results": results,
    });
    let limit = limit.unwrap_or(20).clamp(1, 100) as usize;
    ax_mcp::code_meaning::attach(ax, text, limit, &mut out).await;
    let printed = if json {
        serde_json::to_string_pretty(&out).unwrap_or_default()
    } else {
        out["text"].as_str().unwrap_or("").to_string()
    };
    println!("{}", printed.trim_end());
    trace.finish_ok(&printed);
    Ok(())
}

fn ax_mcp_text(query: &str, results: &[ax_types::SearchResult]) -> String {
    let mut out = format!("Search: {query} ({})\n", results.len());
    if results.is_empty() {
        out.push_str("(no matches)\n");
    }
    for r in results {
        let n = &r.node;
        out.push_str(&format!(
            "- {} — {}:{}-{} ({:?}) [score {:.2}]\n",
            n.qualified_name, n.file_path, n.start_line, n.end_line, n.kind, r.score
        ));
    }
    out
}

/// Search options for `ax query`; `--kind` limits the results to that node kind.
fn search_options(kind: Option<&str>, limit: Option<u32>) -> Result<SearchOptions, String> {
    let kinds = match kind {
        None => None,
        Some(name) => Some(vec![serde_json::from_value::<NodeKind>(json!(name))
            .map_err(|_| {
                format!("unknown node kind '{name}' (for example function, method, class, struct, file)")
            })?]),
    };
    Ok(SearchOptions {
        kinds,
        limit,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::search_options;
    use ax_types::NodeKind;

    #[test]
    fn kind_filters_the_search() {
        let opts = search_options(Some("function"), Some(5)).unwrap();
        assert_eq!(opts.kinds, Some(vec![NodeKind::Function]));
        assert_eq!(opts.limit, Some(5));
        assert!(search_options(None, None).unwrap().kinds.is_none());
        let error = search_options(Some("funcion"), None).unwrap_err();
        assert!(error.contains("funcion"), "{error}");
    }
}
