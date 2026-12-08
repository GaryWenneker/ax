//! The stub trainer of the P08 scenario tests (AX-SPEC-INTELLIGENCE-001,
//! round P08-R05). Test support only: it is the `ax-training-stub-trainer`
//! binary target of this package, so `tests/p08_scenarios.rs` finds it
//! with `env!("CARGO_BIN_EXE_ax-training-stub-trainer")`. It links no model
//! runtime, opens no network connection and does nothing unless
//! `AX_TRAINER_STUB` names a mode; without it, it exits with status 2.
//!
//! It speaks trainer protocol version 1 (`ax_training::protocol`): it reads
//! one request line on stdin, then writes newline-delimited JSON events on
//! stdout. A reader thread watches stdin for the `cancel` control line;
//! end of file on stdin (the runner went away) counts as a cancel too, as
//! the protocol requires (P08-R06-F01).
//!
//! Modes (`AX_TRAINER_STUB`):
//!
//! | Mode | Behaviour |
//! |---|---|
//! | `ok` | hello, progress, two checkpoints, a metric, the artifact, done |
//! | `slow` | hello, a checkpoint, partial output, then progress until `cancel` arrives, then exits |
//! | `ignore_cancel` | as `slow`, but ignores `cancel` (killed after the grace period) |
//! | `bad_hello` | a hello with an unknown protocol version |
//! | `not_json` | a line that is not JSON |
//! | `no_artifact` | hello, progress, then done without an artifact |
//! | `big_output` | hello, then a file of `AX_TRAINER_STUB_BYTES` bytes in the output directory, then progress |
//! | `sleep_forever` | hello, then nothing (for the wall-time limit) |
//! | `error` | hello, then an `error` event whose message is `AX_TRAINER_STUB_MESSAGE` and whose code is `AX_TRAINER_STUB_CODE` (default `internal_error`) |
//! | `bad_format` | as `ok`, but the artifact's format is not on the allow-list |
//! | `pickle_as_safetensors` | as `ok`, but the artifact is a pickle reported as `safetensors` (P14-R05) |
//! | `bad_metric` | hello, then a metric whose name is not a metric name |
//! | `many_metrics` | hello, then more distinct metric names than the cap |
//! | `crash_after_checkpoint` | without `resume_from`: a checkpoint, then exit 3; with it: checks that the checkpoint exists, then as `ok` |
//! | `print_env` | as `ok`; the artifact also lists every environment variable name |
//!
//! The artifact of the `ok`-like modes is a valid `safetensors` file
//! (P14-R05: packaging checks the content against the format): an 8-byte
//! little-endian header length, then a JSON header object with the request
//! the stub received (`request`), the names of its environment variables
//! (`env_names`) and its `TMPDIR`, so a test can assert what the trainer
//! was given. It holds no tensor data. `AX_TRAINER_STUB_GO_FILE`, when set, makes the `ok`-like modes
//! wait for that file before they write the artifact. Every loop ends
//! after [`MAX_RUN`], so a stub the runner failed to kill still exits.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const MODE_ENV: &str = "AX_TRAINER_STUB";
const MESSAGE_ENV: &str = "AX_TRAINER_STUB_MESSAGE";
const CODE_ENV: &str = "AX_TRAINER_STUB_CODE";
/// More distinct metric names than the runner accepts (64).
const TOO_MANY_METRICS: usize = 65;
const GO_FILE_ENV: &str = "AX_TRAINER_STUB_GO_FILE";
const BYTES_ENV: &str = "AX_TRAINER_STUB_BYTES";
/// The longest any stub runs.
const MAX_RUN: Duration = Duration::from_secs(120);
const TICK: Duration = Duration::from_millis(25);
const ARTIFACT: &str = "adapter.bin";
/// The start of a protocol-4 pickle: what a mislabelled PyTorch checkpoint
/// begins with. Never loaded; the runner must refuse it.
const PICKLE: &[u8] = b"\x80\x04\x95\x10\x00\x00\x00\x00\x00\x00\x00}\x94.";

/// The artifact's bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Payload {
    /// A valid `safetensors` file whose header is the stub's document.
    Safetensors,
    /// A pickle, whatever the reported format.
    Pickle,
}

