//! Runs the answer model: quantized Qwen2 from GGUF with candle, on the GPU (Metal) on a
//! Mac and on the CPU elsewhere (or with AX_ANSWER_DEVICE=cpu).
//! Loaded once per process and kept; one generation at a time. A system prompt is
//! computed once and its KV cache kept, so an answer only reads its own question.

use super::super::{model_dir, FileRole, ModelSpec};
use super::qwen2::ModelWeights;
use super::{system_block, JobSink};
use candle_core::{quantized::gguf_file, Device, Tensor};
use candle_transformers::generation::{LogitsProcessor, Sampling};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

type Kv = Vec<Option<(Tensor, Tensor)>>;

struct Loaded {
    id: &'static str,
    device: Device,
    model: ModelWeights,
    tokenizer: tokenizers::Tokenizer,
    eos: Vec<u32>,
    /// System prompt -> (its token count, the KV cache after it).
    prefixes: Vec<(&'static str, usize, Kv)>,
    /// The last prompt read (system, user tokens) and the KV cache right after it: a
    /// follow-up over the same facts starts with the same tokens and reads only the rest.
    last: Option<(&'static str, Vec<u32>, Kv)>,
}

/// Tokens a prompt must share with the last one before its KV cache is reused.
const MIN_REUSE: usize = 32;

/// How many tokens two prompts share from the start.
fn common_prefix(a: &[u32], b: &[u32]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

/// The KV cache cut back to its first `len` positions.
fn kv_truncate(kv: &Kv, len: usize) -> Result<Kv, String> {
    kv.iter()
        .map(|layer| {
            layer
                .as_ref()
                .map(|(k, v)| -> Result<(Tensor, Tensor), String> {
                    let k = k
                        .narrow(2, 0, len)
                        .and_then(|t| t.contiguous())
                        .map_err(err)?;
                    let v = v
                        .narrow(2, 0, len)
                        .and_then(|t| t.contiguous())
                        .map_err(err)?;
                    Ok((k, v))
                })
                .transpose()
        })
        .collect()
}

static MODEL: Mutex<Option<Loaded>> = Mutex::new(None);
/// The id of the loaded model, readable without waiting for a running generation.
static LOADED_ID: Mutex<Option<&'static str>> = Mutex::new(None);

pub(super) fn loaded_id() -> Option<&'static str> {
    *LOADED_ID.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn unload() {
    if let Ok(mut guard) = MODEL.try_lock() {
        *guard = None;
        *LOADED_ID.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The device the model runs on: Metal on a Mac when it works, else the CPU.
fn device() -> Device {
    let forced_cpu = std::env::var("AX_ANSWER_DEVICE").is_ok_and(|v| v.eq_ignore_ascii_case("cpu"));
    #[cfg(target_os = "macos")]
    if !forced_cpu {
        if let Ok(d) = Device::new_metal(0) {
            return d;
        }
    }
    let _ = forced_cpu;
    Device::Cpu
}

/// Which device the loaded model runs on ("metal" or "cpu"); None when none is loaded.
pub(super) fn device_name() -> Option<&'static str> {
    let guard = MODEL.try_lock().ok()?;
    guard
        .as_ref()
        .map(|l| if l.device.is_metal() { "metal" } else { "cpu" })
}

fn load(spec: &'static ModelSpec) -> Result<Loaded, String> {
    let dir = model_dir(spec.id)?;
    let weights = dir.join(FileRole::Weights.local_name());
    let mut file = std::fs::File::open(&weights)
        .map_err(|e| format!("cannot open {}: {e}", weights.display()))?;
    let content = gguf_file::Content::read(&mut file).map_err(err)?;
    let mut device = device();
    let model = match ModelWeights::from_gguf(content, &mut file, &device) {
        Ok(m) => m,
        Err(_) if !device.is_cpu() => {
            // A GPU that cannot hold the model: the CPU always can.
            device = Device::Cpu;
            let mut file = std::fs::File::open(&weights).map_err(err)?;
            let content = gguf_file::Content::read(&mut file).map_err(err)?;
            ModelWeights::from_gguf(content, &mut file, &device).map_err(err)?
        }
        Err(e) => return Err(err(e)),
    };
    let tokenizer = tokenizers::Tokenizer::from_file(dir.join(FileRole::Tokenizer.local_name()))
        .map_err(err)?;
    let eos = ["<|im_end|>", "<|endoftext|>"]
        .iter()
        .filter_map(|t| tokenizer.token_to_id(t))
        .collect();
    Ok(Loaded {
        id: spec.id,
        device,
        model,
        tokenizer,
        eos,
        prefixes: Vec::new(),
        last: None,
    })
}

fn with_model<T>(
    spec: &'static ModelSpec,
    f: impl FnOnce(&mut Loaded) -> Result<T, String>,
) -> Result<T, String> {
    let mut guard = MODEL.lock().unwrap_or_else(|e| e.into_inner());
    if guard.as_ref().map(|l| l.id) != Some(spec.id) {
        *guard = None;
        *guard = Some(load(spec)?);
        *LOADED_ID.lock().unwrap_or_else(|e| e.into_inner()) = Some(spec.id);
    }
    f(guard.as_mut().expect("loaded above"))
}

/// Loads the model and computes the system prompts ax uses, so the first call is quick.
pub(super) fn ensure_loaded(spec: &'static ModelSpec) -> Result<(), String> {
    with_model(spec, |m| {
        for system in super::KNOWN_SYSTEM_PROMPTS {
            prefix(m, system)?;
        }
        Ok(())
    })
}

fn tokens(m: &Loaded, text: &str) -> Result<Vec<u32>, String> {
    Ok(m.tokenizer
        .encode(text, false)
        .map_err(err)?
        .get_ids()
        .to_vec())
}

fn forward(m: &mut Loaded, ids: &[u32], pos: usize) -> Result<Tensor, String> {
    let input = Tensor::new(ids, &m.device)
        .and_then(|t| t.unsqueeze(0))
        .map_err(err)?;
    m.model
        .forward(&input, pos)
        .and_then(|l| l.squeeze(0))
        .map_err(err)
}

/// The KV cache after `system`, computed once. Returns its length in tokens.
fn prefix(m: &mut Loaded, system: &'static str) -> Result<usize, String> {
    if let Some((_, len, kv)) = m.prefixes.iter().find(|(s, _, _)| *s == system) {
        let (len, kv) = (*len, kv.clone());
        m.model.kv_restore(&kv);
        return Ok(len);
    }
    m.model.clear_kv_cache();
    let ids = tokens(m, &system_block(system))?;
    forward(m, &ids, 0)?;
    let kv = m.model.kv_snapshot();
    m.prefixes.push((system, ids.len(), kv));
    Ok(ids.len())
}

pub(super) fn generate(
    spec: &'static ModelSpec,
    system: &'static str,
    user: &str,
    max_tokens: usize,
    sink: &JobSink,
) -> Result<(), String> {
    let stop = AtomicBool::new(false);
    let mut on_text = |piece: &str| sink.push(piece);
    run(
        spec,
        system,
        user,
        max_tokens,
        &mut on_text,
        &stop,
        Some(sink),
    )
}

pub(super) fn generate_with(
    spec: &'static ModelSpec,
    system: &'static str,
    user: &str,
    max_tokens: usize,
    on_text: &mut dyn FnMut(&str),
    stop: &AtomicBool,
) -> Result<(), String> {
    run(spec, system, user, max_tokens, on_text, stop, None)
}

/// How hard a token already written is held back, and over how many tokens.
const REPEAT_PENALTY: f32 = 1.15;
const REPEAT_WINDOW: usize = 256;

/// Tokens of the user turn the model reads at most; a longer one keeps its end.
const MAX_USER_TOKENS: usize = 1_536;

fn run(
    spec: &'static ModelSpec,
    system: &'static str,
    user: &str,
    max_tokens: usize,
    on_text: &mut dyn FnMut(&str),
    stop: &AtomicBool,
    sink: Option<&JobSink>,
) -> Result<(), String> {
    let stopped = || stop.load(Ordering::SeqCst) || sink.is_some_and(JobSink::cancelled);
    with_model(spec, |m| {
        if stopped() {
            return Ok(());
        }
        let start = prefix(m, system)?;
        let mut ids = tokens(m, user)?;
        if ids.len() > MAX_USER_TOKENS {
            ids.drain(..ids.len() - MAX_USER_TOKENS);
        }
        let mut sampler = LogitsProcessor::from_sampling(42, Sampling::ArgMax);
        let trace = std::env::var_os("AX_ANSWER_TRACE").is_some();
        let t0 = std::time::Instant::now();
        let prompt_tokens = ids.len();
        // Reuse the KV cache of the last prompt for the tokens this one shares with it
        // (always keep one token to read, for the logits).
        let shared = match &m.last {
            Some((s, prev, _)) if *s == system => common_prefix(prev, &ids).min(ids.len() - 1),
            _ => 0,
        };
        let mut logits = if shared >= MIN_REUSE {
            let kv = kv_truncate(&m.last.as_ref().expect("matched above").2, start + shared)?;
            m.model.kv_restore(&kv);
            forward(m, &ids[shared..], start + shared)?
        } else {
            forward(m, &ids, start)?
        };
        m.last = Some((system, ids.clone(), m.model.kv_snapshot()));
        if trace {
            // The GPU runs ahead of the CPU: wait for it so the prefill time is real.
            let _ = m.device.synchronize();
        }
        let prefill_ms = t0.elapsed().as_millis();
        let mut pos = start + ids.len();
        let mut out: Vec<u32> = Vec::new();
        let mut shown = 0usize;
        if system == super::SYSTEM_PROMPT {
            // The reaction: the model picks among the reactions ax shows (the one whose
            // first token it rates highest), so the first line is always one emoji.
            let scores: Vec<f32> = logits
                .to_device(&Device::Cpu)
                .and_then(|l| l.to_vec1())
                .map_err(err)?;
            let mut best: Option<(f32, Vec<u32>)> = None;
            for emoji in super::REACTIONS {
                let ids = tokens(m, emoji)?;
                let score = ids
                    .first()
                    .and_then(|id| scores.get(*id as usize))
                    .copied()
                    .unwrap_or(f32::MIN);
                if best.as_ref().is_none_or(|(s, _)| score > *s) {
                    best = Some((score, ids));
                }
            }
            if let Some((_, mut forced)) = best {
                forced.extend(tokens(m, "\n")?);
                logits = forward(m, &forced, pos)?;
                pos += forced.len();
                out.extend(&forced);
                let text = m.tokenizer.decode(&out, true).map_err(err)?;
                on_text(&text);
                shown = text.len();
            }
        }
        let mut next = sampler.sample(&logits).map_err(err)?;
        for _ in 0..max_tokens {
            if m.eos.contains(&next) || stopped() {
                break;
            }
            out.push(next);
            // Decode the whole tail so multi-byte characters (emoji) come out whole.
            let text = m.tokenizer.decode(&out, true).map_err(err)?;
            if text.len() > shown && !text.ends_with('\u{FFFD}') && text.is_char_boundary(shown) {
                on_text(&text[shown..]);
                shown = text.len();
            }
            // A model that starts a line it already wrote is looping: stop it there.
            if super::repeats_earlier_line(&text) {
                break;
            }
            let logits = forward(m, &[next], pos)?;
            pos += 1;
            // Penalise every token already written (not only the last few): a summary that
            // says the same thing twice is worse than a short one.
            let from = out.len().saturating_sub(REPEAT_WINDOW);
            let logits = candle_transformers::utils::apply_repeat_penalty(
                &logits,
                REPEAT_PENALTY,
                &out[from..],
            )
            .map_err(err)?;
            next = sampler.sample(&logits).map_err(err)?;
        }
        if trace {
            let decode = t0.elapsed().as_millis().saturating_sub(prefill_ms).max(1);
            eprintln!(
                "[answer] {} prompt {prompt_tokens} tok (after {start} cached, {shared} reused), prefill {prefill_ms} ms ({:.0} tok/s), decode {} tok in {decode} ms ({:.1} tok/s)",
                if m.device.is_metal() { "metal" } else { "cpu" },
                prompt_tokens as f64 * 1000.0 / prefill_ms.max(1) as f64,
                out.len(),
                out.len() as f64 * 1000.0 / decode as f64
            );
        }
        Ok(())
    })
}
