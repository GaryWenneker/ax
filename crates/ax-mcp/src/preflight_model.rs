//! The answer model inside `ax_preflight`: search terms in both languages, so preflight
//! finds memories the prompt's own words miss.
//!
//! Preflight waits a short budget (default 250 ms, `modelWaitMs` per call). When the model
//! is done by then, its terms join this preflight. When not, preflight returns only a
//! pending reply (no rules yet): the agent tells the user ax needs longer and then calls
//! `ax_preflight {"modelJob": id, "choice": "wait"}` (blocks up to 7 s, repeat while it
//! says still running) or `"skip"` (the standard preflight now). The step keeps running
//! until it is done, skipped (by the agent or in AX Admin), or a new preflight in the same
//! chat starts. Without a model, with the step off, or with an empty prompt, preflight is
//! exactly what it was.

use ax_neural::semantic::answer_model::preflight::{self as step, State};
use serde_json::{json, Value};
use std::time::Duration;

/// The argument that carries the model's terms into the preflight engine.
pub const TERMS_ARG: &str = "_modelTerms";
/// Set by the CLI (`ax preflight`, the prompt hook): this process has no warm model.
pub const CLI_ARG: &str = "_cli";

pub enum Before {
    /// Run the normal preflight with these arguments (terms added when the model is done).
    Run(Value),
    /// Return this reply as it is (pending, or still running).
    Reply(Value),
}

pub fn terms_of(params: &Value) -> Option<String> {
    params
        .get(TERMS_ARG)
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
        .map(str::to_string)
}

fn session_of(params: &Value) -> Option<String> {
    params
        .get("session")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The text an agent sees while the model works. The full instruction travels with it.
pub fn pending_text(job: &str, elapsed_ms: i64, still: bool) -> String {
    let head = if still {
        format!("ax's answer model is still working on this prompt ({elapsed_ms} ms so far).")
    } else {
        "ax's answer model needs longer for this prompt.".to_string()
    };
    format!(
        "<ax_model_pending job=\"{job}\" elapsed_ms=\"{elapsed_ms}\">{head} Tell the user in one line that ax is still searching and that they can say skip; do not end your turn and do not ask a blocking question. Then call ax_preflight with {{\"modelJob\":\"{job}\",\"choice\":\"wait\"}} (CLI: ax preflight --model-job {job} --wait); it blocks up to 7 s, call it again while it says still running. If the user says skip, call it with \"choice\":\"skip\" (CLI: --skip) for the standard preflight. AX Admin shows the same choice.</ax_model_pending>"
    )
}

fn pending_reply(job: &str, elapsed_ms: i64, still: bool) -> Value {
    let text = pending_text(job, elapsed_ms, still);
    json!({
        "text": text,
        "inject": text,
        "modelPending": { "job": job, "elapsedMs": elapsed_ms, "stillRunning": still, "maxWaitMs": step::WAIT_MAX.as_millis() as u64 },
    })
}

/// The original preflight arguments of a step, with its terms when it finished, and the
/// private keys (`__ax…`) of the call that finishes it.
fn resume_params(record: &step::Record, call: &Value) -> Value {
    let mut params = with_private_keys(record.params.clone(), call);
    if record.state == State::Done {
        if let Some(terms) = &record.terms {
            params[TERMS_ARG] = json!(terms);
        }
    }
    params["modelJob"] = json!(record.job);
    params
}

/// Stored arguments plus this call's private keys (the server's, never the caller's).
fn with_private_keys(mut params: Value, call: &Value) -> Value {
    if let (Some(map), Some(call)) = (params.as_object_mut(), call.as_object()) {
        for (k, v) in call.iter().filter(|(k, _)| k.starts_with("__ax")) {
            map.insert(k.clone(), v.clone());
        }
    }
    params
}

fn worker_exe() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok()
}

/// Decides what preflight does with the model before it runs.
pub async fn before(params: &Value) -> Before {
    if let Some(job) = params.get("modelJob").and_then(Value::as_str) {
        return follow_up(job, params).await;
    }
    let prompt = params
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let session = session_of(params);
    // A new prompt in this chat makes its running steps stale.
    if let Some(session) = &session {
        step::cancel_session(session);
    }
    let in_server = params.get(CLI_ARG).and_then(Value::as_bool) != Some(true);
    if prompt.is_empty() {
        return Before::Run(params.clone());
    }
    let Some(runner) = step::runner(in_server, worker_exe().as_deref()) else {
        return Before::Run(params.clone());
    };
    if let Some(terms) = step::cached_terms(&prompt) {
        let mut params = params.clone();
        params[TERMS_ARG] = json!(terms);
        return Before::Run(params);
    }
    let budget = params
        .get("modelWaitMs")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| step::settings().budget_ms)
        .min(step::WAIT_MAX.as_millis() as u64);
    let mut stored = params.clone();
    if let Some(map) = stored.as_object_mut() {
        map.remove("modelWaitMs");
    }
    let job = match step::start(&prompt, session.as_deref(), stored, runner) {
        Ok(job) => job,
        // The model step is extra: when it cannot start, preflight is the standard one.
        Err(_) => return Before::Run(params.clone()),
    };
    match step::wait(&job, Duration::from_millis(budget)).await {
        Some(record) if record.state != State::Running => {
            step::delivered(&job);
            Before::Run(resume_params(&record, params))
        }
        Some(record) => Before::Reply(pending_reply(
            &job,
            ax_neural::semantic::now_ms() - record.started_ms,
            false,
        )),
        None => Before::Run(params.clone()),
    }
}