/// `document` as a `safetensors` file: the header length, then the header.
fn safetensors(document: &Value) -> Vec<u8> {
    let header = document.to_string();
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes
}

fn emit(event: Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{event}").and_then(|()| out.flush()).is_err() {
        // The runner closed the pipe: nobody listens any more.
        std::process::exit(4);
    }
}

fn hello() {
    emit(json!({
        "type": "hello",
        "protocol_version": 1,
        "runtime": "stub",
        "runtime_version": "1.0",
        "methods": ["lora"],
        "licence_note": "test stub; no model"
    }));
}

fn progress(step: u64, total: u64) {
    emit(json!({"type": "progress", "step": step, "total_steps": total}));
}

fn write_file(path: &Path, bytes: &[u8]) {
    if let Err(error) = std::fs::write(path, bytes) {
        emit(json!({
            "type": "error",
            "code": "io_error",
            "message": format!("the stub could not write a file: {}", error.kind())
        }));
        std::process::exit(5);
    }
}

fn checkpoint(dir: &Path, step: u64) {
    let name = format!("step-{step}");
    write_file(&dir.join(&name), format!("checkpoint {step}").as_bytes());
    emit(json!({"type": "checkpoint", "step": step, "path": name}));
}

fn path_field(request: &Value, field: &str) -> PathBuf {
    PathBuf::from(request[field].as_str().unwrap_or_default())
}

/// Wait until `cancelled` is set, `tick` returns true, or [`MAX_RUN`]
/// passes. Returns whether a cancel arrived.
fn wait(cancelled: Option<&AtomicBool>, mut tick: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < MAX_RUN {
        if cancelled.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            return true;
        }
        if tick() {
            return false;
        }
        std::thread::sleep(TICK);
    }
    false
}

/// The `ok` path: checkpoints, a metric, the artifact and done.
fn succeed(request: &Value, raw_request: &str, cancelled: &AtomicBool) {
    succeed_as(
        request,
        raw_request,
        cancelled,
        "safetensors",
        Payload::Safetensors,
    );
}

/// [`succeed`], with the artifact reported in `format` and holding
/// `payload`.
fn succeed_as(
    request: &Value,
    raw_request: &str,
    cancelled: &AtomicBool,
    format: &str,
    payload: Payload,
) {
    let output = path_field(request, "output_dir");
    let checkpoints = path_field(request, "checkpoint_dir");
    progress(1, 4);
    checkpoint(&checkpoints, 1);
    progress(2, 4);
    checkpoint(&checkpoints, 2);
    emit(json!({
        "type": "metric",
        "name": "loss",
        "value": 0.25,
        "step": 2,
        "split": "validation"
    }));
    if let Ok(go) = std::env::var(GO_FILE_ENV) {
        let go = PathBuf::from(go);
        if wait(Some(cancelled), || go.exists()) {
            std::process::exit(0);
        }
        if !go.exists() {
            std::process::exit(6);
        }
    }
    let mut env_names: Vec<String> = std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .collect();
    env_names.sort();
    let document = json!({
        "request": serde_json::from_str::<Value>(raw_request).unwrap_or(Value::Null),
        "env_names": env_names,
        "tmpdir": std::env::var("TMPDIR").ok(),
    });
    let bytes = match payload {
        Payload::Safetensors => safetensors(&document),
        Payload::Pickle => PICKLE.to_vec(),
    };
    write_file(&output.join(ARTIFACT), &bytes);
    emit(json!({"type": "artifact", "path": ARTIFACT, "format": format}));
    progress(4, 4);
    emit(json!({"type": "done", "steps": 4, "nondeterminism": ["the stub is deterministic"]}));
}

