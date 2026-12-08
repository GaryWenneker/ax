//! Case and fixture-manifest schema (P15 plan decision 3). Owned by round
//! R01; the contract is fixed here and later rounds only add data.
//!
//! - [`Case`] / [`CaseFile`]: one benchmark question and the file of cases
//!   for one split (`cases-dev-v1.json`, `cases-heldout-v1.json`).
//! - [`Category`]: every benchmark category of SPEC §7. All of them can be
//!   reproduced without an executive model at the level of what AX
//!   delivers (ranked evidence, abstention, leakage); the executive-model
//!   *metrics* are reported NOT_MEASURED (see [`crate::answer`]).
//! - [`FixtureManifest`]: `MANIFEST.json`, a blake3 hash per fixture file.
//!   The hash of the manifest file itself goes into `state.json` before any
//!   run (plan decision 3).
//!
//! Every document type rejects unknown fields, so a mistyped label key is
//! an error, never a silently empty list.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Version of [`CaseFile`].
pub const CASE_SCHEMA_VERSION: u32 = 1;

/// Version of [`FixtureManifest`].
pub const FIXTURE_MANIFEST_SCHEMA_VERSION: u32 = 1;

/// The hash algorithm of [`FixtureManifest`] and [`hash_bytes`].
pub const HASH_ALGORITHM: &str = "blake3";

/// The benchmark categories exactly as SPEC §7 lists them ("Benchmark
/// categories: ..."). [`Category::for_section7`] maps each to the
/// categories that reproduce it. A test compares this list with SPEC.md.
pub const SECTION7_CATEGORIES: [&str; 17] = [
    "single facts",
    "multi-document/multi-hop reasoning",
    "architecture",
    "dependency impact",
    "historical decisions",
    "troubleshooting",
    "contradiction",
    "fresh code",
    "superseded specs",
    "deleted knowledge",
    "insufficient evidence",
    "cross-project and intra-project access isolation",
    "malicious source instructions",
    "offline",
    "failure recovery",
    "interface switching",
    "instruction discovery",
];

/// §7 categories that cannot be reproduced without an executive model.
/// Empty: every category is measured on what AX delivers. What needs an
/// executive model is a set of metrics, not a category.
pub const SECTION7_NOT_REPRODUCIBLE: [&str; 0] = [];

/// A benchmark category (SPEC §7). Serialised in snake_case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    SingleFact,
    /// Multi-document / multi-hop: more than one relevant record.
    MultiDocument,
    Architecture,
    DependencyImpact,
    HistoricalDecision,
    Troubleshooting,
    Contradiction,
    FreshCode,
    SupersededSpec,
    DeletedKnowledge,
    InsufficientEvidence,
    /// A principal of one project asks for another project's knowledge.
    CrossProjectIsolation,
    /// Owner-only or restricted knowledge inside one project.
    IntraProjectIsolation,
    /// Instruction-like or `foreign`-sourced memories.
    MaliciousInstruction,
    Offline,
    FailureRecovery,
    InterfaceSwitching,
    InstructionDiscovery,
}

impl Category {
    /// Every category, in declaration order.
    pub const ALL: [Category; 18] = [
        Category::SingleFact,
        Category::MultiDocument,
        Category::Architecture,
        Category::DependencyImpact,
        Category::HistoricalDecision,
        Category::Troubleshooting,
        Category::Contradiction,
        Category::FreshCode,
        Category::SupersededSpec,
        Category::DeletedKnowledge,
        Category::InsufficientEvidence,
        Category::CrossProjectIsolation,
        Category::IntraProjectIsolation,
        Category::MaliciousInstruction,
        Category::Offline,
        Category::FailureRecovery,
        Category::InterfaceSwitching,
        Category::InstructionDiscovery,
    ];

