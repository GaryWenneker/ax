//! Agent-facing rendering shared by stdio and embedded callers.
//! Selection and caching remain in their existing domain layers.
use ax_types::{GraphStats, PendingFile};
use serde_json::{json, Value};

pub fn model_text(value: &Value) -> String {
    for key in ["inject", "preview"] {
        if let Some(text) = value
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            return text.to_owned();
        }
    }
    if let Some(text) = value
        .pointer("/proposal/preview")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        return text.to_owned();
    }
    for key in ["text", "body", "markdown"] {
        if let Some(text) = value
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            return text.to_owned();
        }
    }
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return format!("Error: {error}");
    }
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        if let (Some(id), Some(instruction)) = (
            value.get("id").and_then(Value::as_str),
            value.get("instruction").and_then(Value::as_str),
        ) {
            // Similar-memory warnings stay actionable in text-only clients.
            let mut text = format!("{instruction}\nID: {id}");
            if let Some(similar) = value
                .get("similar")
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty())
            {
                text.push_str("\nSimilar memories:");
                for entry in similar {
                    let memory = entry.get("memory").unwrap_or(entry);
                    text.push_str(&format!(
                        "\n- {} — {}",
                        memory["id"].as_str().unwrap_or(""),
                        memory["title"].as_str().unwrap_or("")
                    ));
                }
            }
            return text;
        }
    }
    // Machine-first tools without a text projection retain their existing contract.
    value.to_string()
}

/// Remove only the formatter-owned policy envelope. Rule bodies are byte-for-byte intact.
pub fn policy_markdown(block: &str) -> String {
    if block.starts_with("<ax_policy ") {
        if let Some((_, body)) = block.split_once('\n') {
            if let Some(body) = body.strip_suffix("</ax_policy>\n") {
                return format!("Apply matched rules and skills before editing.\n\n{body}");
            }
        }
    }
    block.to_owned()
}

/// Details belong to ax_status; preflight needs freshness and actionable warnings.
pub fn index_context(stats: Option<&GraphStats>, pending: &[PendingFile]) -> String {
    let mut text = String::from("## Index\n\n");
    match stats {
        Some(stats) => {
            text.push_str(&format!(
                "{} files; {} nodes; {} edges.",
                stats.file_count, stats.node_count, stats.edge_count
            ));
            if let Some(warning) = ax_core::stats_format::source_store_warning(stats) {
                text.push_str(&format!("\n{warning}"));
            }
        }
        // Not counted yet (a large index is counted in the background).
        None if pending.is_empty() => return String::new(),
        None => text.push_str("Counts are being refreshed; `ax_status` has them."),
    }
    if !pending.is_empty() {
        text.push_str(&format!(
            "\n{} files pending sync; call `ax_status` for details.",
            pending.len()
        ));
        for file in pending.iter().take(8) {
            text.push_str(&format!("\n- {}", file.path));
        }
    }
    text.push('\n');
    text
}

/// Strip an envelope only on a freshly generated auxiliary block, never on arbitrary user text.
pub fn generated_markdown(block: &str, tag: &str, heading: &str) -> String {
    if block.starts_with(&format!("<{tag}")) {
        if let Some((_, body)) = block.split_once('>') {
            if let Some(body) = body.trim_end().strip_suffix(&format!("</{tag}>")) {
                return format!("## {heading}\n\n{}", body.trim());
            }
        }
    }
    block.to_owned()
}

/// Title and body of a memory as the person said them. A turn stored with its
/// envelope (`<relay …>`, `<task-notification>`, `<agent-message …>`) shows the tag
/// line as title and the coordinator's boilerplate as summary, which tells the agent
/// nothing about whether the hit is the one it needs.
pub fn spoken_memory(title: &str, body: &str) -> (String, String) {
    if !body.trim_start().starts_with('<') && !title.trim_start().starts_with('<') {
        return (title.to_string(), body.to_string());
    }
    let spoken = ax_usage::envelope::unwrap(body).text;
    if spoken.trim().is_empty() {
        return (title.to_string(), body.to_string());
    }
    let title = if title.trim_start().starts_with('<') {
        ax_usage::envelope::cut_at_word(spoken.lines().next().unwrap_or(""), 80)
    } else {
        title.to_string()
    };
    (title, spoken)
}

