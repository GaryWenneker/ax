//! Downloads a model from Gary's GitHub release (Hugging Face as fallback), streamed to a
//! temporary file, checked with SHA-256 and then moved into place. Progress is kept in this
//! process so a background pull (MCP, AX Admin) can be followed with a progress call.

use super::{
    model_dir, now_ms, replace_file, spec, write_manifest, Manifest, ModelFile, ModelSpec,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

const CHECK_TIMEOUT: Duration = Duration::from_secs(8);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// A stalled transfer gives up after this long without a byte.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Downloading,
    Verifying,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub model: String,
    pub phase: Phase,
    pub bytes: u64,
    pub total: u64,
    /// The file being fetched now.
    pub file: Option<String>,
    /// Where the files came from: `github`, `huggingface` or both.
    pub source: Option<String>,
    pub error: Option<String>,
    pub started_at: i64,
    pub updated_at: i64,
}

impl Progress {
    pub fn new(spec: &ModelSpec) -> Self {
        let now = now_ms();
        Self {
            model: spec.id.to_string(),
            phase: Phase::Downloading,
            bytes: 0,
            total: spec.size_bytes(),
            file: None,
            source: None,
            error: None,
            started_at: now,
            updated_at: now,
        }
    }
    pub fn percent(&self) -> u32 {
        (self.bytes.min(self.total) * 100)
            .checked_div(self.total)
            .unwrap_or(0) as u32
    }
    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Downloading | Phase::Verifying)
    }
}

static PROGRESS: Mutex<Option<HashMap<String, Progress>>> = Mutex::new(None);

fn set_progress(p: &Progress) {
    let mut guard = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_or_insert_with(HashMap::new)
        .insert(p.model.clone(), p.clone());
}

/// The last known progress of a pull of `id` in this process.
pub fn progress(id: &str) -> Option<Progress> {
    let guard = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().and_then(|m| m.get(id).cloned())
}

pub fn all_progress() -> Vec<Progress> {
    let guard = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<Progress> = guard
        .as_ref()
        .map(|m| m.values().cloned().collect())
        .unwrap_or_default();
    out.sort_by(|a, b| a.model.cmp(&b.model));
    out
}

/// The HTTP client of ax's downloads: proxies from the environment and the system,
/// a few redirects (GitHub sends release assets to its download host).
pub fn http_client(timeout: Option<Duration>) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(10))
        .connect_timeout(CONNECT_TIMEOUT)
        .user_agent(concat!("ax-model/", env!("CARGO_PKG_VERSION")));
    builder = match timeout {
        Some(t) => builder.timeout(t),
        None => builder.read_timeout(READ_TIMEOUT),
    };
    builder.build().map_err(|e| e.to_string())
}

