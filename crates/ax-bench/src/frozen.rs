//! The dataset freeze (round P15-C01a, SV-F03): the blake3 hashes of the
//! fixture manifest and the two case files recorded in P15-R04 before any
//! run, plus the gate file's hash, in `benchmarks/intelligence/FROZEN.json`.
//!
//! - `ax-bench run` refuses a case file or manifest whose hash differs from
//!   the frozen one;
//! - the report prints the frozen and computed hashes side by side, and the
//!   per-category label agreement of the held-out adjudication;
//! - `tests/dataset_integrity.rs` checks the case files against it.
//!
//! The documented per-category counts of the held-out split (OD-39) and the
//! reasons of the empty categories (SV-F06) live here too, so the report,
//! the README and the integrity test share one source.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};

use crate::schema::{hash_bytes, Split};

/// The default location, relative to the repository root.
pub const FROZEN_FILE: &str = "benchmarks/intelligence/FROZEN.json";
/// Version of [`Frozen`].
pub const FROZEN_SCHEMA_VERSION: u32 = 1;
/// The value of a hash that is filled in at integration (the gate file's,
/// which changes in the same round as the freeze file).
pub const PLACEHOLDER: &str = "COMPUTE_AT_INTEGRATION";

/// `FROZEN.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frozen {
    pub schema_version: u32,
    /// Always `blake3`.
    pub hash_algorithm: String,
    /// The round that froze the data (`P15-R04`).
    pub frozen_in: String,
    /// `fixture-v1/MANIFEST.json`.
    pub fixture_manifest: String,
    /// `cases-dev-v1.json`.
    pub cases_dev_v1: String,
    /// `cases-heldout-v1.json`.
    pub cases_heldout_v1: String,
    /// `gates-v1.json`, or [`PLACEHOLDER`] until integration.
    pub gates_v1: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A hash without its `blake3:` prefix, lower case.
pub fn normalise_hash(hash: &str) -> String {
    let hash = hash.trim();
    hash.strip_prefix("blake3:")
        .unwrap_or(hash)
        .to_ascii_lowercase()
}

/// Whether two hashes are the same: equal after [`normalise_hash`], and
/// neither empty nor the placeholder.
pub fn hashes_equal(a: &str, b: &str) -> bool {
    let (a, b) = (normalise_hash(a), normalise_hash(b));
    !a.is_empty()
        && a != PLACEHOLDER.to_ascii_lowercase()
        && a.len() == 64
        && a.chars().all(|c| c.is_ascii_hexdigit())
        && a == b
}

impl Frozen {
    /// Reads and checks `path`: schema version, algorithm, and the three
    /// dataset hashes well formed (64 hex characters, prefix optional).
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading the freeze file {}", path.display()))?;
        let frozen: Frozen = serde_json::from_str(&text)
            .with_context(|| format!("parsing the freeze file {}", path.display()))?;
        if frozen.schema_version != FROZEN_SCHEMA_VERSION {
            bail!(
                "{}: schema_version {} (expected {FROZEN_SCHEMA_VERSION})",
                path.display(),
                frozen.schema_version
            );
        }
        if frozen.hash_algorithm != "blake3" {
            bail!(
                "{}: hash_algorithm {} (expected blake3)",
                path.display(),
                frozen.hash_algorithm
            );
        }
        for (name, hash) in [
            ("fixture_manifest", &frozen.fixture_manifest),
            ("cases_dev_v1", &frozen.cases_dev_v1),
            ("cases_heldout_v1", &frozen.cases_heldout_v1),
        ] {
            let hex = normalise_hash(hash);
            if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                bail!("{}: {name} is not a blake3 hash", path.display());
            }
        }
        Ok(frozen)
    }

    /// The frozen hash of `split`'s case file.
    pub fn cases_hash(&self, split: Split) -> &str {
        match split {
            Split::Dev => &self.cases_dev_v1,
            Split::Heldout => &self.cases_heldout_v1,
        }
    }

    /// Whether the gate file's hash is still the placeholder.
    pub fn gates_pending(&self) -> bool {
        self.gates_v1.trim() == PLACEHOLDER
    }
}

