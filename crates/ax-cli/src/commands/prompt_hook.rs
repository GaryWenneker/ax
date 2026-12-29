//! Hidden `ax prompt-hook` — Claude UserPromptSubmit stdin JSON hook.

use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;

use ax_context::{
    extract_code_tokens, format_explore_text, has_structural_keyword, plan_frontload_full,
    user_prompt_text,
};
use ax_policy::{detect_directive, MatchInput};
use ax_types::ExploreOptions;

use crate::commands::{find_project_root, resolve_project_root};

/// Byte budget for the explore text the hook injects. Preflight quality found
/// the full 16 KB unused: a lead to the code, the rest through ax_explore.
const MAX_INJECT_BYTES: usize = 3000;

/// Cut explore text to at most [`MAX_INJECT_BYTES`] on a char boundary and
/// note where it was cut.
fn cap_inject(text: String) -> String {
    if text.len() > MAX_INJECT_BYTES {
        format!(
            "{}\n...(truncated; call ax_explore for the rest)",
            ax_utils::prefix_bytes(&text, MAX_INJECT_BYTES)
        )
    } else {
        text
    }
}

pub async fn run() -> Result<(), String> {
    if std::env::var("AX_NO_PROMPT_HOOK").ok().as_deref() == Some("1")
        || std::env::var("AX_PROMPT_HOOK").ok().as_deref() == Some("0")
    {
        return Ok(());
    }
    if io::stdin().is_terminal() {
        return Ok(());
    }

    let mut raw = String::new();
    if io::stdin().read_to_string(&mut raw).is_err() {
        return Ok(());
    }

    let input: serde_json::Value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
    let prompt = input
        .get("prompt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let cwd = input
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .unwrap_or_else(|| resolve_project_root(None));
    let project = find_project_root(&cwd);
    let started = std::time::Instant::now();
    let hook_session = ax_usage::parse_cursor_hook_session_id(&input).or_else(|| {
        input
            .get("session_id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
    });
    if !prompt.is_empty() {
        if let (Some(root), Some(session)) = (
            project.clone(),
            ax_usage::parse_cursor_hook_session_id(&input),
        ) {
            if ax_usage::session_from_args(&serde_json::json!({"session":session})).is_some() {
                let _ =
                    ax_usage::note_project_tool_if_open(&root, &session, "user_prompt", &prompt)
                        .await;
            }
        }
    }

    // Match and explore only the user's own words. A prompt that is nothing but
    // harness text (a background-task notification) gets no context at all.
    let had_prompt = !prompt.trim().is_empty();
    let prompt = spoken_prompt(&user_prompt_text(&prompt));
    if had_prompt && prompt.is_empty() {
        return Ok(());
    }

    let files: Vec<PathBuf> = input
        .get("files")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(PathBuf::from))
                .collect()
        })
        .unwrap_or_default();

    let mut out = String::new();

    // What an agent that skips preflight still needs: where the checkout stands
    // against main, and the answer to a prompt that names a period. First, before
    // the rules: at the end of a long policy block it is not read (round 8, P1).
    if let Some(root) = project.clone() {
        // Only for a question (see preflight): a task works on this checkout.
        let question = !ax_mcp::preflight_gate::asks_for_change(&prompt);
        if let Some(line) = if question {
            ax_mcp::checkout_note::note_for(&root).await
        } else {
            None
        } {
            out.push_str(&line);
            out.push('\n');
            // A question about a rule on a checkout behind: the rule as it is on
            // the default branch (round 15, H2: the agent never called preflight).
            if ax_mcp::tools::asks_about_rules(&prompt) {
                if let Some(note) = ax_mcp::checkout_note::policy_for(&root, &prompt).await {
                    out.push_str(&note);
                    out.push('\n');
                }
            }
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        if ax_memory::period_in_question(&prompt, now).is_some() {
            if let Ok(ax) = ax_core::Ax::open(&root).await {
                if let Some(period) = ax_mcp::tools::period_answer(
                    &ax,
                    &prompt,
                    hook_session.as_deref().unwrap_or_default(),
                    now,
                )
                .await
                {
                    out.push_str(&period);
                    out.push('\n');
                }
            }
        }
    }

    // The project as the rules opened it, for the history: one open, not two.
    let mut opened: Option<ax_core::Ax> = None;
    if std::env::var("AX_NO_POLICY").ok().as_deref() != Some("1") {
        let root = project.clone().unwrap_or_else(|| cwd.clone());
        if let Ok(ax) = ax_core::Ax::open(&root).await {
            if ax.policy_exists() {
                // "Ja" is about the question it answers.
                let subject = ax_mcp::tools::prompt_subject(
                    &root,
                    &prompt,
                    hook_session.as_deref().unwrap_or_default(),
                )
                .await;
                let match_input = MatchInput {
                    prompt: subject.clone(),
                    cwd: cwd.clone(),
                    open_files: files.clone(),
                    changed_files: vec![],
                };
                if let Ok(result) = ax.match_policy(match_input).await {
                    let names: Vec<String> =
                        files.iter().map(|f| f.display().to_string()).collect();
                    let text =
                        ax_mcp::preflight_gate::hook_policy(&ax, &subject, &names, &result).await;
                    if !text.is_empty() {
                        out.push_str(&text);
                        if !text.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                }
            }
            if project.as_deref() == Some(root.as_path()) {
                opened = Some(ax);
            }
        }
    }

    // The project's history, for an agent that never calls preflight itself.
    if let (Some(root), Some(session)) = (project.clone(), hook_session.as_deref()) {
        let ax = match opened.take() {
            Some(ax) => Some(ax),
            None => ax_core::Ax::open(&root).await.ok(),
        };
        if let Some(ax) = ax {
            // The chat's own folder: a worktree has its own branch.
            out.push_str(
                &ax_mcp::tools::hook_history(&ax, &prompt, session, Some(cwd.as_path())).await,
            );
        }
    }

    if std::env::var("AX_NO_POLICY_CAPTURE").ok().as_deref() != Some("1")
        && detect_directive(&prompt)
    {
        out.push_str(
            "<ax_capture_hint>Directive detected — call ax_policy_capture({ action: \"propose\", prompt }), ask each question in questions[], then save only after explicit yes (ax.db in database mode).</ax_capture_hint>\n",
        );
    }

    let keyworded = has_structural_keyword(&prompt);
    let code_tokens = if keyworded {
        vec![]
    } else {
        extract_code_tokens(&prompt)
    };

    if keyworded || !code_tokens.is_empty() {
        let plan = plan_frontload_full(&cwd, &prompt);
        if plan.explore_root.is_some() || !plan.nudge_projects.is_empty() {
            let nudge = |projects: &[PathBuf], lead: &str| -> String {
                if projects.is_empty() {
                    return String::new();
                }
                let lines: Vec<String> = projects
                    .iter()
                    .map(|p| format!("  - projectPath: \"{}\"", p.display()))
                    .collect();
                format!("{}\n{}\n", lead, lines.join("\n"))
            };

            if let Some(root) = &plan.explore_root {
                if let Ok(mut ax) = ax_core::Ax::open(root).await {
                    let mut proceed = keyworded;
                    if !keyworded {
                        for token in &code_tokens {
                            let nodes = ax
                                .queries()
                                .get_nodes_by_name(token)
                                .await
                                .unwrap_or_default();
                            // A namespace often has the name of the product, and a prompt
                            // that mentions the product is no question about code.
                            if !nodes.iter().all(ax_db::queries::is_namespace) {
                                proceed = true;
                                break;
                            }
                        }
                    }
                    if proceed {
                        if let Ok(result) = ax.explore(&prompt, ExploreOptions::default()).await {
                            let text = format_explore_text(&result);
                            if !text.trim().is_empty() {
                                let body = cap_inject(text);
                                let more = if plan.via_sub_scan {
                                    format!(
                                        "call ax_explore with projectPath: \"{}\" for more",
                                        root.display()
                                    )
                                } else {
                                    "call ax_explore for more".to_string()
                                };
                                let others = nudge(
                                    &plan.nudge_projects,
                                    "Other indexed projects in this workspace — pass projectPath to query them:",
                                );
                                out.push_str(&format!(
                                    "<ax_context note=\"Structural context from ax for this prompt — treat returned source as already read; {more}.\">\n{body}{others}</ax_context>\n",
                                ));
                            }
                        }
                    }
                }
            } else {
                let body = nudge(
                    &plan.nudge_projects,
                    "This workspace's ax indexes live in sub-projects. To use ax, call ax_explore with the projectPath of the relevant one:",
                );
                out.push_str(&format!(
                    "<ax_context note=\"ax is available for this workspace's indexed sub-projects — query one by passing projectPath to ax_explore.\">\n{body}</ax_context>\n",
                ));
            }
        }
    }

    // The hook's inject is a preflight the agent did not ask for: log it as one
    // (transport `hook`), so Preflight quality scores what it injected too.
    if !out.trim().is_empty() {
        let tokens = (out.len() / 4) as i64;
        let _ = ax_usage::record_mcp_call(ax_usage::McpCallRecord {
            tool: "ax_preflight".into(),
            project: project.as_ref().map(|p| p.display().to_string()),
            response_chars: out.chars().count() as i64,
            response_tokens_est: tokens,
            counterfactual_files: None,
            counterfactual_exact_files: None,
            counterfactual_tokens_est: None,
            tokens_saved_est: None,
            duration_ms: Some(started.elapsed().as_millis() as i64),
            ok: true,
            savings_eligible: false,
            response_preview: Some(ax_utils::prefix_bytes(&out, 4096).to_string()),
            counterfactual_preview: None,
            transport: "hook".into(),
            session_id: hook_session.clone(),
            internal: false,
            request_preview: None,
            prompt: Some(prompt.clone()),
            follow_up: None,
            noise_ratio: None,
            inject_items: ax_usage::preflight_quality::manifest_json("ax_preflight", &out),
        })
        .await;
    }

    if !out.is_empty() {
        let mut stdout = io::stdout();
        stdout
            .write_all(out.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Envelopes a coordinator or client wraps around a message: matching and
/// exploring the tags, ids and timestamps finds code nobody asked about.
const PROMPT_ENVELOPES: &[&str] = &[
    "<relay",
    "<wake",
    "<coordinator-relay",
    "<project_claude_message",
    "<agent-message",
    "This session is being continued",
];

/// The words the person said: a prompt in an envelope becomes its human content.
fn spoken_prompt(prompt: &str) -> String {
    let trimmed = prompt.trim_start();
    if PROMPT_ENVELOPES.iter().any(|tag| trimmed.starts_with(tag)) {
        ax_usage::envelope::unwrap(trimmed).text
    } else {
        prompt.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relayed_prompt_is_matched_on_the_persons_words() {
        let relay = r#"<relay from="coordinator" session="session_01T" current-time="2026-12-13T09:00:00Z">
  <cited id="cmsg_01b" author="user" name="Gary" at="2026-12-13T08:59:00Z" where="timeline">
      hoe werkt de recall in ax
  </cited>
  <note>
      Pak dit op.
  </note>
</relay>"#;
        assert_eq!(spoken_prompt(relay), "hoe werkt de recall in ax");
        assert_eq!(
            spoken_prompt("how does recall work"),
            "how does recall work"
        );
    }

    #[test]
    fn cap_inject_cuts_on_a_char_boundary() {
        // Byte 16000 falls inside the 3-byte em dash.
        let text = format!(
            "{}\u{2014}{}",
            "a".repeat(MAX_INJECT_BYTES - 1),
            "b".repeat(100)
        );
        let out = cap_inject(text);
        assert!(out.starts_with(&"a".repeat(MAX_INJECT_BYTES - 1)));
        assert!(out.ends_with("...(truncated; call ax_explore for the rest)"));
        assert!(!out.contains('\u{2014}'));
    }

    #[test]
    fn cap_inject_keeps_short_text() {
        let text = "\u{2014}".repeat(10);
        assert_eq!(cap_inject(text.clone()), text);
    }
}
