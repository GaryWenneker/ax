//! Persisted graph node ids.
//!
//! Node ids are primary keys in `ax.db`, edge endpoints, memory and cue
//! links, community rows and replica keys, so they must come out the same
//! from every build. std's `DefaultHasher` gives no such promise across
//! Rust releases; BLAKE3 is a fixed, specified function.

/// The id of the node `qualified_name` in `file_path`: the first 16 hex
/// digits of BLAKE3 over the length-prefixed path and the name.
pub fn stable_node_id(file_path: &str, qualified_name: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&(file_path.len() as u64).to_le_bytes());
    hasher.update(file_path.as_bytes());
    hasher.update(qualified_name.as_bytes());
    hasher.finalize().to_hex()[..16].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pinned: a change here renumbers every stored node, so it must come
    /// with an EXTRACTION_VERSION bump.
    #[test]
    fn ids_are_pinned_across_builds() {
        assert_eq!(stable_node_id("src/a.rs", "src/a.rs::f"), GOLDEN_A);
        assert_ne!(
            stable_node_id("src/a.rs", "f"),
            stable_node_id("src/a.r", "sf")
        );
        assert_eq!(stable_node_id("x", "y").len(), 16);
    }

    pub(crate) const GOLDEN_A: &str = "884313ef7658bdc9";
}
