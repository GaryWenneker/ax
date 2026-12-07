//! Near-duplicate detection (decision 5, P06.C).
//!
//! Exact duplicates (the same normalised statement of the same type) share
//! a knowledge id and are one record already. Near-duplicates (token
//! Jaccard similarity of at least
//! [`crate::canonical::NEAR_DUPLICATE_THRESHOLD`], the rule of
//! [`crate::canonical::is_near_duplicate`]) are only linked, never merged.
//!
//! Bounds: the engine compares each record written in a run with the live
//! records of the same knowledge type, never across types. That is
//! O(changed × live of that type) token-set comparisons, each
//! O(tokens). A size filter skips pairs that cannot reach the threshold
//! (Jaccard ≤ smaller / larger set size), and the run stops comparing after
//! [`DEFAULT_MAX_COMPARISONS`] pairs (or `RunOptions::max_comparisons`) and
//! reports `analysis_truncated`.

use std::collections::BTreeSet;

use crate::canonical::{
    is_near_duplicate, jaccard, statement_similarity, NEAR_DUPLICATE_THRESHOLD,
};

/// Pairs compared per run, conflicts and near-duplicates together.
pub const DEFAULT_MAX_COMPARISONS: u64 = 250_000;

/// The similarity of two token sets when they are near-duplicates.
pub fn near_duplicate_tokens(a: &BTreeSet<String>, b: &BTreeSet<String>) -> Option<f64> {
    let smaller = a.len().min(b.len());
    let larger = a.len().max(b.len());
    if larger == 0 || (smaller as f64) < NEAR_DUPLICATE_THRESHOLD * (larger as f64) {
        return None;
    }
    let similarity = jaccard(a, b);
    (similarity >= NEAR_DUPLICATE_THRESHOLD).then_some(similarity)
}

/// The similarity of two statements when they are near-duplicates. The
/// same decision as [`is_near_duplicate`].
pub fn near_duplicate(a: &str, b: &str) -> Option<f64> {
    is_near_duplicate(a, b).then(|| statement_similarity(a, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canonical::tokens;

    #[test]
    fn near_duplicates_are_found_and_others_are_not() {
        let a = "The knowledge store keeps lineage for every derived record in its own table";
        let b =
            "The knowledge store keeps lineage for every derived record in its own sqlite table";
        let similarity = near_duplicate(a, b).expect("near duplicate");
        assert!(similarity > 0.9 && similarity < 1.0);
        assert_eq!(
            near_duplicate_tokens(&tokens(a), &tokens(b)),
            Some(similarity)
        );
        assert_eq!(
            near_duplicate(
                "Always run the formatter before every commit",
                "Never run the formatter before every commit"
            ),
            None
        );
        assert_eq!(
            near_duplicate_tokens(&BTreeSet::new(), &BTreeSet::new()),
            None
        );
    }

    #[test]
    fn the_size_filter_never_hides_a_match() {
        let a = tokens("a b c d");
        let b = tokens("a b c d e");
        assert!(near_duplicate_tokens(&a, &b).is_some());
        let c = tokens("a b c");
        assert!(near_duplicate_tokens(&c, &b).is_none());
    }
}
