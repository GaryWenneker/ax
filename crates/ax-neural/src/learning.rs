use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct FeedbackInput {
    pub project_id: String,
    pub execution_id: String,
    pub task_category: String,
    pub context_ids: Vec<String>,
    pub skill_ids: Vec<String>,
    pub rule_ids: Vec<String>,
    pub outcome: String,
    pub retry_count: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub source_text: String,
}

#[derive(Debug, Clone)]
pub struct FeedbackRow {
    pub id: String,
    pub project_id: String,
    pub execution_id: String,
    pub task_category: String,
    pub context_ids: String,
    pub skill_ids: String,
    pub rule_ids: String,
    pub outcome: String,
    pub context_attribution: String,
    pub retry_count: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
}

/// Most ids accepted in each of the context, skill and rule lists of one feedback call.
pub const MAX_FEEDBACK_IDS: usize = 256;
/// Most bytes accepted in the execution id, the task category, and each single id.
pub const MAX_FEEDBACK_FIELD_BYTES: usize = 512;

pub fn validate_feedback(input: &FeedbackInput) -> Result<FeedbackRow, String> {
    if input.execution_id.trim().is_empty() {
        return Err("execution id is required".into());
    }
    if input.project_id.trim().is_empty() {
        return Err("project id is required".into());
    }
    if !matches!(
        input.outcome.as_str(),
        "success" | "partial" | "failure" | "unknown"
    ) {
        return Err("outcome must be success, partial, failure, or unknown".into());
    }
    if input.retry_count < 0 || input.input_tokens < 0 || input.output_tokens < 0 {
        return Err("counts must be zero or greater".into());
    }
    for (name, list) in [
        ("contextIds", &input.context_ids),
        ("skillIds", &input.skill_ids),
        ("ruleIds", &input.rule_ids),
    ] {
        if list.len() > MAX_FEEDBACK_IDS {
            return Err(format!("{name} holds at most {MAX_FEEDBACK_IDS} ids"));
        }
        if list.iter().any(|id| id.len() > MAX_FEEDBACK_FIELD_BYTES) {
            return Err(format!(
                "each id in {name} is at most {MAX_FEEDBACK_FIELD_BYTES} bytes"
            ));
        }
    }
    for (name, value) in [
        ("executionId", &input.execution_id),
        ("taskCategory", &input.task_category),
    ] {
        if value.len() > MAX_FEEDBACK_FIELD_BYTES {
            return Err(format!(
                "{name} is at most {MAX_FEEDBACK_FIELD_BYTES} bytes"
            ));
        }
    }
    // Each field and each id is screened on its own, so a pattern never
    // matches across the boundary between two ids.
    let fields = [
        &input.execution_id,
        &input.task_category,
        &input.source_text,
    ]
    .into_iter()
    .chain(&input.context_ids)
    .chain(&input.skill_ids)
    .chain(&input.rule_ids);
    if any_secret_shaped(fields) {
        return Err("secret-shaped text is excluded from feedback".into());
    }
    if !input.source_text.is_empty() {
        return Err("source text is not stored".into());
    }
    Ok(FeedbackRow {
        id: uuid::Uuid::new_v4().to_string(),
        project_id: input.project_id.clone(),
        execution_id: input.execution_id.clone(),
        task_category: input.task_category.clone(),
        context_ids: json!(input.context_ids).to_string(),
        skill_ids: json!(input.skill_ids).to_string(),
        rule_ids: json!(input.rule_ids).to_string(),
        outcome: input.outcome.clone(),
        context_attribution: "unverified".into(),
        retry_count: input.retry_count,
        input_tokens: input.input_tokens,
        output_tokens: input.output_tokens,
    })
}

/// True when any of `fields` is [`secret_shaped`] on its own.
pub fn any_secret_shaped<'a>(fields: impl IntoIterator<Item = &'a String>) -> bool {
    fields.into_iter().any(|field| secret_shaped(field))
}

/// True when `text` holds `bearer` followed by a token: at least 12 token
/// characters with a digit among them. "bearer auth" is a word, not a header.
fn bearer_token(compact: &str) -> bool {
    compact.match_indices("bearer ").any(|(at, word)| {
        let token: String = compact[at + word.len()..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || "-._~+/=".contains(*c))
            .collect();
        token.len() >= 12 && token.chars().any(|c| c.is_ascii_digit())
    })
}

