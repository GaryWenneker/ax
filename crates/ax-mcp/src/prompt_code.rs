//! "Code named in the prompt": where the symbols and files a prompt names live.
//!
//! The preflight quality eval showed the agent fetching, right after
//! preflight, the code its prompt named (`plan_history`, `ax statusline`,
//! `crates/ax-usage/src/topic_search.rs`), while preflight had spent its
//! budget on rule bodies. This block is a short map from each named symbol or
//! file to its place in the index: a few lines, no source, so the agent can go
//! to `ax_node` / Read directly instead of searching first: exact name matches
//! first, then (with a search-by-meaning model on and the symbols embedded) the
//! symbols closest in meaning to the prompt. Preflight never starts embedding
//! a project; it only ranks the vectors that are there.

use std::collections::BTreeSet;
use std::sync::OnceLock;
use std::time::Duration;

use ax_db::queries::{one_part_per_namespace, IS_NAMESPACE};

/// Lines in the block, at most.
pub const MAX_LINES: usize = 8;
/// Names looked up, at most.
const MAX_NAMES: usize = 8;
/// Places listed for one name (a name defined in several files).
const PER_NAME: usize = 2;
/// The exact lookup, at most: preflight answers without its lines after this.
pub const BUDGET: Duration = Duration::from_millis(400);
/// The ranking by meaning, at most (embedding the prompt and a vector scan).
pub const MEANING_BUDGET: Duration = Duration::from_millis(700);
/// Symbols listed by meaning, at most.
const MEANING_LINES: usize = 5;

fn re(pattern: &'static str, cell: &'static OnceLock<regex::Regex>) -> &'static regex::Regex {
    cell.get_or_init(|| regex::Regex::new(pattern).expect("prompt_code regex"))
}

/// The names a prompt gives in code form: `snake_case`, `camelCase`,
/// `PascalCase` with two humps, words in backticks, and file names or paths
/// with an extension.
pub fn named(prompt: &str) -> (Vec<String>, Vec<String>) {
    static TICKS: OnceLock<regex::Regex> = OnceLock::new();
    static FILE: OnceLock<regex::Regex> = OnceLock::new();
    let mut symbols: Vec<String> = ax_context::extract_code_tokens(prompt);
    for cap in re(r"`([^`\n]{3,80})`", &TICKS).captures_iter(prompt) {
        for word in cap[1].split(|c: char| !(c.is_alphanumeric() || c == '_')) {
            if word.len() >= 4 && word.chars().any(|c| c.is_ascii_lowercase()) {
                symbols.push(word.to_string());
            }
        }
    }
    let files: Vec<String> = re(
        r"\b((?:[\w.-]+/)*[\w-]+\.(?:rs|ts|tsx|js|jsx|py|go|java|kt|cs|rb|php|swift|toml|sql|mdc))\b",
        &FILE,
    )
    .captures_iter(prompt)
    .map(|c| c[1].to_string())
    .collect();
    let mut seen = BTreeSet::new();
    symbols.retain(|s| s.len() >= 4 && seen.insert(s.clone()));
    let mut seen = BTreeSet::new();
    let files = files
        .into_iter()
        .filter(|f| seen.insert(f.clone()))
        .collect();
    (symbols, files)
}

/// The block for `prompt`, or `None` when it names nothing the index holds.
pub async fn block(pool: &sqlx::SqlitePool, prompt: &str) -> Option<String> {
    let (symbols, files) = named(prompt);
    let lookup = async {
        let mut lines = Vec::new();
        for file in files.iter().take(MAX_NAMES) {
            let like = format!("%{}", file.replace('%', "").replace('_', "\\_"));
            let paths: Vec<String> = sqlx::query_scalar(
                "SELECT path FROM files WHERE path LIKE ?1 ESCAPE '\\' ORDER BY length(path) LIMIT ?2",
            )
            .bind(&like)
            .bind(PER_NAME as i64)
            .fetch_all(pool)
            .await
            .unwrap_or_default();
            for path in paths {
                lines.push(format!("- `{file}` — {path}"));
            }
        }
        for name in symbols.iter().take(MAX_NAMES) {
            // Exact names only, on the `nodes(name)` index; the shortest path
            // first (the checkout before its copies). A namespace comes last,
            // and once: the project's own name is often one.
            let rows: Vec<(String, i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT file_path, start_line, kind FROM nodes n WHERE name = ?1 AND {}
                 ORDER BY {IS_NAMESPACE}, length(file_path), start_line LIMIT 12",
                one_part_per_namespace("")
            )))
            .bind(name)
            .fetch_all(pool)
            .await
            .unwrap_or_default();
            let mut places = BTreeSet::new();
            for (path, line, kind) in rows {
                if places.len() >= PER_NAME {
                    break;
                }
                if places.insert(path.clone()) {
                    lines.push(format!("- `{name}` — {path}:{line} ({kind})"));
                }
            }
        }
        lines
    };
    let mut lines = if symbols.is_empty() && files.is_empty() {
        Vec::new()
    } else {
        tokio::time::timeout(BUDGET, lookup)
            .await
            .unwrap_or_default()
    };
    lines.truncate(MAX_LINES);
    let meaning = tokio::time::timeout(MEANING_BUDGET, by_meaning(pool, prompt))
        .await
        .unwrap_or_default();
    let meaning: Vec<String> = meaning
        .into_iter()
        .filter(|line| {
            !lines
                .iter()
                .any(|l| l.contains(line.split(" — ").nth(1).unwrap_or("-")))
        })
        .collect();
    if lines.is_empty() && meaning.is_empty() {
        return None;
    }
    let mut text = String::from("## Code for this prompt\n\n");
    if !lines.is_empty() {
        text.push_str("Named in the prompt:\n");
        text.push_str(&lines.join("\n"));
        text.push('\n');
    }
    if !meaning.is_empty() {
        if !lines.is_empty() {
            text.push('\n');
        }
        text.push_str("Closest in meaning (search-by-meaning model; a lead, not a match):\n");
        text.push_str(&meaning.join("\n"));
        text.push('\n');
    }
    text.push_str(
        "\nOpen with `ax_node` (symbol) or `ax_explore`; no need to search for these first.",
    );
    Some(text)
}