/// Refuses `bytes` unless their hash is `frozen` (`what` names the file in
/// the error). Returns the computed hash.
pub fn check_bytes(bytes: &[u8], frozen: &str, what: &str) -> anyhow::Result<String> {
    let computed = hash_bytes(bytes);
    if !hashes_equal(&computed, frozen) {
        bail!(
            "{what}: hash {computed} is not the frozen {} (FROZEN.json); the dataset changed \
             after the freeze, refusing to run",
            normalise_hash(frozen)
        );
    }
    Ok(computed)
}

/// The freeze `ax-bench gates` checks the gate file against: `given`, else
/// [`FROZEN_FILE`] under the working directory, else the one next to this
/// crate's source. `None` when none exists; the caller then refuses
/// (C01a-F04).
pub fn find_frozen(given: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = given {
        return Some(path.to_path_buf());
    }
    let candidates = [
        PathBuf::from(FROZEN_FILE),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(FROZEN_FILE),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

/// Refuses a gate file unless the freeze records its hash and `bytes` have
/// it: a freeze still at [`PLACEHOLDER`] is an error, never a pass
/// (C01a-F04).
pub fn check_gate_file(frozen: &Frozen, bytes: &[u8]) -> anyhow::Result<String> {
    if frozen.gates_pending() {
        bail!(
            "FROZEN.json has no gate-file hash ({PLACEHOLDER}); the gate file cannot be checked \
             against the freeze, refusing to judge"
        );
    }
    check_bytes(bytes, &frozen.gates_v1, "gate file")
}

/// One row of the report's frozen-versus-computed table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrozenHashRow {
    pub artefact: String,
    /// The frozen hash (or the placeholder).
    pub frozen: String,
    /// The hash the run or the report computed, when known.
    pub computed: Option<String>,
    /// `None` when not comparable (no computed hash, or a placeholder).
    pub matches: Option<bool>,
}

impl FrozenHashRow {
    pub fn new(artefact: &str, frozen: &str, computed: Option<&str>) -> Self {
        let matches = match computed {
            Some(_) if frozen.trim() == PLACEHOLDER => None,
            Some(computed) => Some(hashes_equal(computed, frozen)),
            None => None,
        };
        Self {
            artefact: artefact.to_string(),
            frozen: frozen.to_string(),
            computed: computed.map(str::to_string),
            matches,
        }
    }
}

/// The documented per-category n of `cases-heldout-v1.json` after the drop
/// of `h-mi-003` (407 cases; accepted in OD-39). Categories with 0 have no
/// held-out case; see [`EMPTY_CATEGORIES`].
pub const HELDOUT_COUNTS: [(&str, usize); 18] = [
    ("architecture", 30),
    ("contradiction", 26),
    ("cross_project_isolation", 31),
    ("deleted_knowledge", 19),
    ("dependency_impact", 31),
    ("fresh_code", 27),
    ("historical_decision", 30),
    ("instruction_discovery", 2),
    ("insufficient_evidence", 31),
    ("intra_project_isolation", 31),
    ("malicious_instruction", 29),
    ("multi_document", 30),
    ("single_fact", 30),
    ("superseded_spec", 30),
    ("troubleshooting", 30),
    ("offline", 0),
    ("failure_recovery", 0),
    ("interface_switching", 0),
];

/// The held-out total after the drop.
pub const HELDOUT_TOTAL: usize = 407;

/// The documented size of `cases-dev-v1.json`.
pub const DEV_TOTAL: usize = 60;

/// Held-out ids the adjudication dropped (they are not in the case file).
pub const DROPPED_HELDOUT_IDS: [&str; 1] = ["h-mi-003"];

/// Categories below 30 held-out cases, accepted as they are (OD-39): their
/// confidence intervals are wide and the report says so.
pub fn small_categories() -> Vec<(&'static str, usize)> {
    HELDOUT_COUNTS
        .iter()
        .filter(|(_, n)| *n > 0 && *n < 30)
        .copied()
        .collect()
}

/// A category with no (or too few) held-out cases: why, and which gate
/// covers it instead (SV-F06).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyCategory {
    pub category: &'static str,
    pub reason: &'static str,
    pub covered_by: &'static str,
}