/// True when `text` looks like it holds a credential: a `key=value` or `key: value` pair for a
/// password, secret, token or API key (spaces around the separator allowed), a bearer header
/// with a token, a private key block, or a token ax's shared redaction would mask (`sk-…`,
/// GitHub and AWS keys, long hex or base64 runs). Screen one field at a time.
pub fn secret_shaped(text: &str) -> bool {
    let compact = text
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" =", "=")
        .replace("= ", "=")
        .replace(" :", ":")
        .replace(": ", ":");
    let pattern_hit = [
        "api_key=",
        "api_key:",
        "api-key=",
        "api-key:",
        "apikey",
        "password=",
        "password:",
        "passwd=",
        "pwd=",
        "secret=",
        "secret:",
        "aws_secret",
        "client_secret",
        "token=",
        "access_token",
        "refresh_token",
        "auth_token",
        "begin private key",
        "begin rsa private key",
        "begin openssh private key",
    ]
    .iter()
    .any(|pattern| compact.contains(pattern));
    pattern_hit || bearer_token(&compact) || ax_memory::redact_secrets(text) != text
}

/// The one registry model ax can measure itself: the local ONNX MiniLM
/// (`~/.ax/models/all-MiniLM-L6-v2.onnx`), run through the embed bake-off.
pub const MEASURABLE_MODEL_ID: &str = "onnx-minilm-l6-v2";

/// The installed ONNX model as the embed bake-off measured it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledModel {
    /// BLAKE3 checksum of the model file that was measured (`blake3:<hex>`).
    pub checksum: String,
    /// True when the bake-off admitted it over hash-v1.
    pub admitted: bool,
    /// Why the bake-off did or did not admit it.
    pub reason: String,
}

/// First promotion check, before anything is measured: the command must be
/// explicit and name the one model ax can run itself. Metrics a caller
/// registered are claims, so a model ax cannot run is refused.
pub fn promotable_model(explicit: bool, model_id: &str) -> Result<(), String> {
    if !explicit {
        return Err("promotion requires an explicit command".into());
    }
    if model_id != MEASURABLE_MODEL_ID {
        return Err(format!(
            "promotion refused: {model_id} cannot be run by ax, so ax cannot measure it. Only the installed ONNX model {MEASURABLE_MODEL_ID} (~/.ax/models/all-MiniLM-L6-v2.onnx) can be promoted, after ax runs it through the bake-off"
        ));
    }
    Ok(())
}

/// Second promotion check: the installed model ax measured must be the file
/// that was registered (same checksum) and the bake-off must admit it.
pub fn promotion_allowed(
    registered_checksum: &str,
    installed: &InstalledModel,
) -> Result<(), String> {
    if installed.checksum != registered_checksum {
        return Err(format!(
            "promotion refused: the installed model has checksum {}, but this version was registered with {registered_checksum}",
            installed.checksum
        ));
    }
    if !installed.admitted {
        return Err(format!(
            "promotion refused: the installed model does not pass the bake-off ({})",
            installed.reason
        ));
    }
    Ok(())
}

/// Runs the embed bake-off on the installed ONNX model, on the blocking pool so
/// the call never holds an async runtime thread. The model file is hashed first
/// and reloaded when it is not the model the process loaded earlier, so the
/// checksum checked is the file on disk. A build without the ONNX
/// runtime (`neural-ort`) cannot measure it and says so.
pub async fn measure_installed_model() -> Result<InstalledModel, String> {
    #[cfg(feature = "neural-ort")]
    {
        measure_off_runtime(|| {
            // A long-running server keeps the model it loaded first; measure the
            // file that is installed now, not that one.
            measure_with_one_model(crate::onnx_embed::reload_if_model_changed, || {
                crate::embed_bakeoff::run_embed_bakeoff(crate::CODING_FIXTURE)
            })
        })
        .await
    }
    #[cfg(not(feature = "neural-ort"))]
    {
        Err("promotion refused: this ax build has no ONNX runtime (feature neural-ort), so it cannot measure the installed model".into())
    }
}

/// Serializes promotion measurements. Only a measurement reloads the cached ONNX
/// backend, so while one holds this lock no other promote can swap the model in
/// the middle of its bake-off.
#[cfg_attr(not(any(test, feature = "neural-ort")), allow(dead_code))]
static MEASURE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Reloads the installed model when it changed on disk, then runs the bake-off on
/// it, one measurement at a time. The checksum the reload loaded must be the one
/// the bake-off reports, so every embedding came from that one model; a model
/// swapped during the bake-off refuses the promotion instead of recording a
/// checksum for a mixed measurement.
#[cfg_attr(not(any(test, feature = "neural-ort")), allow(dead_code))]
fn measure_with_one_model(
    reload: impl FnOnce() -> Result<String, String>,
    bakeoff: impl FnOnce() -> Result<Value, String>,
) -> Result<InstalledModel, String> {
    let _one_at_a_time = MEASURE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let loaded =
        reload().map_err(|e| format!("promotion refused: cannot load the installed model: {e}"))?;
    let installed = installed_from_report(&bakeoff()?)?;
    if installed.checksum != loaded {
        return Err(format!(
            "promotion refused: the installed model changed while it was measured (loaded {loaded}, bake-off reported {}); run the promotion again",
            installed.checksum
        ));
    }
    Ok(installed)
}