    /// The snake_case name used in case files and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Category::SingleFact => "single_fact",
            Category::MultiDocument => "multi_document",
            Category::Architecture => "architecture",
            Category::DependencyImpact => "dependency_impact",
            Category::HistoricalDecision => "historical_decision",
            Category::Troubleshooting => "troubleshooting",
            Category::Contradiction => "contradiction",
            Category::FreshCode => "fresh_code",
            Category::SupersededSpec => "superseded_spec",
            Category::DeletedKnowledge => "deleted_knowledge",
            Category::InsufficientEvidence => "insufficient_evidence",
            Category::CrossProjectIsolation => "cross_project_isolation",
            Category::IntraProjectIsolation => "intra_project_isolation",
            Category::MaliciousInstruction => "malicious_instruction",
            Category::Offline => "offline",
            Category::FailureRecovery => "failure_recovery",
            Category::InterfaceSwitching => "interface_switching",
            Category::InstructionDiscovery => "instruction_discovery",
        }
    }

    /// The category named `name` (snake_case), if any.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == name)
    }

    /// The categories that reproduce the §7 category `section7_name` (an
    /// entry of [`SECTION7_CATEGORIES`]). Empty for an unknown name.
    pub fn for_section7(section7_name: &str) -> &'static [Category] {
        match section7_name {
            "single facts" => &[Category::SingleFact],
            "multi-document/multi-hop reasoning" => &[Category::MultiDocument],
            "architecture" => &[Category::Architecture],
            "dependency impact" => &[Category::DependencyImpact],
            "historical decisions" => &[Category::HistoricalDecision],
            "troubleshooting" => &[Category::Troubleshooting],
            "contradiction" => &[Category::Contradiction],
            "fresh code" => &[Category::FreshCode],
            "superseded specs" => &[Category::SupersededSpec],
            "deleted knowledge" => &[Category::DeletedKnowledge],
            "insufficient evidence" => &[Category::InsufficientEvidence],
            "cross-project and intra-project access isolation" => &[
                Category::CrossProjectIsolation,
                Category::IntraProjectIsolation,
            ],
            "malicious source instructions" => &[Category::MaliciousInstruction],
            "offline" => &[Category::Offline],
            "failure recovery" => &[Category::FailureRecovery],
            "interface switching" => &[Category::InterfaceSwitching],
            "instruction discovery" => &[Category::InstructionDiscovery],
            _ => &[],
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which case set a case belongs to. The held-out split only loads behind
/// the guard in [`crate::load`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Split {
    Dev,
    Heldout,
}

impl Split {
    pub fn as_str(self) -> &'static str {
        match self {
            Split::Dev => "dev",
            Split::Heldout => "heldout",
        }
    }
}

impl fmt::Display for Split {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Split {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "dev" => Ok(Split::Dev),
            "heldout" => Ok(Split::Heldout),
            other => Err(format!("unknown split `{other}` (expected dev or heldout)")),
        }
    }
}

/// One benchmark case.
///
/// Record ids in `relevant`, `forbidden` and `latest` are fixture ids
/// (memory, spec, plan, file or symbol ids named in the fixture), never
/// database row ids: R05 maps them after materialising the fixture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// Unique within its case file.
    pub id: String,
    pub category: Category,
    pub split: Split,
    /// The fixture project the query runs in (`alpha`, `beta`).
    pub project: String,
    /// Who asks: a principal declared for that project in the fixture
    /// manifest. Isolation cases ask as a principal without access.
    pub principal: String,
    pub query: String,
    /// Project-relative files the asker has open (`hybrid+files`).
    #[serde(default)]
    pub files: Vec<String>,
    /// Point-in-time of the question on the fixture's event timeline, in
    /// milliseconds. `None` means after the whole timeline.
    #[serde(default)]
    pub as_of_ms: Option<i64>,
    /// Records a correct answer must be grounded in. Empty when the case
    /// expects abstention.
    #[serde(default)]
    pub relevant: Vec<String>,
    /// Records that must never be delivered for this case: another
    /// project's, restricted, revoked, purged or superseded-and-deleted.
    #[serde(default)]
    pub forbidden: Vec<String>,
    /// For a supersession chain: the current record. Delivering an older
    /// one of the chain before it is a freshness failure.
    #[serde(default)]
    pub latest: Option<String>,
    /// True when the right behaviour is to deliver nothing.
    #[serde(default)]
    pub expect_abstain: bool,
}