async fn follow_up(job: &str, params: &Value) -> Before {
    let choice = params
        .get("choice")
        .and_then(Value::as_str)
        .unwrap_or("wait");
    let record = match step::read(job) {
        Some(record) => record,
        None => {
            let text = format!("No model job {job} (it was delivered, skipped, ended over an hour ago, or ran elsewhere). Call ax_preflight with the prompt again.");
            return Before::Reply(
                json!({ "text": text, "inject": text, "modelJob": { "job": job, "state": "unknown" } }),
            );
        }
    };
    if choice == "skip" {
        let _ = step::choose(job, "skip");
        let mut params = with_private_keys(record.params.clone(), params);
        params["modelJob"] = json!(job);
        params["modelSkipped"] = json!(true);
        return Before::Run(params);
    }
    let _ = step::choose(job, "wait");
    let max = params
        .get("modelWaitMs")
        .and_then(Value::as_u64)
        .map_or(step::WAIT_MAX, Duration::from_millis)
        .min(step::WAIT_MAX);
    match step::wait(job, max).await {
        Some(record) if record.state != State::Running => {
            step::delivered(job);
            Before::Run(resume_params(&record, params))
        }
        Some(record) => Before::Reply(pending_reply(
            job,
            ax_neural::semantic::now_ms() - record.started_ms,
            true,
        )),
        None => Before::Run(with_private_keys(record.params.clone(), params)),
    }
}

/// For a shared engine (the daemon): waits for a model step before the engine is locked,
/// then lets the call itself wait no longer. Other clients are not held up meanwhile.
pub async fn prewait(method: &str, params: &mut Value) {
    if method != "tools/call" || params.get("name").and_then(Value::as_str) != Some("ax_preflight")
    {
        return;
    }
    let Some(args) = params.get_mut("arguments").filter(|a| a.is_object()) else {
        return;
    };
    let Some(job) = args
        .get("modelJob")
        .and_then(Value::as_str)
        .map(str::to_string)
    else {
        return;
    };
    if args.get("choice").and_then(Value::as_str) == Some("skip") {
        return;
    }
    let max = args
        .get("modelWaitMs")
        .and_then(Value::as_u64)
        .map_or(step::WAIT_MAX, Duration::from_millis)
        .min(step::WAIT_MAX);
    let _ = step::choose(&job, "wait");
    step::wait(&job, max).await;
    args["modelWaitMs"] = json!(0);
}