/// Error text with its causes, short: "error sending request: dns error: ...".
fn describe(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

/// Whether the model can be downloaded from here. GitHub (Gary's release `models-1`) is the
/// source; Hugging Face is only asked when GitHub does not answer, so a network that blocks
/// Hugging Face (Gary's Windows laptop) never shows as a problem. Each source says its `role`
/// (`primary` or `fallback`) and whether it was `needed`.
pub async fn check(id: &str) -> Result<Value, String> {
    let spec = spec(id)?;
    let client = http_client(Some(CHECK_TIMEOUT))?;
    let file = spec.main_file();
    let mut out = Vec::new();
    let github = probe(&client, "github", "primary", &file.github_url()).await;
    let github_ok = github["reachable"] == true;
    out.push(github);
    if let Some(url) = file.fallback_url {
        if github_ok {
            out.push(json!({
                "source": "huggingface",
                "role": "fallback",
                "needed": false,
                "url": url,
                "reachable": Value::Null,
                "status": Value::Null,
                "error": Value::Null,
                "millis": 0,
            }));
        } else {
            out.push(probe(&client, "huggingface", "fallback", url).await);
        }
    }
    let used = out
        .iter()
        .find(|s| s["reachable"] == true)
        .and_then(|s| s["source"].as_str())
        .map(str::to_string);
    Ok(json!({
        "model": spec.id,
        "reachable": used.is_some(),
        "source": used,
        "sources": out,
    }))
}

async fn probe(client: &reqwest::Client, name: &str, role: &str, url: &str) -> Value {
    let started = std::time::Instant::now();
    let answer = client
        .get(url)
        .header(reqwest::header::RANGE, "bytes=0-0")
        .send()
        .await;
    let (reachable, status, error) = match answer {
        Ok(response) => {
            let status = response.status();
            let ok = status.is_success();
            (
                ok,
                Some(status.as_u16()),
                (!ok).then(|| format!("the server answered {status}")),
            )
        }
        Err(e) => (false, None, Some(describe(&e))),
    };
    json!({
        "source": name,
        "role": role,
        "needed": true,
        "url": url,
        "reachable": reachable,
        "status": status,
        "error": error,
        "millis": started.elapsed().as_millis() as u64,
    })
}

/// Starts a background pull and returns at once; with `use_after` the model is turned on
/// when it is in place. A pull of the same model already running is not started twice.
pub fn start_pull(id: &str, use_after: bool) -> Result<Progress, String> {
    let spec = spec(id)?;
    if let Some(p) = progress(spec.id).filter(Progress::running) {
        return Ok(p);
    }
    let first = Progress::new(spec);
    set_progress(&first);
    let handle = tokio::runtime::Handle::try_current()
        .map_err(|_| "no async runtime for a background download".to_string())?;
    handle.spawn(async move {
        if pull(spec.id, |_| {}).await.is_ok() && use_after {
            let _ = super::use_model(spec.id);
        }
    });
    Ok(first)
}

/// Downloads all files of a model, checks them and writes the manifest. `report` sees every
/// progress change; the process-wide progress is kept as well.
pub async fn pull(id: &str, report: impl Fn(&Progress)) -> Result<Manifest, String> {
    let spec = spec(id)?;
    let mut progress = Progress::new(spec);
    let publish = |p: &mut Progress| {
        p.updated_at = now_ms();
        set_progress(p);
        report(p);
    };
    publish(&mut progress);
    let result = pull_files(spec, &mut progress, &publish).await;
    match &result {
        Ok(_) => {
            progress.phase = Phase::Done;
            progress.bytes = progress.total;
            progress.file = None;
        }
        Err(e) => {
            progress.phase = Phase::Failed;
            progress.error = Some(e.clone());
        }
    }
    publish(&mut progress);
    result
}

async fn pull_files(
    spec: &'static ModelSpec,
    progress: &mut Progress,
    publish: &impl Fn(&mut Progress),
) -> Result<Manifest, String> {
    let dir = model_dir(spec.id)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let client = http_client(None)?;
    let mut sums = std::collections::BTreeMap::new();
    let mut sources: Vec<&str> = Vec::new();
    let mut done_before: u64 = 0;
    for file in &spec.files {
        progress.file = Some(file.role.local_name().to_string());
        let target = dir.join(file.role.local_name());
        // A file already there with the right checksum is not fetched again.
        if target.is_file() && super::verify_file(&target, file.sha256).is_ok() {
            done_before += file.size;
            progress.bytes = done_before;
            publish(progress);
            sums.insert(file.role.local_name().to_string(), file.sha256.to_string());
            continue;
        }
        let mut errors = Vec::new();
        let mut got = None;
        let mut urls = vec![("github", file.github_url())];
        if let Some(url) = file.fallback_url {
            urls.push(("huggingface", url.to_string()));
        }
        for (source, url) in urls {
            progress.phase = Phase::Downloading;
            progress.bytes = done_before;
            match fetch_one(&client, &url, file, &dir, done_before, progress, publish).await {
                Ok(()) => {
                    got = Some(source);
                    break;
                }
                Err(e) => errors.push(format!("{source}: {e}")),
            }
        }
        match got {
            Some(source) => {
                if !sources.contains(&source) {
                    sources.push(source);
                }
                sums.insert(file.role.local_name().to_string(), file.sha256.to_string());
            }
            None if !file.required() => {}
            None => {
                return Err(format!(
                    "could not download {}: {}",
                    file.asset,
                    errors.join("; ")
                ))
            }
        }
        done_before += file.size;
    }
    progress.source = Some(sources.join("+"));
    let manifest = Manifest {
        id: spec.id.to_string(),
        source: sources.join("+"),
        sha256: sums,
        installed_at: now_ms(),
    };
    write_manifest(&dir, &manifest)?;
    Ok(manifest)
}

async fn fetch_one(
    client: &reqwest::Client,
    url: &str,
    file: &ModelFile,
    dir: &std::path::Path,
    done_before: u64,
    progress: &mut Progress,
    publish: &impl Fn(&mut Progress),
) -> Result<(), String> {
    use sha2::Digest;
    use std::io::Write;
    let mut response = client.get(url).send().await.map_err(|e| describe(&e))?;
    if !response.status().is_success() {
        return Err(format!("the server answered {}", response.status()));
    }
    let part = dir.join(format!(".{}.part", file.role.local_name()));
    let mut out = std::fs::File::create(&part)
        .map_err(|e| format!("cannot write {}: {e}", part.display()))?;
    let mut hasher = sha2::Sha256::new();
    let mut got: u64 = 0;
    let mut last_report = 0u64;
    let limit = file.size.saturating_mul(2).max(1 << 20);
    let outcome: Result<(), String> = async {
        while let Some(chunk) = response.chunk().await.map_err(|e| describe(&e))? {
            got += chunk.len() as u64;
            if got > limit {
                return Err("the file is larger than expected".into());
            }
            hasher.update(&chunk);
            out.write_all(&chunk)
                .map_err(|e| format!("cannot write {}: {e}", part.display()))?;
            if got - last_report >= 1 << 20 {
                last_report = got;
                progress.bytes = done_before + got.min(file.size);
                publish(progress);
            }
        }
        out.flush().map_err(|e| e.to_string())?;
        Ok(())
    }
    .await;
    drop(out);
    if let Err(e) = outcome {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    progress.phase = Phase::Verifying;
    publish(progress);
    let actual = super::hex(&hasher.finalize());
    if !actual.eq_ignore_ascii_case(file.sha256) {
        let _ = std::fs::remove_file(&part);
        return Err(format!(
            "checksum mismatch: expected {}, got {actual}",
            file.sha256
        ));
    }
    replace_file(&part, &dir.join(file.role.local_name()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::FileRole;

    #[test]
    fn progress_counts_percent_and_keeps_the_last_state() {
        let spec = super::super::recommended();
        let mut p = Progress::new(spec);
        assert_eq!(p.percent(), 0);
        assert!(p.running());
        p.bytes = spec.size_bytes() / 2 + 1_000;
        assert_eq!(p.percent(), 50);
        set_progress(&p);
        assert_eq!(progress(spec.id).unwrap().bytes, p.bytes);
        p.phase = Phase::Failed;
        p.error = Some("blocked".into());
        set_progress(&p);
        let read = progress(spec.id).unwrap();
        assert!(!read.running());
        let v = serde_json::to_value(&read).unwrap();
        assert_eq!(v["phase"], "failed");
        assert_eq!(v["error"], "blocked");
        assert!(all_progress().iter().any(|q| q.model == spec.id));
    }

    #[tokio::test]
    async fn pull_from_an_unreachable_host_fails_with_the_reason() {
        let client = http_client(Some(Duration::from_secs(2))).unwrap();
        let spec = super::super::recommended();
        let file = spec.file(FileRole::License);
        let dir = tempfile::tempdir().unwrap();
        let mut p = Progress::new(spec);
        let err = fetch_one(
            &client,
            "http://127.0.0.1:9/none",
            file,
            dir.path(),
            0,
            &mut p,
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(!err.is_empty());
        assert!(!dir.path().join("LICENSE.txt").exists());
    }
}
