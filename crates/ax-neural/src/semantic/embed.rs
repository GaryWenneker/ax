//! The pure-Rust embedder: tract runs the int8 ONNX model, tokenizers (fancy-regex, no C)
//! splits the text. Mean pooling over the attention mask, then L2 normalisation.

use super::{model_dir, FileRole, ModelSpec};
use std::sync::{Arc, Mutex, PoisonError};
use tract_onnx::prelude::*;

type Plan = TypedRunnableModel;

struct Loaded {
    id: &'static str,
    plan: Arc<Plan>,
    tokenizer: Arc<tokenizers::Tokenizer>,
    /// Whether the model takes `token_type_ids` as well.
    token_types: bool,
}

/// One model kept loaded per process; loading takes about half a second.
static LOADED: Mutex<Option<Loaded>> = Mutex::new(None);
/// Texts embedded at the same time, at most.
const MAX_WORKERS: usize = 4;

fn load(spec: &'static ModelSpec) -> Result<Loaded, String> {
    let dir = model_dir(spec.id)?;
    let model_path = dir.join(FileRole::Model.local_name());
    let tokenizer_path = dir.join(FileRole::Tokenizer.local_name());
    // The tokenizer (a 17 MB JSON for the multilingual models) and the model
    // are read side by side: a command that loads them for one search waited
    // for one after the other.
    let (tokenizer, model) = std::thread::scope(|scope| {
        let tokenizer = scope.spawn(|| load_tokenizer(spec, &tokenizer_path));
        let model = load_plan(&model_path);
        (
            tokenizer
                .join()
                .unwrap_or_else(|_| Err("reading the tokenizer panicked".into())),
            model,
        )
    });
    let tokenizer = tokenizer?;
    let (plan, inputs) = model?;
    Ok(Loaded {
        id: spec.id,
        plan,
        tokenizer: Arc::new(tokenizer),
        token_types: inputs >= 3,
    })
}

fn load_tokenizer(
    spec: &'static ModelSpec,
    path: &std::path::Path,
) -> Result<tokenizers::Tokenizer, String> {
    let mut tokenizer = tokenizers::Tokenizer::from_file(path)
        .map_err(|e| format!("read tokenizer {}: {e}", path.display()))?;
    tokenizer
        .with_truncation(Some(tokenizers::TruncationParams {
            max_length: spec.max_tokens,
            ..Default::default()
        }))
        .map_err(|e| format!("tokenizer truncation: {e}"))?;
    tokenizer.with_padding(None);
    Ok(tokenizer)
}

/// The runnable model and how many inputs it takes.
fn load_plan(path: &std::path::Path) -> Result<(Arc<Plan>, usize), String> {
    let model = tract_onnx::onnx()
        .model_for_path(path)
        .map_err(|e| format!("read model {}: {e}", path.display()))?;
    let inputs = model.input_outlets().map_err(|e| e.to_string())?.len();
    let plan = model
        .into_optimized()
        .and_then(|m| m.into_runnable())
        .map_err(|e| format!("prepare model {}: {e}", path.display()))?;
    Ok((plan, inputs))
}

fn loaded(
    spec: &'static ModelSpec,
) -> Result<(Arc<Plan>, Arc<tokenizers::Tokenizer>, bool), String> {
    let mut guard = LOADED.lock().unwrap_or_else(PoisonError::into_inner);
    if guard.as_ref().is_none_or(|l| l.id != spec.id) {
        *guard = Some(load(spec)?);
    }
    let l = guard.as_ref().expect("just loaded");
    Ok((l.plan.clone(), l.tokenizer.clone(), l.token_types))
}

/// Drops the loaded model (after a remove), so its file is not held open.
#[allow(dead_code)]
pub fn unload() {
    *LOADED.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// One normalised vector per text, the texts already prefixed.
pub fn embed(spec: &'static ModelSpec, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
    let (plan, tokenizer, token_types) = loaded(spec)?;
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(MAX_WORKERS)
        .min(texts.len());
    if workers < 2 {
        return texts
            .iter()
            .map(|text| embed_one(&plan, &tokenizer, token_types, text))
            .collect();
    }
    // Several texts (the candidates of a rerank, a batch of memories without a
    // vector) are embedded side by side; the order of the result is the order
    // of `texts`.
    let size = texts.len().div_ceil(workers);
    let parts: Vec<Result<Vec<Vec<f32>>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = texts
            .chunks(size)
            .map(|chunk| {
                let (plan, tokenizer) = (&plan, &tokenizer);
                scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|text| embed_one(plan, tokenizer, token_types, text))
                        .collect::<Result<Vec<_>, String>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("embedding a text panicked".into()))
            })
            .collect()
    });
    let mut out = Vec::with_capacity(texts.len());
    for part in parts {
        out.extend(part?);
    }
    Ok(out)
}