/// Symbols closest in meaning to `prompt`, one line each; empty without a
/// model on or without stored vectors.
async fn by_meaning(pool: &sqlx::SqlitePool, prompt: &str) -> Vec<String> {
    use ax_neural::semantic::{self, code};
    let Some(spec) = semantic::search_active() else {
        return Vec::new();
    };
    let query: String = prompt.chars().take(1_000).collect();
    let Ok(Ok(q)) = tokio::task::spawn_blocking(move || semantic::embed_query(spec, &query)).await
    else {
        return Vec::new();
    };
    let Ok(hits) = code::rank(pool, spec.id, spec.min_score - 0.04, &q, MEANING_LINES * 3).await
    else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    let mut files = BTreeSet::new();
    for hit in hits {
        let row: Option<(String, String, String, i64)> =
            sqlx::query_as("SELECT name, kind, file_path, start_line FROM nodes WHERE id = ?1")
                .bind(&hit.id)
                .fetch_optional(pool)
                .await
                .ok()
                .flatten();
        let Some((name, kind, path, line)) = row else {
            continue;
        };
        // One symbol per file: the files are the lead.
        if files.insert(path.clone()) {
            lines.push(format!("- `{name}` — {path}:{line} ({kind})"));
        }
        if lines.len() >= MEANING_LINES {
            break;
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_symbols_backticks_and_files() {
        let (symbols, files) = named(
            "Fix plan_history in `ax statusline`; see crates/ax-usage/src/topic_search.rs and QualityRow. Ok?",
        );
        assert!(symbols.contains(&"plan_history".to_string()), "{symbols:?}");
        assert!(symbols.contains(&"statusline".to_string()), "{symbols:?}");
        assert!(symbols.contains(&"QualityRow".to_string()), "{symbols:?}");
        assert!(
            !symbols.iter().any(|s| s == "Ok" || s == "Fix"),
            "{symbols:?}"
        );
        assert_eq!(
            files,
            vec!["crates/ax-usage/src/topic_search.rs".to_string()]
        );
    }

    /// Every file opens the namespace again, so its name alone would fill the block.
    #[tokio::test]
    async fn a_namespace_has_one_line_and_leaves_it_to_a_type_with_its_name() {
        let root = tempfile::tempdir().unwrap();
        let db = ax_db::Database::open(&root.path().join("ax.db"))
            .await
            .unwrap();
        for (kind, name, path) in [
            ("module", "Shop", "src/Order.cs"),
            ("module", "Shop", "src/Refund.cs"),
            ("module", "Shop", "src/Invoice.cs"),
            ("module", "Chaos", "a/B.cs"),
            ("class", "Chaos", "src/docs/Chaos.Index.cs"),
            ("class", "Chaos", "src/docs/Chaos.Latency.cs"),
        ] {
            sqlx::query(
                "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language,
                    start_line, end_line, start_column, end_column, updated_at)
                 VALUES (?1 || ?2, ?3, ?1, ?1, ?2, 'csharp', 1, 9, 0, 0, 0)",
            )
            .bind(name)
            .bind(path)
            .bind(kind)
            .execute(db.pool())
            .await
            .unwrap();
        }
        let text = block(db.pool(), "What do `Shop` and `Chaos` do?")
            .await
            .unwrap();
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("- ")).collect();
        assert_eq!(
            lines,
            [
                "- `Shop` — src/Order.cs:1 (module)",
                "- `Chaos` — src/docs/Chaos.Index.cs:1 (class)",
                "- `Chaos` — src/docs/Chaos.Latency.cs:1 (class)",
            ]
        );
        db.close().await;
    }

    #[test]
    fn plain_language_names_nothing() {
        let (symbols, files) = named("Wat is het weer morgen? Maak de lijst sneller.");
        assert!(
            symbols.is_empty() && files.is_empty(),
            "{symbols:?} {files:?}"
        );
    }
}
