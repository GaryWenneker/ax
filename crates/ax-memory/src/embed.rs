//! Local text embeddings for hybrid recall.
//!
//! Feature hashing over word tokens and character trigrams into a
//! fixed 256-dim vector (L2-normalized). Every build uses this hash.
//! The stored model name is `hash-v1`.

pub const EMBED_DIM: usize = 256;

/// Model name stored on every newly embedded row.
pub const ACTIVE_MODEL: &str = "hash-v1";

/// What Settings and `GET /api/memory/embed-status` report.
pub struct EmbedStatus {
    pub backend: &'static str,
    pub model: &'static str,
}

pub fn embed_status() -> EmbedStatus {
    EmbedStatus {
        backend: "hash",
        model: ACTIVE_MODEL,
    }
}

/// Recall weights (vector / text / graph proximity). The text ranking decides
/// the order of the memories it found. The vector leg adds the memories it
/// alone found, and with these weights its best one stands below the first 60
/// of the text leg. The two legs were summed before, the vector leg at 0.5 and
/// the text leg at 0.3: a memory the hash happened to place first then
/// outranked the best text match, and recall scored below plain BM25 on
/// LongMemEval-S and LoCoMo (`specs/2026-12-24-recall-ranking/EVIDENCE.md`).
pub const WEIGHT_VECTOR: f64 = 0.5;
pub const WEIGHT_FTS: f64 = 1.0;
pub const WEIGHT_GRAPH: f64 = 0.2;

/// A vector hit at or below this cosine is noise, on the hot set and the archive alike.
pub const MIN_VECTOR_SIMILARITY: f32 = 0.1;

/// FNV-1a — stable across platforms and runs (unlike `DefaultHasher`).
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn add_feature(vec: &mut [f32; EMBED_DIM], feature: &[u8], weight: f32) {
    let h = fnv1a(feature);
    let idx = (h % EMBED_DIM as u64) as usize;
    // Second hash bit decides sign, which reduces collision bias.
    let sign = if (h >> 32) & 1 == 0 { 1.0 } else { -1.0 };
    vec[idx] += sign * weight;
}

/// Embedding plus the model id stored on the row.
pub fn embed_labeled(text: &str) -> (Vec<f32>, &'static str) {
    (embed_text_hash(text), ACTIVE_MODEL)
}

pub fn embed_text(text: &str) -> Vec<f32> {
    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| {
        tracing::info!(
            backend = "hash",
            model = ACTIVE_MODEL,
            "embed backend selected"
        );
    });
    embed_text_hash(text)
}

fn embed_text_hash(text: &str) -> Vec<f32> {
    let mut vec = [0.0f32; EMBED_DIM];
    let lower = text.to_lowercase();

    for token in lower.split(|c: char| !c.is_alphanumeric() && c != '_') {
        if token.len() < 2 {
            continue;
        }
        add_feature(&mut vec, token.as_bytes(), 2.0);

        let chars: Vec<char> = token.chars().collect();
        if chars.len() >= 3 {
            for window in chars.windows(3) {
                let tri: String = window.iter().collect();
                add_feature(&mut vec, tri.as_bytes(), 1.0);
            }
        }
    }

    let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 0.0 {
        for v in vec.iter_mut() {
            *v /= norm;
        }
    }
    vec.to_vec()
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    // Vectors are already L2-normalized, so the dot product is the cosine.
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub fn embedding_to_blob(embedding: &[f32]) -> Vec<u8> {
    embedding.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn embedding_blob_byte_len(dim: usize) -> usize {
    dim * std::mem::size_of::<f32>()
}

/// Cheap shape check before decoding a neural_embedding BLOB.
pub fn blob_matches_embedding_dim(blob: &[u8], dim: usize) -> bool {
    blob.len() == embedding_blob_byte_len(dim)
}

pub fn blob_to_embedding(blob: &[u8]) -> Option<Vec<f32>> {
    if blob.is_empty() || !blob.len().is_multiple_of(4) {
        return None;
    }
    Some(
        blob.as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
    )
}

/// Reciprocal Rank Fusion constant (standard k=60).
const RRF_K: f64 = 60.0;

pub fn rrf_score(rank: usize) -> f64 {
    1.0 / (RRF_K + rank as f64 + 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_texts_have_cosine_one() {
        let a = embed_text("reinstall the ax cli after building");
        let b = embed_text("reinstall the ax cli after building");
        assert!((cosine(&a, &b) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn related_texts_beat_unrelated() {
        let target = embed_text("tokenizer counts BPE tokens for cost estimation");
        let related = embed_text("token counting with a BPE tokeniser for costs");
        let unrelated = embed_text("git branch cleanup after merge");
        assert!(cosine(&target, &related) > cosine(&target, &unrelated));
    }

    #[test]
    fn typos_still_score_high() {
        let a = embed_text("reinstall binary");
        let b = embed_text("reinstal binry");
        assert!(cosine(&a, &b) > 0.4, "got {}", cosine(&a, &b));
    }

    #[test]
    fn the_only_embedding_model_is_hash_v1() {
        let (vector, model) = embed_labeled("hash vectors in every build");
        assert_eq!(model, "hash-v1");
        assert_eq!(vector.len(), EMBED_DIM);
        assert_eq!(embed_text("hash vectors in every build"), vector);
        let status = embed_status();
        assert_eq!(status.backend, "hash");
        assert_eq!(status.model, "hash-v1");
    }

    #[test]
    fn blob_roundtrip() {
        let e = embed_text("some text");
        let blob = embedding_to_blob(&e);
        let back = blob_to_embedding(&blob).unwrap();
        assert_eq!(e, back);
    }

    #[test]
    fn blob_dim_mismatch_skips_decode() {
        let hash_blob = embedding_to_blob(&embed_text("neural perf"));
        assert!(blob_matches_embedding_dim(&hash_blob, EMBED_DIM));
        assert!(!blob_matches_embedding_dim(&hash_blob, 64));
        let short = hash_blob[..64].to_vec();
        assert!(!blob_matches_embedding_dim(&short, EMBED_DIM));
    }
}