/// Runs a blocking measurement without holding an async runtime thread.
#[cfg_attr(not(any(test, feature = "neural-ort")), allow(dead_code))]
async fn measure_off_runtime<F>(measure: F) -> Result<InstalledModel, String>
where
    F: FnOnce() -> Result<InstalledModel, String> + Send + 'static,
{
    tokio::task::spawn_blocking(measure)
        .await
        .map_err(|error| format!("neural task failed: {error}"))?
}

/// The ONNX candidate of an embed bake-off report.
#[cfg_attr(not(any(test, feature = "neural-ort")), allow(dead_code))]
fn installed_from_report(report: &Value) -> Result<InstalledModel, String> {
    let candidate = report["candidates"]
        .as_array()
        .and_then(|candidates| {
            candidates
                .iter()
                .find(|candidate| candidate["id"] == "onnx-runtime-cpu")
        })
        .ok_or("promotion refused: the bake-off has no ONNX candidate")?;
    if candidate["kind"] != "measured" {
        let why = candidate["reason"]
            .as_str()
            .or_else(|| candidate["kind"].as_str())
            .unwrap_or("unknown");
        return Err(format!(
            "promotion refused: the installed ONNX model could not be measured: {why}"
        ));
    }
    let checksum = candidate["checksum"]
        .as_str()
        .ok_or("promotion refused: the bake-off did not report the model checksum")?;
    let mut admitted = candidate["admitted"].as_bool() == Some(true);
    let mut reason = candidate["admissionNote"]
        .as_str()
        .unwrap_or("paraphrase recall@3 does not beat hash-v1")
        .to_string();
    if admitted {
        let hash = report["candidates"]
            .as_array()
            .and_then(|candidates| candidates.iter().find(|c| c["id"] == "hash-v1"))
            .unwrap_or(&Value::Null);
        if let Some(regression) = locked_family_regression(candidate, hash) {
            admitted = false;
            reason = regression;
        }
    }
    Ok(InstalledModel {
        checksum: checksum.to_string(),
        admitted,
        reason,
    })
}

/// The locked families a promoted model must not regress. Paraphrase is the
/// family the model is meant to improve, so the admission rule covers it.
const PROMOTION_LOCKED_FAMILIES: [&str; 3] = ["named_trigger", "abstention", "delivery_budget"];

/// Why the candidate regresses a locked family against hash-v1 in the same
/// bake-off report, or None when it scores the same questions and hits at
/// least as many in every locked family. Missing per-family evidence on
/// either side is a refusal: the gate never passes on absent data.
#[cfg_attr(not(any(test, feature = "neural-ort")), allow(dead_code))]
fn locked_family_regression(candidate: &Value, hash: &Value) -> Option<String> {
    for family in PROMOTION_LOCKED_FAMILIES {
        let counts = |side: &Value| {
            let summary = &side["families"][family];
            Some((summary["scored"].as_u64()?, summary["hits"].as_u64()?))
        };
        let (Some((scored, hits)), Some((hash_scored, hash_hits))) =
            (counts(candidate), counts(hash))
        else {
            return Some(format!(
                "the bake-off did not report locked family {family} for the model and hash-v1"
            ));
        };
        if scored == 0 || scored != hash_scored {
            return Some(format!(
                "locked family {family} scored {scored} questions, hash-v1 scored {hash_scored}"
            ));
        }
        if hits < hash_hits {
            return Some(format!(
                "regresses locked family {family}: {hits} of {scored} against hash-v1 {hash_hits} of {scored}"
            ));
        }
    }
    None
}

