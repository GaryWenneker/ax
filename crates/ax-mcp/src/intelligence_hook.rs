//! The one place preflight meets AX Intelligence. While intelligence or its
//! context capability is off, this changes nothing: the blocks stay as they
//! are and preflight's answer has no `intelligence` field.
//!
//! When it is on, the deterministic context plan removes optional blocks that
//! repeat another block or have nothing to do with the prompt. A required or
//! high-value block is never removed here. No model is called on this path.

use std::path::Path;

use ax_intelligence::capability::context::{self, BlockClass, Candidate};
use ax_usage::{ContextBlock, ContextClass};
use serde_json::{json, Value};

/// Apply the plan with the user configuration at `user_config`.
pub fn apply_with(
    user_config: &Path,
    root: &Path,
    prompt: &str,
    blocks: &mut Vec<ContextBlock>,
) -> Option<Value> {
    let loaded = ax_intelligence::config::load(Some(user_config), root);
    let on = loaded.config.enabled
        && loaded
            .config
            .capabilities
            .get("context")
            .is_some_and(|capability| capability.enabled);
    if !on {
        return None;
    }
    let candidates: Vec<Candidate> = blocks
        .iter()
        .map(|block| Candidate {
            id: block.id.clone(),
            kind: block.id.split(':').next().unwrap_or("").to_string(),
            class: match block.class {
                ContextClass::HardRequired => BlockClass::Mandatory,
                ContextClass::HighValue => BlockClass::HighValue,
                ContextClass::Optional => BlockClass::Optional,
            },
            data_class: None,
            path: None,
            text: block.text.clone(),
        })
        .collect();
    // No budget here: preflight's own budget still decides what fits.
    let plan = context::plan(prompt, &candidates, u64::MAX / 4);
    let removed: Vec<(String, &'static str)> = plan
        .dropped
        .iter()
        .filter(|(id, _)| {
            blocks
                .iter()
                .any(|block| &block.id == id && block.class == ContextClass::Optional)
        })
        .cloned()
        .collect();
    blocks.retain(|block| !removed.iter().any(|(id, _)| id == &block.id));
    Some(json!({
        "mode": "deterministic",
        "removed": removed.iter().map(|(id, reason)| json!({"id": id, "reason": reason})).collect::<Vec<_>>(),
        "missingContext": plan.missing,
        "conflicts": plan.conflicts.iter().map(|c| json!({"first": c.first, "second": c.second, "about": c.about})).collect::<Vec<_>>(),
    }))
}

/// Apply the plan with the user configuration of this machine.
pub fn apply(root: &Path, prompt: &str, blocks: &mut Vec<ContextBlock>) -> Option<Value> {
    let paths = ax_intelligence::dispatch::Paths::from_env()?;
    apply_with(&paths.user_config, root, prompt, blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(id: &str, class: ContextClass, text: &str) -> ContextBlock {
        ContextBlock {
            id: id.into(),
            class,
            text: text.into(),
        }
    }

    fn blocks() -> Vec<ContextBlock> {
        vec![
            block(
                "required",
                ContextClass::HardRequired,
                "CRITICAL: never log tokens.",
            ),
            block(
                "rule:auth",
                ContextClass::HighValue,
                "Badges are square outline chips.",
            ),
            block(
                "memories",
                ContextClass::Optional,
                "The login handler refreshes the session token.",
            ),
            block(
                "memories-copy",
                ContextClass::Optional,
                "The login handler refreshes the session token.",
            ),
            block(
                "block:index",
                ContextClass::Optional,
                "Index: 400 files, 9000 symbols.",
            ),
        ]
    }

    fn config(dir: &Path, value: Value) -> std::path::PathBuf {
        let path = dir.join("config.json");
        std::fs::write(&path, json!({ "intelligence": value }).to_string()).unwrap();
        path
    }

    #[test]
    fn a3_while_off_nothing_changes() {
        let dir = tempfile::tempdir().unwrap();
        let prompt = "fix the login handler session token";
        for value in [
            None,
            Some(json!({"enabled": false, "capabilities": {"context": {"enabled": true}}})),
            Some(json!({"enabled": true, "level": 1})),
            Some(
                json!({"enabled": true, "level": 1, "capabilities": {"context": {"enabled": false}}}),
            ),
            Some(json!("broken")),
        ] {
            let path = match &value {
                Some(value) => config(dir.path(), value.clone()),
                None => dir.path().join("missing.json"),
            };
            let mut changed = blocks();
            assert_eq!(
                apply_with(&path, dir.path(), prompt, &mut changed),
                None,
                "{value:?}"
            );
            assert_eq!(changed, blocks(), "{value:?}");
        }
    }

    #[test]
    fn i2_when_on_only_optional_blocks_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = config(
            dir.path(),
            json!({"enabled": true, "level": 1, "capabilities": {"context": {"enabled": true}}}),
        );
        let mut changed = blocks();
        let note = apply_with(
            &path,
            dir.path(),
            "fix the login handler session token",
            &mut changed,
        )
        .unwrap();
        let kept: Vec<&str> = changed.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(
            kept,
            ["required", "rule:auth", "memories"],
            "the copy and the unrelated index line go; the unrelated rule stays"
        );
        assert_eq!(
            note["removed"],
            json!([{"id": "memories-copy", "reason": "duplicate"}, {"id": "block:index", "reason": "not relevant"}])
        );
        assert_eq!(note["mode"], "deterministic");
    }
}