pub fn memory_results(matches: &[ax_memory::MemoryMatch]) -> String {
    let mut text =
        String::from("## Relevant memories\n\nUse `ax_recall` with `id` for full content.\n");
    for m in matches {
        let (title, body) = spoken_memory(&m.memory.title, &m.memory.body);
        let summary: String = body.chars().take(240).collect();
        text.push_str(&format!(
            "\n- {} [{}] {} — {}{}\n",
            m.memory.id,
            m.memory.kind,
            title.replace('\n', " "),
            summary.replace('\n', " "),
            if body.chars().count() > 240 {
                "… (full content available by ID)"
            } else {
                ""
            }
        ));
        if !m.memory.files.is_empty() {
            let shown: Vec<&str> = m
                .memory
                .files
                .iter()
                .take(RECALL_FILES_SHOWN)
                .map(String::as_str)
                .collect();
            let more = m.memory.files.len().saturating_sub(RECALL_FILES_SHOWN);
            text.push_str(&format!("  Files: {}", shown.join(", ")));
            if more > 0 {
                text.push_str(&format!(" (+{more} more, full list by ID)"));
            }
            text.push('\n');
        }
    }
    text
}

/// Files listed under one recalled memory; `ax_recall` with `id` lists them all.
/// A turn that touched 200 files put 11 KB into one recall on 2026-12-13.
const RECALL_FILES_SHOWN: usize = 8;