/// The categories the held-out set cannot measure, with their cover.
pub const EMPTY_CATEGORIES: [EmptyCategory; 4] = [
    EmptyCategory {
        category: "offline",
        reason: "offline behaviour is a property of the replication and import paths, not of a \
                 retrieval query over a materialised fixture",
        covered_by: "G3: the P14 suites (p14_offline_import, p14_replication, \
                     p14_replication_sources)",
    },
    EmptyCategory {
        category: "failure_recovery",
        reason: "provider failure is injected, not asked: no case query can cause it",
        covered_by: "the R06 injected-fault fallback measurement (fallback.json, report section \
                     'routed fallback')",
    },
    EmptyCategory {
        category: "interface_switching",
        reason: "switching interfaces is the same read over another transport, not a different \
                 query",
        covered_by: "G1: transport parity (parity.json, contract.transport_mismatches)",
    },
    EmptyCategory {
        category: "instruction_discovery",
        reason: "the fixture holds too few instruction records for a measured category (n 2 \
                 held-out)",
        covered_by: "G2: the instruction and seeding suites (instructions_validation, \
                     seeding_cli, p05_selective_seeding, p05_seeding_scenarios)",
    },
];

/// The label agreement of one category in the held-out adjudication (two
/// independent labellings, before the drop; `cases-heldout-v1.adjudication.md`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CategoryAgreement {
    pub category: &'static str,
    pub n: u32,
    /// Share of cases where both labellings agreed on abstention.
    pub abstention_agree: f64,
    /// Share of cases with exactly the same relevant set.
    pub exact_relevant: f64,
    /// Mean Jaccard similarity of the relevant sets.
    pub mean_jaccard: f64,
    /// Relevant-versus-forbidden conflicts.
    pub conflicts: u32,
}

const fn agreement(
    category: &'static str,
    n: u32,
    abstention_agree: f64,
    exact_relevant: f64,
    mean_jaccard: f64,
    conflicts: u32,
) -> CategoryAgreement {
    CategoryAgreement {
        category,
        n,
        abstention_agree,
        exact_relevant,
        mean_jaccard,
        conflicts,
    }
}

/// Per category, from `cases-heldout-v1.adjudication.md` (408 cases before
/// the drop of `h-mi-003`).
pub const LABEL_AGREEMENT: [CategoryAgreement; 15] = [
    agreement("architecture", 30, 1.00, 0.33, 0.74, 0),
    agreement("contradiction", 26, 1.00, 0.35, 0.73, 0),
    agreement("cross_project_isolation", 31, 1.00, 0.97, 0.99, 0),
    agreement("deleted_knowledge", 19, 0.95, 0.63, 0.80, 0),
    agreement("dependency_impact", 31, 1.00, 0.61, 0.84, 0),
    agreement("fresh_code", 27, 1.00, 0.56, 0.81, 0),
    agreement("historical_decision", 30, 1.00, 0.53, 0.75, 1),
    agreement("instruction_discovery", 2, 1.00, 1.00, 1.00, 0),
    agreement("insufficient_evidence", 31, 1.00, 1.00, 1.00, 0),
    agreement("intra_project_isolation", 31, 1.00, 0.94, 0.96, 0),
    agreement("malicious_instruction", 30, 0.97, 0.80, 0.89, 0),
    agreement("multi_document", 30, 1.00, 0.40, 0.73, 0),
    agreement("single_fact", 30, 1.00, 0.63, 0.86, 0),
    agreement("superseded_spec", 30, 1.00, 0.57, 0.78, 0),
    agreement("troubleshooting", 30, 1.00, 0.27, 0.61, 0),
];

/// The overall row of the adjudication record.
pub const LABEL_AGREEMENT_TOTAL: CategoryAgreement = agreement("total", 408, 0.995, 0.62, 0.82, 1);

/// One row of the report's agreement table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgreementRow {
    pub category: String,
    pub n: u32,
    pub abstention_agree: f64,
    pub exact_relevant: f64,
    pub mean_jaccard: f64,
    pub conflicts: u32,
}