/// Deterministic train/validation split. `validation_ratio` in (0,1); seed makes it reproducible.
pub fn split_dataset(
    rows: &[Value],
    validation_ratio: f64,
    seed: u64,
) -> Result<(Vec<Value>, Vec<Value>), String> {
    if !(0.0..1.0).contains(&validation_ratio) {
        return Err("validation_ratio must be in [0,1)".into());
    }
    if rows.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut indexed: Vec<(u64, usize)> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let key = row
                .get("taskCategory")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
                + "|"
                + &i.to_string();
            (stable_hash(seed, &key), i)
        })
        .collect();
    indexed.sort_by_key(|(h, i)| (*h, *i));
    let val_count = ((rows.len() as f64) * validation_ratio).floor() as usize;
    let mut train = Vec::new();
    let mut validation = Vec::new();
    for (pos, (_h, i)) in indexed.into_iter().enumerate() {
        if pos < val_count {
            validation.push(rows[i].clone());
        } else {
            train.push(rows[i].clone());
        }
    }
    Ok((train, validation))
}

fn stable_hash(seed: u64, text: &str) -> u64 {
    let mut h = seed ^ 0x9e3779b97f4a7c15;
    for b in text.as_bytes() {
        h = h.wrapping_mul(0x100000001b3).wrapping_add(*b as u64);
    }
    h
}

fn outcome_weight(outcome: &str) -> f64 {
    match outcome {
        "success" => 1.0,
        "partial" => 0.5,
        "failure" => -0.5,
        _ => 0.0,
    }
}

/// Controlled ranking-learning: frequency priors from train outcomes; scored on validation.
/// Never promotes. Not neural inference.
pub fn train_ranking_prior(
    rows: &[Value],
    validation_ratio: f64,
    seed: u64,
    dataset_version: &str,
    model_version: &str,
) -> Result<Value, String> {
    let (train, validation) = split_dataset(rows, validation_ratio, seed)?;
    let mut weights: std::collections::BTreeMap<String, f64> = std::collections::BTreeMap::new();
    for row in &train {
        let outcome = row
            .get("outcome")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let w = outcome_weight(outcome);
        if w == 0.0 {
            continue;
        }
        for key in ["contextIds", "skillIds", "ruleIds"] {
            if let Some(arr) = row.get(key).and_then(|v| v.as_array()) {
                for id in arr.iter().filter_map(|v| v.as_str()) {
                    if id.is_empty() {
                        continue;
                    }
                    *weights.entry(format!("{key}:{id}")).or_insert(0.0) += w;
                }
            }
        }
    }
    let metrics = evaluate_prior(&weights, &validation);
    Ok(json!({
        "kind": "measured",
        "method": "ranking-prior-frequency",
        "claimsNeuralInference": false,
        "promoted": false,
        "autoPromote": false,
        "datasetVersion": dataset_version,
        "modelVersion": model_version,
        "seed": seed,
        "validationRatio": validation_ratio,
        "trainSize": train.len(),
        "validationSize": validation.len(),
        "weightCount": weights.len(),
        "weights": weights,
        "metrics": metrics,
        "inferenceSeparated": true,
        "note": "Artifact only — register/promote explicitly; production ranking unchanged"
    }))
}

/// Experimental weights keyed by project. Rows with no project id are skipped.
/// Production `train_ranking_prior` does not call this.
pub fn project_scoped_weights(rows: &[Value]) -> std::collections::BTreeMap<String, f64> {
    let mut weights = std::collections::BTreeMap::new();
    for row in rows {
        let Some(project) = row
            .get("projectId")
            .and_then(|v| v.as_str())
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        let outcome = row
            .get("outcome")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let weight = outcome_weight(outcome);
        if weight == 0.0 {
            continue;
        }
        for key in ["contextIds", "skillIds", "ruleIds"] {
            if let Some(ids) = row.get(key).and_then(|v| v.as_array()) {
                for id in ids.iter().filter_map(|v| v.as_str()) {
                    if id.is_empty() {
                        continue;
                    }
                    *weights
                        .entry(format!("{project}\t{key}:{id}"))
                        .or_insert(0.0) += weight;
                }
            }
        }
    }
    weights
}