pub fn recall_metadata(value: &Value) -> Value {
    let entries: Vec<Value> = value
        .get("matches")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|entry| {
            // A `MemoryMatch` serialises its memory flattened: the memory's own
            // fields sit beside `score` (`#[serde(flatten)]`, P15-R06-F1). An
            // older nested `{"memory":{..},"score":..}` shape is still read.
            let memory = entry.get("memory").unwrap_or(entry);
            let field = |key: &str| entry.get(key).or_else(|| memory.get(key));
            let mut meta = json!({
                "id": memory.get("id"),
                "kind": memory.get("kind"),
                "score": entry.get("score"),
                "files": memory.get("files"),
                "source": memory.get("source"),
                "sessionId": field("sessionId"),
                "turnId": field("turnId"),
                "title": field("title"),
                "createdAt": field("createdAt").or_else(|| memory.get("created_at")),
                "signals": entry.get("why").and_then(|w| w.get("signals")),
            });
            if let Some(obj) = meta.as_object_mut() {
                obj.retain(|_, v| !v.is_null());
            }
            meta
        })
        .collect();
    // A count (`countText`) is the whole answer.
    if let Some(count) = value.get("count") {
        return json!({ "count": count });
    }
    let mut meta = json!({"matches":entries});
    // P12.E routing metadata, when routing answered (P12-R07 F09).
    if let Some(providers) = value.get("providers").filter(|v| !v.is_null()) {
        meta["providers"] = providers.clone();
    }
    meta
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_relayed_turn_shows_the_persons_words() {
        let body = "<relay from=\"coordinator\" session=\"s\" current-time=\"t\">\n  The messages below are picked by the coordinator session.\n  <cited id=\"c\" author=\"user\" name=\"Gary\" at=\"t\" where=\"timeline\">\n      Ik wil minstens twee screenshots per twee alinea's.\n  </cited>\n</relay>";
        let (title, text) = spoken_memory(
            "<relay from=\"coordinator\" session=\"s\" current-tim",
            body,
        );
        assert_eq!(title, "Ik wil minstens twee screenshots per twee alinea's.");
        assert!(text.starts_with("Ik wil minstens twee screenshots"));
        let (title, text) = spoken_memory("Fix the cache", "Plain body");
        assert_eq!(
            (title.as_str(), text.as_str()),
            ("Fix the cache", "Plain body")
        );
    }

    #[test]
    fn recall_lists_at_most_eight_files_per_memory() {
        let memory = ax_memory::types::MemoryRow {
            id: "t1".into(),
            kind: "turn".into(),
            title: "turn".into(),
            body: "body".into(),
            tags: vec![],
            files: (0..30).map(|i| format!("src/f{i}.rs")).collect(),
            confidence: 1.0,
            source: "turn-hook".into(),
            enabled: true,
            created_at: 0,
            updated_at: 0,
            tier: "t1".into(),
        };
        let text = memory_results(&[ax_memory::MemoryMatch {
            memory,
            score: 1.0,
            why: None,
        }]);
        assert!(
            text.contains("src/f7.rs (+22 more, full list by ID)"),
            "{text}"
        );
        assert!(!text.contains("src/f8.rs"));
    }
    #[test]
    fn policy_bodies_and_embedded_markup_are_preserved() {
        let body = "## Rules\nNever omit exceptions. <ax_policy>example</ax_policy>\n";
        let text = policy_markdown(&format!(
            "<ax_policy note=\"matched\">\n{body}</ax_policy>\n"
        ));
        assert!(text.contains(body));
        assert!(!text.starts_with('<'));
    }
    #[test]
    fn errors_and_reports_are_readable_without_json_wrapping() {
        assert_eq!(
            model_text(&json!({"error":"not found"})),
            "Error: not found"
        );
        assert_eq!(model_text(&json!({"markdown":"# Report"})), "# Report");
    }
    #[test]
    fn recall_metadata_keeps_provenance_without_repeating_bodies() {
        let meta = recall_metadata(
            &json!({"matches":[{"score":0.9,"memory":{"id":"m1","body":"large body","source":"mcp","files":["a.rs"]}}]}),
        );
        assert_eq!(meta["matches"][0]["id"], "m1");
        assert!(!meta.to_string().contains("large body"));
        assert!(meta.get("providers").is_none());
    }

    fn sample_match() -> ax_memory::MemoryMatch {
        ax_memory::MemoryMatch {
            memory: ax_memory::types::MemoryRow {
                id: "m1".into(),
                kind: "decision".into(),
                title: "Use the flattened shape".into(),
                body: "large body".into(),
                tags: vec![],
                files: vec!["a.rs".into()],
                confidence: 1.0,
                source: "mcp".into(),
                enabled: true,
                created_at: 42,
                updated_at: 42,
                tier: "t1".into(),
            },
            score: 0.9,
            why: None,
        }
    }

    /// P15-R06-F1: a real `MemoryMatch` serialises flattened, and the lean
    /// projection still carries its id, kind, files and source.
    #[test]
    fn recall_metadata_reads_a_serialised_memory_match() {
        let mut entry = serde_json::to_value(sample_match()).unwrap();
        assert!(entry.get("memory").is_none(), "MemoryMatch is flattened");
        // The `ax_recall` reply adds the title, time and origin beside it.
        entry["createdAt"] = json!(42);
        entry["sessionId"] = json!("s1");
        entry["turnId"] = json!("t1");
        let meta = recall_metadata(&json!({ "matches": [entry] }));
        let first = &meta["matches"][0];
        assert_eq!(first["id"], "m1");
        assert_eq!(first["kind"], "decision");
        assert_eq!(first["source"], "mcp");
        assert_eq!(first["files"], json!(["a.rs"]));
        assert_eq!(first["score"], 0.9);
        assert_eq!(first["title"], "Use the flattened shape");
        assert_eq!(first["createdAt"], 42);
        assert_eq!(first["sessionId"], "s1");
        assert_eq!(first["turnId"], "t1");
        assert!(!meta.to_string().contains("large body"));
    }

    /// A bare serialised `MemoryMatch` (no reply additions) keeps its title
    /// and time from the memory's own fields.
    #[test]
    fn recall_metadata_falls_back_to_the_memorys_own_title_and_time() {
        let entry = serde_json::to_value(sample_match()).unwrap();
        let meta = recall_metadata(&json!({ "matches": [entry] }));
        assert_eq!(meta["matches"][0]["title"], "Use the flattened shape");
        assert_eq!(meta["matches"][0]["createdAt"], 42);
    }

    /// P12-R07 F09: the routing metadata survives the lean projection.
    #[test]
    fn recall_metadata_keeps_the_routing_providers() {
        let providers = json!({"order":["hybrid","lexical"],"fallback":false,"latencyMs":3});
        let meta = recall_metadata(&json!({"matches":[],"providers":providers}));
        assert_eq!(meta["providers"], providers);
    }
}
