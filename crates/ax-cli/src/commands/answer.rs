//! `ax answer "question"` — a short written answer from ax's local answer model, streamed
//! to the terminal. ax finds the history and memories first (the same as `ax_answer`
//! without context), the model only words them. Without an answer model it says how to
//! get one.

use std::io::Write;

use ax_neural::semantic::{self, answer_model};
use serde_json::json;

use crate::commands::resolve_project_root;

pub async fn run(question: &str, path: Option<&str>, json: bool) -> Result<(), String> {
    let question = question.trim();
    if question.is_empty() {
        return Err("ask a question, e.g. ax answer \"what did I do yesterday?\"".into());
    }
    if answer_model::available().is_none() {
        let hint = if answer_model::built() {
            format!(
                "No answer model is on. Get one with: ax model pull {} --use",
                semantic::recommended_of(semantic::ModelKind::Generative).id
            )
        } else {
            "This ax is built without the answer feature.".to_string()
        };
        if json {
            println!("{}", json!({ "available": false, "note": hint }));
            return Ok(());
        }
        return Err(hint);
    }
    let root = resolve_project_root(path.map(str::to_string));
    let started = crate::commands::preflight::invoke_shared_tool(
        &root,
        "ax_answer",
        json!({ "action": "start", "question": question }),
    )
    .await?;
    let job = started["job"]
        .as_str()
        .ok_or("the answer model did not start")?
        .to_string();
    let mut shown = 0usize;
    let mut reaction_shown = false;
    let spinner = (!json).then(|| crate::ui::SpinnerGuard::new("thinking".to_string(), false));
    let mut spinner = spinner;
    loop {
        let view = answer_model::job(&job).ok_or("the answer job is gone")?;
        let (reaction, text) = answer_model::split_reaction(&view.raw);
        if !json && (reaction.is_some() || !text.is_empty()) {
            spinner.take();
            let mut out = std::io::stdout().lock();
            if !reaction_shown {
                if let Some(r) = &reaction {
                    let _ = writeln!(out, "{r}");
                }
                reaction_shown = true;
            }
            if text.len() > shown && text.is_char_boundary(shown) {
                let _ = write!(out, "{}", &text[shown..]);
                shown = text.len();
            }
            let _ = out.flush();
        }
        if view.done {
            drop(spinner);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&view.answer_json()).map_err(|e| e.to_string())?
                );
            } else {
                println!();
                if let Some(e) = &view.error {
                    eprintln!("ax answer: {e}");
                }
                if let Some(tps) = view.tokens_per_sec {
                    eprintln!(
                        "({} tokens, {:.1} tokens/s, {} ms)",
                        view.tokens, tps, view.elapsed_ms
                    );
                }
            }
            return match view.error {
                Some(e) if json => Err(e),
                _ => Ok(()),
            };
        }
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
}