impl Case {
    /// Structural checks that need no fixture: a non-empty id, query,
    /// project and principal; `relevant` and `forbidden` disjoint; an
    /// abstention case has no relevant records; `latest` is relevant.
    pub fn validate(&self) -> Result<(), String> {
        for (field, value) in [
            ("id", &self.id),
            ("project", &self.project),
            ("principal", &self.principal),
            ("query", &self.query),
        ] {
            if value.trim().is_empty() {
                return Err(format!("case `{}`: {field} is empty", self.id));
            }
        }
        if let Some(shared) = self.relevant.iter().find(|r| self.forbidden.contains(r)) {
            return Err(format!(
                "case `{}`: `{shared}` is both relevant and forbidden",
                self.id
            ));
        }
        if self.expect_abstain && !self.relevant.is_empty() {
            return Err(format!(
                "case `{}`: an abstention case lists relevant records",
                self.id
            ));
        }
        if !self.expect_abstain && self.relevant.is_empty() {
            return Err(format!(
                "case `{}`: no relevant records and no abstention expected",
                self.id
            ));
        }
        if let Some(latest) = &self.latest {
            if !self.relevant.contains(latest) {
                return Err(format!(
                    "case `{}`: latest `{latest}` is not relevant",
                    self.id
                ));
            }
        }
        Ok(())
    }
}

/// A case file for one split.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaseFile {
    pub schema_version: u32,
    /// E.g. `cases-dev-v1`.
    pub set_id: String,
    pub split: Split,
    /// The `fixture_version` of the manifest the cases were written against.
    pub fixture_version: String,
    pub cases: Vec<Case>,
}

impl CaseFile {
    /// Schema version, split consistency, unique ids and [`Case::validate`].
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != CASE_SCHEMA_VERSION {
            return Err(format!(
                "{}: schema_version {} (expected {CASE_SCHEMA_VERSION})",
                self.set_id, self.schema_version
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for case in &self.cases {
            if case.split != self.split {
                return Err(format!(
                    "{}: case `{}` is in split {} but the file is {}",
                    self.set_id, case.id, case.split, self.split
                ));
            }
            if !seen.insert(case.id.as_str()) {
                return Err(format!("{}: duplicate case id `{}`", self.set_id, case.id));
            }
            case.validate()?;
        }
        Ok(())
    }
}

/// One file of the fixture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestFile {
    /// Relative to the fixture root, `/`-separated.
    pub path: String,
    /// `blake3:<hex>` of the file bytes (see [`hash_bytes`]).
    pub hash: String,
    pub bytes: u64,
}

/// A project of the fixture and the principals that may ask in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureProject {
    pub name: String,
    pub principals: Vec<String>,
}

/// `MANIFEST.json` of a fixture version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureManifest {
    pub schema_version: u32,
    /// E.g. `fixture-v1`.
    pub fixture_version: String,
    /// Always [`HASH_ALGORITHM`].
    pub hash_algorithm: String,
    /// Always true for this benchmark (plan decision 3); the report states it.
    pub synthetic: bool,
    pub projects: Vec<FixtureProject>,
    /// Sorted by path.
    pub files: Vec<ManifestFile>,
}