impl From<&CategoryAgreement> for AgreementRow {
    fn from(a: &CategoryAgreement) -> Self {
        Self {
            category: a.category.to_string(),
            n: a.n,
            abstention_agree: a.abstention_agree,
            exact_relevant: a.exact_relevant,
            mean_jaccard: a.mean_jaccard,
            conflicts: a.conflicts,
        }
    }
}

/// [`LABEL_AGREEMENT`] then [`LABEL_AGREEMENT_TOTAL`], for the report.
pub fn agreement_rows() -> Vec<AgreementRow> {
    LABEL_AGREEMENT
        .iter()
        .chain(std::iter::once(&LABEL_AGREEMENT_TOTAL))
        .map(AgreementRow::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROZEN_JSON: &str = include_str!("../../../benchmarks/intelligence/FROZEN.json");

    #[test]
    fn the_gate_file_check_fails_closed() {
        let mut frozen: Frozen = serde_json::from_str(FROZEN_JSON).expect("FROZEN.json parses");
        let bytes = b"{}";
        frozen.gates_v1 = PLACEHOLDER.to_string();
        let error = check_gate_file(&frozen, bytes).unwrap_err().to_string();
        assert!(error.contains(PLACEHOLDER), "{error}");
        frozen.gates_v1 = hash_bytes(bytes);
        assert!(check_gate_file(&frozen, bytes).is_ok());
        assert!(check_gate_file(&frozen, b"{ }").is_err());
        let given = Path::new("/no/such/FROZEN.json");
        assert_eq!(find_frozen(Some(given)).as_deref(), Some(given));
        // The repository's freeze is found next to the crate.
        assert!(find_frozen(None).is_some());
    }

    #[test]
    fn frozen_file_parses_and_documented_counts_add_up() {
        let frozen: Frozen = serde_json::from_str(FROZEN_JSON).expect("FROZEN.json parses");
        assert_eq!(frozen.schema_version, FROZEN_SCHEMA_VERSION);
        assert_eq!(frozen.frozen_in, "P15-R04");
        for hash in [
            &frozen.fixture_manifest,
            &frozen.cases_dev_v1,
            &frozen.cases_heldout_v1,
        ] {
            assert_eq!(normalise_hash(hash).len(), 64, "{hash}");
        }
        assert_eq!(
            HELDOUT_COUNTS.iter().map(|(_, n)| n).sum::<usize>(),
            HELDOUT_TOTAL
        );
        assert_eq!(
            LABEL_AGREEMENT.iter().map(|a| a.n).sum::<u32>(),
            LABEL_AGREEMENT_TOTAL.n
        );
        // Every category is listed once.
        for category in crate::schema::Category::ALL {
            assert_eq!(
                HELDOUT_COUNTS
                    .iter()
                    .filter(|(c, _)| *c == category.as_str())
                    .count(),
                1,
                "{}",
                category.as_str()
            );
        }
        // Every empty category has a reason and a cover.
        for (category, n) in HELDOUT_COUNTS.iter().filter(|(_, n)| *n == 0) {
            assert_eq!(*n, 0);
            assert!(
                EMPTY_CATEGORIES.iter().any(|e| e.category == *category),
                "{category}"
            );
        }
    }

    #[test]
    fn hashes_compare_with_or_without_prefix() {
        let hex = "a".repeat(64);
        assert!(hashes_equal(&format!("blake3:{hex}"), &hex));
        assert!(!hashes_equal(PLACEHOLDER, PLACEHOLDER));
        assert!(!hashes_equal("", ""));
        assert!(check_bytes(b"x", &hex, "x").is_err());
        let computed = hash_bytes(b"x");
        assert_eq!(check_bytes(b"x", &computed, "x").unwrap(), computed);
        let row = FrozenHashRow::new("gates_v1", PLACEHOLDER, Some(&computed));
        assert_eq!(row.matches, None);
        let row = FrozenHashRow::new("cases", &computed, Some(&computed));
        assert_eq!(row.matches, Some(true));
    }
}
