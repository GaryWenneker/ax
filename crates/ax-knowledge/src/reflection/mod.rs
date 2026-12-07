//! Reflections (spec AX-SPEC-INTELLIGENCE-001 §5.2, phase P07): question
//! and answer items derived from verified knowledge records, kept in their
//! own store with exact evidence lineage (ADR-005).
//!
//! - [`model`]: the reflection record, its categories and vocabulary, the
//!   reflection id and the content hash (P07 decision 3).
//! - [`schema`] and [`store`]: `<learned-memory root>/<project>/reflections/
//!   reflections.db`, its own versioned schema, the dataset state, the
//!   build log and the per-project build lock (decision 7).
//! - [`Generator`]: the contract every generator implements (decision 2).
//!   Generators are deterministic, local and template-based; the template
//!   generators themselves live in `reflection::generate` (P07-R02).
//!
//! Nothing here runs a model, reaches the network or transfers anything
//! (`crate::transfer` still denies every transfer, T2). Source text is data:
//! a generator never follows it (T3).

use std::collections::BTreeMap;

use crate::canonical::HASH_PREFIX;
use crate::error::{KnowledgeError, Result};
use crate::model::{Conflict, KnowledgeRecord, NearDuplicate};

/// A closed set of names stored as text. Generates `ALL`, `as_str`, `parse`
/// and `Display`; serde uses the same names. A copy of the macro in
/// `crate::model`, which is private to that module.
macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident => $text:literal ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord,
            serde::Serialize, serde::Deserialize,
        )]
        pub enum $name {
            $( $(#[$vmeta])* #[serde(rename = $text)] $variant ),+
        }

        impl $name {
            /// Every value, in declaration order.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The stored and serialised name.
            pub fn as_str(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            /// The value named `text`, if any. Exact match only.
            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

pub mod generate;
pub mod model;
pub mod schema;
pub mod store;
pub mod validate;

use model::{Reflection, ReflectionCategory};

/// Hex digits of the template-table hash kept in a generator revision.
pub const GENERATOR_REVISION_HEX_LEN: usize = 32;

/// The revision of a generator: its constant name and version, plus a hash
/// of its template table, as `<constant>+blake3:<32 hex>`. Any change to a
/// template changes the revision, which is recorded on every reflection and
/// in every dataset manifest (decision 2).
pub fn generator_revision(constant: &str, template_table: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    model::absorb(&mut hasher, b"ax-reflection/generator-revision/v1");
    model::absorb(&mut hasher, constant.as_bytes());
    model::absorb(&mut hasher, template_table.as_bytes());
    let hex = hasher.finalize().to_hex();
    format!(
        "{constant}+{HASH_PREFIX}{}",
        &hex.as_str()[..GENERATOR_REVISION_HEX_LEN]
    )
}

/// A deterministic 64-bit value for `key` under `seed` in the hash domain
/// `domain`: the first eight bytes (little endian) of a length-prefixed
/// blake3. The same inputs give the same value on every machine, so seeded
/// choices (template variants, partition shares) are reproducible bit for
/// bit.
pub fn seeded_u64(seed: u64, domain: &str, key: &str) -> u64 {
    let mut hasher = blake3::Hasher::new();
    model::absorb(&mut hasher, b"ax-reflection/seeded/v1");
    model::absorb(&mut hasher, domain.as_bytes());
    model::absorb(&mut hasher, &seed.to_le_bytes());
    model::absorb(&mut hasher, key.as_bytes());
    let bytes = hasher.finalize();
    let mut first = [0u8; 8];
    first.copy_from_slice(&bytes.as_bytes()[..8]);
    u64::from_le_bytes(first)
}

/// What a generator runs on. Only a local, deterministic template generator
/// is permitted in P07; anything model-backed needs an owner decision and
/// the P08–P10 runtime first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeneratorKind {
    /// Versioned templates over knowledge records. No model, no network.
    LocalTemplate,
    /// Reserved for a later, separately approved generator. Always refused
    /// here.
    ModelBacked,
}

/// A read-only view of one project's knowledge store for generators:
/// records by id, open and resolved conflicts, near-duplicate links and
/// supersession pairs, each in a fixed order, so generation does not depend
/// on the order the store returned them in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KnowledgeView {
    /// The project key every record belongs to.
    pub project_key: String,
    /// The knowledge store schema version the records were read from.
    pub knowledge_schema_version: u32,
    /// The last knowledge event seq this view reflects.
    pub knowledge_event_seq: i64,
    records: BTreeMap<String, KnowledgeRecord>,
    conflicts: Vec<Conflict>,
    near_duplicates: Vec<NearDuplicate>,
    supersession_pairs: Vec<(String, String)>,
}

impl KnowledgeView {
    /// A view over the given rows. Records are keyed by id (a later
    /// duplicate replaces an earlier one); conflicts are sorted by id,
    /// near-duplicates by their pair, supersession pairs as `(old, new)`;
    /// duplicates are dropped.
    pub fn new(
        project_key: impl Into<String>,
        knowledge_schema_version: u32,
        knowledge_event_seq: i64,
        records: Vec<KnowledgeRecord>,
        mut conflicts: Vec<Conflict>,
        mut near_duplicates: Vec<NearDuplicate>,
        mut supersession_pairs: Vec<(String, String)>,
    ) -> Self {
        let records = records
            .into_iter()
            .map(|record| (record.knowledge_id.clone(), record))
            .collect();
        conflicts.sort_by(|a, b| a.conflict_id.cmp(&b.conflict_id));
        conflicts.dedup_by(|a, b| a.conflict_id == b.conflict_id);
        near_duplicates.sort_by(|a, b| {
            (a.knowledge_a.as_str(), a.knowledge_b.as_str())
                .cmp(&(b.knowledge_a.as_str(), b.knowledge_b.as_str()))
        });
        near_duplicates
            .dedup_by(|a, b| a.knowledge_a == b.knowledge_a && a.knowledge_b == b.knowledge_b);
        supersession_pairs.sort();
        supersession_pairs.dedup();
        Self {
            project_key: project_key.into(),
            knowledge_schema_version,
            knowledge_event_seq,
            records,
            conflicts,
            near_duplicates,
            supersession_pairs,
        }
    }

    /// The record with this id, if any.
    pub fn record(&self, knowledge_id: &str) -> Option<&KnowledgeRecord> {
        self.records.get(knowledge_id)
    }

    /// Every record, in id order.
    pub fn records(&self) -> impl Iterator<Item = &KnowledgeRecord> {
        self.records.values()
    }

    /// How many records the view holds.
    pub fn record_count(&self) -> usize {
        self.records.len()
    }

    /// Every conflict, in conflict id order.
    pub fn conflicts(&self) -> &[Conflict] {
        &self.conflicts
    }

    /// Every near-duplicate link, in `(a, b)` order.
    pub fn near_duplicates(&self) -> &[NearDuplicate] {
        &self.near_duplicates
    }

    /// Every `(old, new)` supersession pair, sorted.
    pub fn supersession_pairs(&self) -> &[(String, String)] {
        &self.supersession_pairs
    }
}

/// A reflection generator (decision 2). Implementations must be pure:
/// the same view, seed and revision give the same reflections, bit for bit,
/// in the same order. They read the view only, write nothing and never
/// copy the text of a record that is quarantined, invalidated, conflicted or
/// instruction-like into any field (T3).
pub trait Generator {
    /// A short stable name, for reports.
    fn name(&self) -> &'static str;

    /// The categories this generator produces.
    fn categories(&self) -> &'static [ReflectionCategory];

    /// The generator revision, normally [`generator_revision`] over a
    /// constant and the template table. Recorded on every reflection.
    fn revision(&self) -> String;

    /// What the generator runs on. Defaults to a local template generator.
    fn kind(&self) -> GeneratorKind {
        GeneratorKind::LocalTemplate
    }

    /// Candidate reflections from `view` under `seed`. Candidates are
    /// unvalidated: validation (P07-R03) decides whether each is valid or
    /// rejected before anything is stored as valid.
    fn generate(&self, view: &KnowledgeView, seed: u64) -> Result<Vec<Reflection>>;
}

/// `Ok` for a generator that may run in this phase (a local template
/// generator), `prohibited` for anything else.
pub fn require_permitted(generator: &dyn Generator) -> Result<()> {
    match generator.kind() {
        GeneratorKind::LocalTemplate => Ok(()),
        GeneratorKind::ModelBacked => Err(KnowledgeError::Prohibited(format!(
            "generator {} is model-backed; only local template generators may run",
            generator.name()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed(GeneratorKind);

    impl Generator for Fixed {
        fn name(&self) -> &'static str {
            "fixed"
        }
        fn categories(&self) -> &'static [ReflectionCategory] {
            &[ReflectionCategory::Factual]
        }
        fn revision(&self) -> String {
            generator_revision("fixed/v1", "template table")
        }
        fn kind(&self) -> GeneratorKind {
            self.0
        }
        fn generate(&self, _view: &KnowledgeView, _seed: u64) -> Result<Vec<Reflection>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn generator_revision_hashes_the_template_table() {
        let one = generator_revision("templates/v1", "a|b");
        assert_eq!(one, generator_revision("templates/v1", "a|b"));
        assert!(one.starts_with("templates/v1+blake3:"));
        assert_eq!(
            one.len(),
            "templates/v1+blake3:".len() + GENERATOR_REVISION_HEX_LEN
        );
        assert_ne!(one, generator_revision("templates/v1", "a|c"));
        assert_ne!(one, generator_revision("templates/v2", "a|b"));
    }

    #[test]
    fn seeded_values_are_stable_and_seed_dependent() {
        assert_eq!(seeded_u64(7, "d", "k"), seeded_u64(7, "d", "k"));
        assert_ne!(seeded_u64(7, "d", "k"), seeded_u64(8, "d", "k"));
        assert_ne!(seeded_u64(7, "d", "k"), seeded_u64(7, "e", "k"));
        assert_ne!(seeded_u64(7, "d", "k"), seeded_u64(7, "d", "l"));
    }

    #[test]
    fn only_local_template_generators_are_permitted() {
        assert!(require_permitted(&Fixed(GeneratorKind::LocalTemplate)).is_ok());
        let refused = require_permitted(&Fixed(GeneratorKind::ModelBacked)).expect_err("refused");
        assert_eq!(refused.code(), "prohibited");
        let view = KnowledgeView::default();
        assert!(Fixed(GeneratorKind::LocalTemplate)
            .generate(&view, 1)
            .expect("generate")
            .is_empty());
    }

    #[test]
    fn the_view_orders_its_rows() {
        let view = KnowledgeView::new(
            "p",
            2,
            9,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            vec![
                ("knw_b".into(), "knw_c".into()),
                ("knw_a".into(), "knw_b".into()),
                ("knw_a".into(), "knw_b".into()),
            ],
        );
        assert_eq!(
            view.supersession_pairs(),
            &[
                ("knw_a".to_string(), "knw_b".to_string()),
                ("knw_b".to_string(), "knw_c".to_string())
            ]
        );
        assert_eq!(view.record_count(), 0);
        assert!(view.record("knw_a").is_none());
    }
}
