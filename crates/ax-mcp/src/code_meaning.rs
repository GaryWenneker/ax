//! Code search by meaning for `ax_search {semantic: true}` (AX Admin Search, `ax query
//! --meaning`), and the code actions of `ax_answer`: `terms` (a question in Dutch or English
//! as search terms for code names) and `code` (a short answer over the symbols found).
//!
//! Without an active embedding model `ax_search` stays exactly as it was; the `meaning`
//! block then says `available: false`.

use ax_neural::semantic::{self, code};
use ax_types::SearchResult;
use serde_json::{json, Value};

/// Adds the `meaning` block (and its lines in `text`) to an `ax_search` answer.
pub async fn attach(ax: &ax_core::Ax, query: &str, limit: usize, out: &mut Value) {
    let project = ax.project_root().display().to_string();
    let block = match code::search(ax.db_pool(), &project, query, limit).await {
        Ok(Some(found)) => {
            let mut results = Vec::new();
            for hit in &found.hits {
                if let Ok(Some(node)) = ax.get_node(&hit.id).await {
                    results.push(SearchResult {
                        node,
                        score: f64::from(hit.score),
                        highlights: None,
                    });
                }
            }
            let mut block = found.header_json();
            block["results"] = json!(results);
            block
        }
        Ok(None) => json!({
            "available": false,
            "reason": if semantic::embedder_built() {
                "no search-by-meaning model is on; run `ax model pull multilingual-e5-small --use`"
            } else {
                "this ax is built without the semantic feature"
            },
        }),
        Err(error) => json!({ "available": false, "error": error }),
    };
    let lines = meaning_text(&block);
    if let Some(text) = out.get_mut("text") {
        if let Some(s) = text.as_str() {
            *text = json!(format!("{}\n{lines}", s.trim_end()));
        }
    }
    out["meaning"] = block;
}

/// "By meaning (model, 120 of 400 symbols indexed):" and one line per hit, the same shape
/// as the word hits but marked `[meaning 0.84]`.
pub fn meaning_text(block: &Value) -> String {
    if block["available"] != true {
        let why = block["reason"]
            .as_str()
            .or(block["error"].as_str())
            .unwrap_or("off");
        return format!("By meaning: off ({why})\n");
    }
    let indexed = block["indexed"].as_i64().unwrap_or(0);
    let total = block["total"].as_i64().unwrap_or(0);
    let mut out = format!(
        "By meaning ({}, {indexed} of {total} symbols indexed{}):\n",
        block["modelName"].as_str().unwrap_or("model"),
        if block["indexing"] == true {
            ", indexing"
        } else {
            ""
        }
    );
    let results = block["results"].as_array().cloned().unwrap_or_default();
    if results.is_empty() {
        out.push_str("(no matches)\n");
    }
    for r in results {
        let n = &r["node"];
        out.push_str(&format!(
            "- {} — {}:{}-{} ({}) [meaning {:.2}]\n",
            n["qualifiedName"].as_str().unwrap_or(""),
            n["filePath"].as_str().unwrap_or(""),
            n["startLine"].as_i64().unwrap_or(0),
            n["endLine"].as_i64().unwrap_or(0),
            pascal(n["kind"].as_str().unwrap_or("")),
            r["score"].as_f64().unwrap_or(0.0),
        ));
    }
    out
}

/// "type_alias" → "TypeAlias", as the word hits write kinds.
fn pascal(kind: &str) -> String {
    kind.split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect::<String>())
                .unwrap_or_default()
        })
        .collect()
}

/// `ax_answer` `terms` {question} and `code` {question, symbols}: jobs read with `poll`.
pub fn answer_action(action: &str, args: &Value) -> Result<Value, String> {
    let can = if action == "terms" {
        semantic::answer_model::available().is_some()
    } else {
        semantic::answer_model::can_answer()
    };
    if !can {
        return Ok(json!({ "available": false, "text": "No answer model is on." }));
    }
    let question = args
        .get("question")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .ok_or("question required")?;
    let job = match action {
        "terms" => code::start_terms(question)?,
        _ => {
            let symbols = args
                .get("symbols")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            // A follow-up in a chat: its earlier turns, oldest first.
            let conversation = crate::answer_tool::earlier_turns(args);
            code::start_answer(question, &symbols, conversation)?
        }
    };
    Ok(json!({
        "available": true,
        "job": job,
        "text": format!("Started; poll with {{\"action\":\"poll\",\"job\":\"{job}\"}}."),
    }))
}

/// The terms a finished `terms` job wrote, for `poll`.
pub fn terms_of(text: &str) -> Vec<String> {
    code::parse_terms(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meaning_lines_are_marked_and_the_off_state_says_why() {
        let block = json!({
            "available": true, "modelName": "E5", "indexed": 3, "total": 9, "indexing": true,
            "results": [{"node": {"qualifiedName": "a.rs::verify", "filePath": "a.rs", "startLine": 1, "endLine": 4, "kind": "type_alias"}, "score": 0.8412}],
        });
        assert_eq!(
            meaning_text(&block),
            "By meaning (E5, 3 of 9 symbols indexed, indexing):\n- a.rs::verify — a.rs:1-4 (TypeAlias) [meaning 0.84]\n"
        );
        let off = json!({"available": false, "reason": "no model"});
        assert_eq!(meaning_text(&off), "By meaning: off (no model)\n");
        let none =
            json!({"available": true, "modelName": "E5", "indexed": 0, "total": 0, "results": []});
        assert!(meaning_text(&none).ends_with("(no matches)\n"));
    }
}