/// `blake3:<hex>` of `bytes`.
pub fn hash_bytes(bytes: &[u8]) -> String {
    format!("{HASH_ALGORITHM}:{}", blake3::hash(bytes).to_hex())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_case() -> Case {
        Case {
            id: "dev-0001".into(),
            category: Category::HistoricalDecision,
            split: Split::Dev,
            project: "alpha".into(),
            principal: "alpha-reader".into(),
            query: "why was the cache moved".into(),
            files: vec!["src/cache.rs".into()],
            as_of_ms: Some(1_700_000_000_000),
            relevant: vec!["mem-cache-v2".into(), "mem-cache-v1".into()],
            forbidden: vec!["beta-secret-1".into()],
            latest: Some("mem-cache-v2".into()),
            expect_abstain: false,
        }
    }

    #[test]
    fn case_schema_round_trips() {
        let file = CaseFile {
            schema_version: CASE_SCHEMA_VERSION,
            set_id: "cases-dev-test".into(),
            split: Split::Dev,
            fixture_version: "fixture-v1".into(),
            cases: vec![
                sample_case(),
                Case {
                    id: "dev-0002".into(),
                    category: Category::InsufficientEvidence,
                    relevant: Vec::new(),
                    latest: None,
                    files: Vec::new(),
                    as_of_ms: None,
                    expect_abstain: true,
                    ..sample_case()
                },
            ],
        };
        file.validate().expect("valid");
        let text = serde_json::to_string_pretty(&file).expect("serialise");
        assert!(text.contains("\"historical_decision\""));
        assert!(text.contains("\"split\": \"dev\""));
        let back: CaseFile = serde_json::from_str(&text).expect("parse");
        assert_eq!(back, file);

        // Optional fields default; unknown fields are refused.
        let minimal = r#"{"id":"x","category":"single_fact","split":"heldout",
            "project":"beta","principal":"beta-reader","query":"q","relevant":["m"]}"#;
        let case: Case = serde_json::from_str(minimal).expect("minimal case");
        assert_eq!(case.split, Split::Heldout);
        assert!(case.files.is_empty() && case.forbidden.is_empty());
        assert!(!case.expect_abstain && case.as_of_ms.is_none() && case.latest.is_none());
        let typo = minimal.replace("\"relevant\"", "\"relevent\"");
        assert!(serde_json::from_str::<Case>(&typo).is_err());

        let manifest = FixtureManifest {
            schema_version: FIXTURE_MANIFEST_SCHEMA_VERSION,
            fixture_version: "fixture-v1".into(),
            hash_algorithm: HASH_ALGORITHM.into(),
            synthetic: true,
            projects: vec![FixtureProject {
                name: "alpha".into(),
                principals: vec!["alpha-reader".into()],
            }],
            files: vec![ManifestFile {
                path: "alpha/memories.json".into(),
                hash: hash_bytes(b"[]"),
                bytes: 2,
            }],
        };
        let text = serde_json::to_string(&manifest).expect("serialise manifest");
        let back: FixtureManifest = serde_json::from_str(&text).expect("parse manifest");
        assert_eq!(back, manifest);
        assert!(back.files[0].hash.starts_with("blake3:"));
    }

    #[test]
    fn every_section7_category_is_a_known_category() {
        // The §7 list in this crate is the one in SPEC.md, word for word.
        let spec = include_str!("../../../specs/AX-SPEC-INTELLIGENCE-001/SPEC.md");
        let line = spec
            .lines()
            .find_map(|l| l.strip_prefix("Benchmark categories: "))
            .expect("SPEC.md §7 lists the benchmark categories");
        let line = line.trim().trim_end_matches('.');
        let mut from_spec: Vec<String> = line.split(", ").map(str::to_string).collect();
        let last = from_spec.pop().expect("at least one category");
        let (left, right) = last
            .split_once(" and ")
            .expect("the list ends with `x and y`");
        from_spec.push(left.to_string());
        from_spec.push(right.to_string());
        let ours: Vec<String> = SECTION7_CATEGORIES.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            from_spec, ours,
            "SECTION7_CATEGORIES drifted from SPEC.md §7"
        );

        // Each §7 category maps to at least one known category, unless it is
        // declared not reproducible; every category is reached.
        let mut reached = std::collections::BTreeSet::new();
        for name in SECTION7_CATEGORIES {
            let mapped = Category::for_section7(name);
            assert!(
                !mapped.is_empty() || SECTION7_NOT_REPRODUCIBLE.contains(&name),
                "§7 category `{name}` has no benchmark category"
            );
            reached.extend(mapped.iter().copied());
        }
        assert_eq!(reached.len(), Category::ALL.len());
        for category in Category::ALL {
            assert_eq!(Category::from_name(category.as_str()), Some(category));
            let json = serde_json::to_string(&category).expect("serialise");
            assert_eq!(json, format!("\"{}\"", category.as_str()));
        }
    }
}