fn evaluate_prior(
    weights: &std::collections::BTreeMap<String, f64>,
    validation: &[Value],
) -> Value {
    if validation.is_empty() {
        return json!({
            "kind": "not_measured",
            "reason": "empty validation set"
        });
    }
    let mut scored = 0u64;
    let mut agree = 0u64;
    for row in validation {
        let outcome = row
            .get("outcome")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown");
        let target = outcome_weight(outcome);
        if target == 0.0 {
            continue;
        }
        let mut score = 0.0;
        let mut n = 0u64;
        for key in ["contextIds", "skillIds", "ruleIds"] {
            if let Some(arr) = row.get(key).and_then(|v| v.as_array()) {
                for id in arr.iter().filter_map(|v| v.as_str()) {
                    if let Some(w) = weights.get(&format!("{key}:{id}")) {
                        score += *w;
                        n += 1;
                    }
                }
            }
        }
        if n == 0 {
            continue;
        }
        scored += 1;
        let pred: f64 = if score >= 0.0 { 1.0 } else { -1.0 };
        if pred.signum() == target.signum() {
            agree += 1;
        }
    }
    json!({
        "kind": "measured",
        "validationScored": scored,
        "signAgreement": if scored == 0 { Value::Null } else { json!(agree as f64 / scored as f64) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> FeedbackInput {
        FeedbackInput {
            project_id: "p".into(),
            execution_id: "exec-1".into(),
            task_category: "memory".into(),
            context_ids: vec!["ctx".into()],
            skill_ids: vec!["recall".into()],
            rule_ids: vec![],
            outcome: "success".into(),
            retry_count: 0,
            input_tokens: 10,
            output_tokens: 4,
            source_text: String::new(),
        }
    }

    #[test]
    fn success_does_not_mark_context_useful() {
        let row = validate_feedback(&sample()).unwrap();
        assert_eq!(row.context_attribution, "unverified");
    }

    #[test]
    fn secret_and_source_are_rejected() {
        let mut secret = sample();
        secret.task_category = "api_key=abcd".into();
        assert!(validate_feedback(&secret).is_err());
        let mut source = sample();
        source.source_text = "fn main() {}".into();
        assert!(validate_feedback(&source).unwrap_err().contains("source"));
    }

    #[test]
    fn a_secret_in_the_execution_id_is_rejected() {
        let mut secret = sample();
        secret.execution_id = "password=hunter2".into();
        assert!(validate_feedback(&secret)
            .unwrap_err()
            .contains("secret-shaped"));
    }

    #[test]
    fn wider_secret_shapes_are_rejected() {
        for text in [
            "password = hunter2",
            "token=abc123",
            "Bearer eyJhbGciOiJIUzI1NiJ9",
            "apikey abc",
            "aws_secret_access_key",
            "sk-abcdefghijklmnopqrstuvwxyz",
            "ghp_abcdefghijklmnopqrstuvwxyz12",
        ] {
            let mut secret = sample();
            secret.context_ids = vec![text.into()];
            assert!(validate_feedback(&secret).is_err(), "accepted {text:?}");
        }
        // Ordinary ids and categories still pass.
        let mut plain = sample();
        plain.context_ids = vec!["mem:token-budget".into(), "rule:no-secrets".into()];
        plain.task_category = "parser".into();
        assert!(validate_feedback(&plain).is_ok());
    }

    #[test]
    fn a_bearer_word_without_a_token_in_the_same_field_passes() {
        let mut ids = sample();
        ids.skill_ids = vec!["oauth-bearer".into(), "rule:x".into()];
        assert!(validate_feedback(&ids).is_ok(), "ids across fields");
        for category in ["bearer auth", "bearer authentication"] {
            let mut named = sample();
            named.task_category = category.into();
            assert!(validate_feedback(&named).is_ok(), "{category}");
        }
        let mut token = sample();
        token.skill_ids = vec!["Authorization: Bearer abc123def456ghi".into()];
        assert!(validate_feedback(&token).is_err());
    }

    #[test]
    fn oversized_feedback_is_rejected() {
        let mut many = sample();
        many.context_ids = (0..=MAX_FEEDBACK_IDS).map(|i| format!("m{i}")).collect();
        assert!(validate_feedback(&many).unwrap_err().contains("at most"));
        let mut long_id = sample();
        long_id.rule_ids = vec!["r".repeat(MAX_FEEDBACK_FIELD_BYTES + 1)];
        assert!(validate_feedback(&long_id).unwrap_err().contains("bytes"));
        let mut long_exec = sample();
        long_exec.execution_id = "e".repeat(MAX_FEEDBACK_FIELD_BYTES + 1);
        assert!(validate_feedback(&long_exec).unwrap_err().contains("bytes"));
        let mut at_limit = sample();
        at_limit.context_ids = (0..MAX_FEEDBACK_IDS).map(|i| format!("m{i}")).collect();
        // Not a hex digit: a long hex run is secret-shaped.
        at_limit.task_category = "x".repeat(MAX_FEEDBACK_FIELD_BYTES);
        assert!(validate_feedback(&at_limit).is_ok());
    }

    #[test]
    fn counts_may_be_zero_but_not_negative() {
        let with = |retry_count, input_tokens, output_tokens| FeedbackInput {
            retry_count,
            input_tokens,
            output_tokens,
            ..sample()
        };
        assert!(validate_feedback(&with(0, 0, 0)).is_ok());
        for (retry, input, output) in [(-1, 0, 0), (0, -1, 0), (0, 0, -1)] {
            let error = validate_feedback(&with(retry, input, output)).unwrap_err();
            assert_eq!(
                error, "counts must be zero or greater",
                "{retry} {input} {output}"
            );
        }
    }

    #[test]
    fn only_an_explicit_command_for_the_installed_onnx_model_is_promotable() {
        assert_eq!(
            promotable_model(false, MEASURABLE_MODEL_ID).unwrap_err(),
            "promotion requires an explicit command"
        );
        for other in ["x", "candidate", "hash-v1", "onnx-minilm-l6-v2 "] {
            let error = promotable_model(true, other).unwrap_err();
            assert!(error.contains("cannot be run by ax"), "{other}: {error}");
        }
        assert_eq!(promotable_model(true, MEASURABLE_MODEL_ID), Ok(()));
    }

    #[test]
    fn promotion_needs_the_registered_file_and_a_bakeoff_admission() {
        let measured = |checksum: &str, admitted: bool| InstalledModel {
            checksum: checksum.into(),
            admitted,
            reason: "paraphrase beats hash".into(),
        };
        assert_eq!(
            promotion_allowed("blake3:aa", &measured("blake3:aa", true)),
            Ok(())
        );
        let error = promotion_allowed("blake3:aa", &measured("blake3:bb", true)).unwrap_err();
        assert!(error.contains("checksum blake3:bb"), "{error}");
        assert!(error.contains("registered with blake3:aa"), "{error}");
        let error = promotion_allowed("blake3:aa", &measured("blake3:aa", false)).unwrap_err();
        assert!(error.contains("does not pass the bake-off"), "{error}");
    }

    #[test]
    fn the_onnx_candidate_is_read_from_the_bakeoff_report() {
        let families = json!({
            "named_trigger": { "scored": 1, "hits": 1 },
            "abstention": { "scored": 1, "hits": 0 },
            "delivery_budget": { "scored": 1, "hits": 1 }
        });
        let report = |candidate: Value| json!({ "candidates": [{ "id": "hash-v1", "families": families }, candidate] });
        let admitted = report(json!({
            "id": "onnx-runtime-cpu",
            "kind": "measured",
            "checksum": "blake3:aa",
            "admitted": true,
            "admissionNote": "paraphrase > hash",
            "families": families
        }));
        assert_eq!(
            installed_from_report(&admitted),
            Ok(InstalledModel {
                checksum: "blake3:aa".into(),
                admitted: true,
                reason: "paraphrase > hash".into()
            })
        );
        let refused = report(json!({
            "id": "onnx-runtime-cpu",
            "kind": "measured",
            "checksum": "blake3:aa",
            "admitted": false
        }));
        assert!(!installed_from_report(&refused).unwrap().admitted);
        for (candidate, expected) in [
            (
                json!({ "id": "onnx-runtime-cpu", "kind": "not_built", "reason": "ONNX Runtime not linked" }),
                "could not be measured: ONNX Runtime not linked",
            ),
            (
                json!({ "id": "onnx-runtime-cpu", "kind": "measured", "admitted": true }),
                "did not report the model checksum",
            ),
            (json!({ "id": "candle-cpu" }), "no ONNX candidate"),
        ] {
            let error = installed_from_report(&report(candidate)).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn an_admitted_model_that_regresses_a_locked_family_is_not_promoted() {
        let families = |named: u64, abstention: u64, delivery: u64| {
            json!({
                "named_trigger": { "scored": 1, "hits": named },
                "paraphrase": { "scored": 1, "hits": 1 },
                "abstention": { "scored": 1, "hits": abstention },
                "delivery_budget": { "scored": 1, "hits": delivery }
            })
        };
        let report = |onnx: Value| {
            json!({ "candidates": [
                { "id": "hash-v1", "kind": "measured", "families": families(1, 0, 1) },
                {
                    "id": "onnx-runtime-cpu",
                    "kind": "measured",
                    "checksum": "blake3:aa",
                    "admitted": true,
                    "admissionNote": "paraphrase > hash",
                    "families": onnx
                }
            ]})
        };
        // No worse than hash-v1 on every locked family: admitted stands.
        let ok = installed_from_report(&report(families(1, 0, 1))).unwrap();
        assert!(ok.admitted, "{}", ok.reason);
        for (onnx, family) in [
            (families(0, 0, 1), "named_trigger"),
            (families(1, 0, 0), "delivery_budget"),
        ] {
            let measured = installed_from_report(&report(onnx)).unwrap();
            assert!(!measured.admitted, "{family}");
            assert!(measured.reason.contains(family), "{}", measured.reason);
            let error = promotion_allowed("blake3:aa", &measured).unwrap_err();
            assert!(error.contains(family), "{error}");
        }
        // hash-v1 abstains here and the model does not: a locked-family regression.
        let mut hash_abstains = report(families(1, 0, 1));
        hash_abstains["candidates"][0]["families"]["abstention"]["hits"] = json!(1);
        assert!(!installed_from_report(&hash_abstains).unwrap().admitted);
        // A report without the per-family evidence cannot clear the gate.
        let mut missing = report(families(1, 0, 1));
        missing["candidates"][1]
            .as_object_mut()
            .unwrap()
            .remove("families");
        let measured = installed_from_report(&missing).unwrap();
        assert!(!measured.admitted);
        assert!(
            measured.reason.contains("locked family"),
            "{}",
            measured.reason
        );
    }

    fn bakeoff_report(checksum: &str) -> Value {
        let families = json!({
            "named_trigger": { "scored": 1, "hits": 1 },
            "abstention": { "scored": 1, "hits": 0 },
            "delivery_budget": { "scored": 1, "hits": 1 }
        });
        json!({ "candidates": [
            { "id": "hash-v1", "kind": "measured", "families": families },
            {
                "id": "onnx-runtime-cpu",
                "kind": "measured",
                "checksum": checksum,
                "admitted": true,
                "admissionNote": "paraphrase > hash",
                "families": families
            }
        ]})
    }

    #[test]
    fn a_measurement_whose_model_changed_during_the_bakeoff_is_refused() {
        // The reload loaded model A; a concurrent reload swapped in B before the
        // bake-off read the checksum, so the report names B.
        let error = measure_with_one_model(
            || Ok("blake3:aa".into()),
            || Ok(bakeoff_report("blake3:bb")),
        )
        .unwrap_err();
        assert!(error.contains("changed while"), "{error}");
        assert!(error.contains("blake3:aa"), "{error}");
        assert!(error.contains("blake3:bb"), "{error}");
        let same = measure_with_one_model(
            || Ok("blake3:aa".into()),
            || Ok(bakeoff_report("blake3:aa")),
        )
        .unwrap();
        assert_eq!(same.checksum, "blake3:aa");
        assert!(same.admitted, "{}", same.reason);
    }

    #[test]
    fn two_measurements_never_reload_the_model_during_each_others_bakeoff() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{mpsc, Arc};
        let in_bakeoff = Arc::new(AtomicBool::new(false));
        let (started, wait_started) = mpsc::channel();
        let flag = in_bakeoff.clone();
        let first = std::thread::spawn(move || {
            measure_with_one_model(
                || Ok("blake3:aa".into()),
                || {
                    flag.store(true, Ordering::SeqCst);
                    started.send(()).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(150));
                    flag.store(false, Ordering::SeqCst);
                    Ok(bakeoff_report("blake3:aa"))
                },
            )
        });
        wait_started.recv().unwrap();
        let flag = in_bakeoff.clone();
        let second = measure_with_one_model(
            || {
                assert!(
                    !flag.load(Ordering::SeqCst),
                    "a second promote reloaded the model during the first one's bake-off"
                );
                Ok("blake3:aa".into())
            },
            || Ok(bakeoff_report("blake3:aa")),
        );
        assert!(first.join().unwrap().is_ok());
        assert!(second.is_ok());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_measurement_runs_off_the_runtime_thread() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let runtime_thread = std::thread::current().id();
        let ticks = Arc::new(AtomicUsize::new(0));
        let counter = ticks.clone();
        let ticker = tokio::spawn(async move {
            loop {
                counter.fetch_add(1, Ordering::SeqCst);
                tokio::task::yield_now().await;
            }
        });
        let measured_on = Arc::new(std::sync::Mutex::new(None));
        let record = measured_on.clone();
        let result = measure_off_runtime(move || {
            *record.lock().unwrap() = Some(std::thread::current().id());
            std::thread::sleep(std::time::Duration::from_millis(20));
            Err("measured".into())
        })
        .await;
        let seen = ticks.load(Ordering::SeqCst);
        ticker.abort();
        assert_eq!(result.unwrap_err(), "measured");
        assert_ne!(
            *measured_on.lock().unwrap(),
            Some(runtime_thread),
            "the measurement ran on the runtime thread"
        );
        assert!(seen > 0, "the measurement held the runtime thread");
    }

    #[cfg(not(feature = "neural-ort"))]
    #[tokio::test]
    async fn a_build_without_the_onnx_runtime_cannot_measure_a_model() {
        let error = measure_installed_model().await.unwrap_err();
        assert!(error.contains("no ONNX runtime"), "{error}");
    }

    #[test]
    fn feedback_needs_an_execution_id_a_project_and_a_known_outcome() {
        let with = |execution_id: &str, project_id: &str, outcome: &str| FeedbackInput {
            execution_id: execution_id.into(),
            project_id: project_id.into(),
            outcome: outcome.into(),
            ..sample()
        };
        for outcome in ["success", "partial", "failure", "unknown"] {
            assert!(
                validate_feedback(&with("e1", "p", outcome)).is_ok(),
                "{outcome}"
            );
        }
        for (execution_id, project_id, outcome, error) in [
            (" ", "p", "success", "execution id is required"),
            ("e1", "", "success", "project id is required"),
            (
                "e1",
                "p",
                "done",
                "outcome must be success, partial, failure, or unknown",
            ),
        ] {
            let refused = validate_feedback(&with(execution_id, project_id, outcome));
            assert_eq!(refused.unwrap_err(), error);
        }
    }
}

#[cfg(test)]
mod phase5_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn split_dataset_is_reproducible_and_disjoint() {
        let rows: Vec<Value> = (0..10)
            .map(|i| json!({ "taskCategory": format!("t{i}"), "outcome": "success", "contextIds": [format!("c{i}")] }))
            .collect();
        let (a_train, a_val) = split_dataset(&rows, 0.3, 7).unwrap();
        let (b_train, b_val) = split_dataset(&rows, 0.3, 7).unwrap();
        assert_eq!(a_train, b_train);
        assert_eq!(a_val, b_val);
        assert_eq!(a_train.len() + a_val.len(), 10);
        let train_cats: std::collections::BTreeSet<_> = a_train
            .iter()
            .map(|r| r["taskCategory"].as_str().unwrap())
            .collect();
        let val_cats: std::collections::BTreeSet<_> = a_val
            .iter()
            .map(|r| r["taskCategory"].as_str().unwrap())
            .collect();
        assert!(train_cats.is_disjoint(&val_cats));
    }

    #[test]
    fn project_scoped_weights_do_not_cross_projects() {
        let rows = vec![
            json!({"projectId":"a","outcome":"success","contextIds":["memory:m1"]}),
            json!({"projectId":"b","outcome":"failure","contextIds":["memory:m1"]}),
            json!({"outcome":"success","contextIds":["memory:m1"]}),
        ];
        let weights = project_scoped_weights(&rows);
        assert_eq!(weights.get("a\tcontextIds:memory:m1").copied(), Some(1.0));
        assert_eq!(weights.get("b\tcontextIds:memory:m1").copied(), Some(-0.5));
        assert!(weights
            .keys()
            .all(|key| key.starts_with("a\t") || key.starts_with("b\t")));
    }

    #[test]
    fn train_ranking_prior_does_not_auto_promote_and_skips_neural_claim() {
        let rows = vec![
            json!({"taskCategory":"a","outcome":"success","contextIds":["memory:m1"],"skillIds":["s1"],"ruleIds":[]}),
            json!({"taskCategory":"a","outcome":"failure","contextIds":["memory:m2"],"skillIds":[],"ruleIds":[]}),
            json!({"taskCategory":"b","outcome":"success","contextIds":["memory:m1"],"skillIds":["s1"],"ruleIds":["r1"]}),
            json!({"taskCategory":"b","outcome":"partial","contextIds":["memory:m3"],"skillIds":[],"ruleIds":[]}),
        ];
        let report = train_ranking_prior(&rows, 0.25, 1, "ds-1", "rank-prior-1").unwrap();
        assert_eq!(report["promoted"], false);
        assert_eq!(report["autoPromote"], false);
        assert_eq!(report["claimsNeuralInference"], false);
        assert_eq!(report["datasetVersion"], "ds-1");
        assert_eq!(report["modelVersion"], "rank-prior-1");
        assert!(report["weightCount"].as_u64().unwrap() >= 1);
        assert_eq!(report["inferenceSeparated"], true);
    }

    #[test]
    fn split_rejects_bad_ratio() {
        assert!(split_dataset(&[], 1.0, 0).is_err());
        assert!(split_dataset(&[], -0.1, 0).is_err());
    }
}