fn main() {
    let Ok(mode) = std::env::var(MODE_ENV) else {
        eprintln!("ax-training-stub-trainer: a test stub; set {MODE_ENV} to a mode");
        std::process::exit(2);
    };
    let mut reader = BufReader::new(std::io::stdin());
    let mut raw_request = String::new();
    if reader.read_line(&mut raw_request).is_err() || raw_request.trim().is_empty() {
        eprintln!("ax-training-stub-trainer: no request on stdin");
        std::process::exit(2);
    }
    let request: Value = serde_json::from_str(raw_request.trim_end()).unwrap_or(Value::Null);

    // Watch stdin for the cancel control line.
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let cancelled = Arc::clone(&cancelled);
        std::thread::spawn(move || {
            for line in reader.lines() {
                match line {
                    Ok(line) if line.contains("\"cancel\"") => {
                        cancelled.store(true, Ordering::SeqCst);
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            // End of file or a read error: the runner is gone. Stop as if
            // it had sent cancel.
            cancelled.store(true, Ordering::SeqCst);
        });
    }

    let output = path_field(&request, "output_dir");
    let checkpoints = path_field(&request, "checkpoint_dir");
    match mode.as_str() {
        "ok" | "print_env" => {
            hello();
            succeed(&request, &raw_request, &cancelled);
        }
        "bad_format" => {
            hello();
            succeed_as(
                &request,
                &raw_request,
                &cancelled,
                "pickle",
                Payload::Safetensors,
            );
        }
        "pickle_as_safetensors" => {
            hello();
            succeed_as(
                &request,
                &raw_request,
                &cancelled,
                "safetensors",
                Payload::Pickle,
            );
        }
        "bad_metric" => {
            hello();
            emit(json!({"type": "metric", "name": "Loss of /home/secret", "value": 1.0}));
            wait(None, || false);
        }
        "many_metrics" => {
            hello();
            for n in 0..TOO_MANY_METRICS {
                emit(json!({"type": "metric", "name": format!("metric_{n}"), "value": 1.0}));
            }
            wait(None, || false);
        }
        "slow" | "ignore_cancel" => {
            hello();
            checkpoint(&checkpoints, 1);
            write_file(&output.join("partial.bin"), b"partial output");
            let honour = mode == "slow";
            let mut step = 1u64;
            wait(honour.then_some(&*cancelled), || {
                step = step.saturating_add(1);
                emit(json!({"type": "progress", "step": step}));
                false
            });
        }
        "bad_hello" => {
            emit(json!({
                "type": "hello",
                "protocol_version": 99,
                "runtime": "stub",
                "runtime_version": "1.0",
                "methods": ["lora"]
            }));
            wait(None, || false);
        }
        "not_json" => {
            println!("this line is not a protocol event");
            let _ = std::io::stdout().flush();
            wait(None, || false);
        }
        "no_artifact" => {
            hello();
            progress(1, 1);
            emit(json!({"type": "done", "steps": 1}));
        }
        "big_output" => {
            hello();
            let bytes: usize = std::env::var(BYTES_ENV)
                .ok()
                .and_then(|text| text.parse().ok())
                .unwrap_or(2 * 1024 * 1024);
            write_file(&output.join("big.bin"), &vec![0u8; bytes]);
            let mut step = 0u64;
            wait(None, || {
                step = step.saturating_add(1);
                emit(json!({"type": "progress", "step": step}));
                false
            });
        }
        "sleep_forever" => {
            hello();
            wait(None, || false);
        }
        "error" => {
            hello();
            progress(1, 2);
            let message =
                std::env::var(MESSAGE_ENV).unwrap_or_else(|_| "the stub failed".to_string());
            let code = std::env::var(CODE_ENV).unwrap_or_else(|_| "internal_error".to_string());
            emit(json!({"type": "error", "code": code, "message": message}));
            std::process::exit(1);
        }
        "crash_after_checkpoint" => match request["resume_from"].as_str() {
            None => {
                hello();
                progress(1, 4);
                checkpoint(&checkpoints, 1);
                write_file(&output.join("partial.bin"), b"partial output");
                std::process::exit(3);
            }
            Some(resume) => {
                hello();
                if !checkpoints.join(resume).is_file() {
                    emit(json!({
                        "type": "error",
                        "code": "resume_failed",
                        "message": "the checkpoint to resume from is missing"
                    }));
                    std::process::exit(1);
                }
                succeed(&request, &raw_request, &cancelled);
            }
        },
        other => {
            eprintln!("ax-training-stub-trainer: unknown mode {other}");
            std::process::exit(2);
        }
    }
}