fn embed_one(
    plan: &Arc<Plan>,
    tokenizer: &tokenizers::Tokenizer,
    token_types: bool,
    text: &str,
) -> Result<Vec<f32>, String> {
    let enc = tokenizer
        .encode(text, true)
        .map_err(|e| format!("tokenize: {e}"))?;
    let ids: Vec<i64> = enc.get_ids().iter().map(|&x| x as i64).collect();
    let n = ids.len().max(1);
    let ids = if ids.is_empty() { vec![0] } else { ids };
    let mask: Vec<i64> = enc.get_attention_mask().iter().map(|&x| x as i64).collect();
    let mask = if mask.len() == n { mask } else { vec![1; n] };
    let shape = |v: Vec<i64>| {
        tract_ndarray::Array2::from_shape_vec((1, n), v)
            .map(|a| a.into_tvalue())
            .map_err(|e| e.to_string())
    };
    let mut inputs: TVec<TValue> = tvec![shape(ids)?, shape(mask.clone())?];
    if token_types {
        inputs.push(shape(vec![0; n])?);
    }
    let out = plan.run(inputs).map_err(|e| format!("run model: {e}"))?;
    let hidden = out[0]
        .to_plain_array_view::<f32>()
        .map_err(|e| format!("model output: {e}"))?;
    let dims = hidden.shape();
    if dims.len() != 3 {
        return Err(format!("unexpected model output shape {dims:?}"));
    }
    let d = dims[2];
    let mut v = vec![0f32; d];
    let mut weight = 0f32;
    for (t, &m) in mask.iter().enumerate().take(dims[1]) {
        if m == 0 {
            continue;
        }
        weight += 1.0;
        for (k, slot) in v.iter_mut().enumerate() {
            *slot += hidden[[0, t, k]];
        }
    }
    let weight = weight.max(1.0);
    v.iter_mut().for_each(|x| *x /= weight);
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::super::*;

    fn dot(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(x, y)| x * y).sum()
    }

    /// Loads the real e5 model when this computer has it; CI has none and skips.
    #[test]
    fn e5_finds_an_english_memory_with_a_dutch_query() {
        let local = Path::new(tests::LOCAL_MODELS);
        if !local.join("multilingual-e5-small-int8.onnx").is_file() {
            eprintln!("skipped: {} not present", tests::LOCAL_MODELS);
            return;
        }
        tests::with_models_dir(|_| {
            import_from_folder("multilingual-e5-small", local).unwrap();
            let spec = spec("multilingual-e5-small").unwrap();
            let docs = embed_passages(
                spec,
                &[
                    "SQLite lock contention in usage.db: writers wait on the database lock".into(),
                    "XML colour highlighting in the code viewer".into(),
                ],
            )
            .unwrap();
            assert_eq!(docs[0].len(), 384);
            let norm: f32 = dot(&docs[0], &docs[0]);
            assert!((norm - 1.0).abs() < 1e-3);
            let q = embed_query(spec, "wanneer onderzochten we database vergrendeling").unwrap();
            let (lock, xml) = (dot(&q, &docs[0]), dot(&q, &docs[1]));
            assert!(lock > xml, "lock {lock} xml {xml}");
        });
    }

    #[test]
    fn minilm_runs_in_tract_too() {
        let local = Path::new(tests::LOCAL_MODELS);
        if !local
            .join("paraphrase-multilingual-minilm-l12-v2-int8.onnx")
            .is_file()
        {
            eprintln!("skipped: {} not present", tests::LOCAL_MODELS);
            return;
        }
        tests::with_models_dir(|_| {
            import_from_folder("paraphrase-multilingual-minilm-l12-v2", local).unwrap();
            let spec = spec("paraphrase-multilingual-minilm-l12-v2").unwrap();
            let docs = embed_passages(
                spec,
                &[
                    "SQLite lock contention in usage.db".into(),
                    "XML colour highlighting".into(),
                ],
            )
            .unwrap();
            let q = embed_query(spec, "database vergrendeling").unwrap();
            assert!(dot(&q, &docs[0]) > dot(&q, &docs[1]));
        });
    }
}