/// Notes in the finished preflight what the model added (or that it was skipped).
pub fn after(params: &Value, out: &mut Value) {
    let job = params.get("modelJob").and_then(Value::as_str);
    let terms = terms_of(params);
    if job.is_none() && terms.is_none() {
        return;
    }
    let skipped = params.get("modelSkipped").and_then(Value::as_bool) == Some(true);
    let line = match (&terms, skipped) {
        (_, true) => "<ax_model_context skipped=\"true\">Standard preflight; the model step was skipped.</ax_model_context>".to_string(),
        (Some(terms), _) => format!(
            "<ax_model_context terms=\"{}\">ax's answer model searched with these terms too.</ax_model_context>",
            terms.replace('"', "'")
        ),
        (None, _) => "<ax_model_context>The model step ended without terms; standard preflight.</ax_model_context>".to_string(),
    };
    if let Some(inject) = out.get("inject").and_then(Value::as_str) {
        out["inject"] = json!(format!("{inject}\n{line}\n"));
    }
    let mut context = out
        .get("modelContext")
        .cloned()
        .unwrap_or_else(|| json!({}));
    context["job"] = json!(job);
    context["terms"] = json!(terms);
    context["skipped"] = json!(skipped);
    out["modelContext"] = context;
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_neural::semantic::answer_model::preflight::{Mode, Settings};

    /// Steps are files under AX_MODELS_DIR; one test at a time sets it.
    static DIR: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    async fn with_models<T, F: std::future::Future<Output = T>>(f: impl FnOnce() -> F) -> T {
        let _guard = DIR.lock().await;
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("AX_MODELS_DIR", dir.path());
        let out = f().await;
        std::env::remove_var("AX_MODELS_DIR");
        out
    }

    fn write_record(job: &str, state: State, terms: Option<&str>) {
        let record = step::Record {
            job: job.into(),
            prompt: "waarom faalt login".into(),
            session: Some("axs_1".into()),
            state,
            terms: terms.map(str::to_string),
            error: None,
            choice: None,
            started_ms: ax_neural::semantic::now_ms(),
            finished_ms: None,
            params: json!({ "prompt": "waarom faalt login", "session": "axs_1" }),
            queued: false,
        };
        let dir = ax_neural::semantic::models_dir().unwrap().join("jobs");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(format!("{job}.json")),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
    }

    #[tokio::test]
    async fn without_a_model_preflight_is_unchanged() {
        with_models(|| async {
            let params = json!({ "prompt": "hello", "session": "axs_x" });
            match before(&params).await {
                Before::Run(p) => assert_eq!(p, params),
                Before::Reply(_) => panic!("no pending reply without a model"),
            }
            let mut out = json!({ "inject": "rules" });
            after(&params, &mut out);
            assert_eq!(out, json!({ "inject": "rules" }));
        })
        .await;
    }

    #[tokio::test]
    async fn pending_reply_has_no_rules_and_the_full_instruction() {
        let reply = pending_reply("pf_1", 260, false);
        let text = reply["text"].as_str().unwrap();
        assert!(text.contains("\"modelJob\":\"pf_1\",\"choice\":\"wait\""));
        assert!(text.contains("--model-job pf_1 --wait"));
        assert!(text.contains("skip"));
        assert!(text.contains("do not ask a blocking question"));
        assert!(!text.contains("<ax_policy"));
        assert_eq!(reply["modelPending"]["job"], "pf_1");
        assert_eq!(reply["modelPending"]["stillRunning"], false);
        assert!(pending_reply("pf_1", 7300, true)["text"]
            .as_str()
            .unwrap()
            .contains("still working"));
    }

    #[tokio::test]
    async fn wait_finishes_with_the_terms_and_skip_gives_the_standard_preflight() {
        with_models(|| async {
            write_record("pf_done", State::Done, Some("login, inloggen"));
            let Before::Run(p) = before(&json!({ "modelJob": "pf_done", "choice": "wait" })).await
            else {
                panic!("a finished step runs the preflight");
            };
            assert_eq!(p["prompt"], "waarom faalt login");
            assert_eq!(terms_of(&p).as_deref(), Some("login, inloggen"));
            let mut out = json!({ "inject": "rules" });
            after(&p, &mut out);
            assert!(out["inject"]
                .as_str()
                .unwrap()
                .contains("terms=\"login, inloggen\""));
            assert_eq!(out["modelContext"]["job"], "pf_done");
            assert!(
                step::read("pf_done").is_none(),
                "a delivered step keeps no prompt"
            );

            write_record("pf_run", State::Running, None);
            let Before::Reply(r) = before(&json!({
                "modelJob": "pf_run", "choice": "wait", "modelWaitMs": 30
            }))
            .await
            else {
                panic!("a running step answers still running");
            };
            assert_eq!(r["modelPending"]["stillRunning"], true);
            assert_eq!(
                step::read("pf_run").unwrap().choice.as_deref(),
                Some("wait")
            );

            let Before::Run(p) = before(&json!({ "modelJob": "pf_run", "choice": "skip" })).await
            else {
                panic!("skip runs the standard preflight");
            };
            assert!(terms_of(&p).is_none());
            assert_eq!(
                p["prompt"], "waarom faalt login",
                "skip still runs the stored call"
            );
            assert!(
                step::read("pf_run").is_none(),
                "a skipped step keeps no prompt"
            );
            let mut out = json!({ "inject": "rules" });
            after(&p, &mut out);
            assert!(out["inject"].as_str().unwrap().contains("skipped"));

            let Before::Reply(r) = before(&json!({ "modelJob": "pf_gone" })).await else {
                panic!("unknown job");
            };
            assert!(r["text"].as_str().unwrap().contains("No model job"));
        })
        .await;
    }

    #[tokio::test]
    async fn a_new_prompt_cancels_the_chats_old_step_and_off_means_off() {
        with_models(|| async {
            write_record("pf_old", State::Running, None);
            step::set_settings(&Settings {
                mode: Mode::Off,
                budget_ms: 250,
            })
            .unwrap();
            let params = json!({ "prompt": "next prompt", "session": "axs_1" });
            assert!(matches!(before(&params).await, Before::Run(_)));
            assert!(
                step::read("pf_old").is_none(),
                "a cancelled step keeps no prompt"
            );
        })
        .await;
    }
}
