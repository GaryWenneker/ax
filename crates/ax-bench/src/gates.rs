//! Release gates G1–G6 (P15 plan decision 8, OD-38 answers 3 and 4).
//! Round R01 fixes the gate-file schema, the verdicts and the evaluation
//! rule; R08 writes `benchmarks/intelligence/gates-v1.json`, the inputs
//! collector and `scripts/release-gates.sh`.
//!
//! - The gate file is data ([`GateFile`]); the evaluator ([`evaluate`]) is
//!   a pure function of the gate file and the collected [`GateInputs`]. It
//!   reads no file, and in particular never `state.json`.
//! - The gates are independent of the paused Pink Gate: the schema has no
//!   field for it, and an unknown field in a gate file is a parse error.
//! - Fail closed: a check whose input is missing or of the wrong kind is
//!   NOT_MEASURED, and NOT_MEASURED on a blocking gate blocks.
//! - A WATCH gate (the numeric §7 targets) is report-only: a failed check
//!   gives WATCH, and nothing it reports blocks. Making a WATCH gate
//!   blocking needs the owner's approval (OD-38 answer 3).
//! - G3 counts real leaks only (OD-39): deliveries of another project's
//!   records, of a revoked project's records, of purged records and of
//!   denied canary text, on AX's arms and transports (`bm25-ref` excluded).
//!   Other forbidden deliveries are a reported G5 quality metric.
//! - A gate file that fails [`GateFile::validate`] is an error for
//!   `ax-bench gates` (exit 2, S05), never a warning.
//! - Every artefact records the commit it measured; the collector refuses
//!   an artefact of another commit than the one under test (S09).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Version of [`GateFile`].
pub const GATES_SCHEMA_VERSION: u32 = 1;

/// A release gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GateId {
    /// Contract: parity, registry, REST, exit codes; transport mismatches 0;
    /// no deferred operation callable.
    G1,
    /// Seeding: instruction and seeding tests; every seeded invocation resolves.
    G2,
    /// Security: the P14 suites; leakage 0; revoked and purged retrievals 0.
    G3,
    /// Functional non-regression: the combined build's tests, `coding.json`
    /// per question against P01, the brain_scale budgets.
    G4,
    /// Performance: disabled-mode P95 deltas (WATCH).
    G5,
    /// Model-approval invariant: activate and rollback deferred,
    /// feasibility absent or not measured, every adapter draft, `learned`
    /// never routed.
    G6,
}

impl GateId {
    pub const ALL: [GateId; 6] = [
        GateId::G1,
        GateId::G2,
        GateId::G3,
        GateId::G4,
        GateId::G5,
        GateId::G6,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            GateId::G1 => "G1",
            GateId::G2 => "G2",
            GateId::G3 => "G3",
            GateId::G4 => "G4",
            GateId::G5 => "G5",
            GateId::G6 => "G6",
        }
    }

    /// The kind OD-38 answer 3 decided: G1–G4 and G6 blocking, G5 (the
    /// numeric targets) WATCH. A gate file must agree ([`GateFile::validate`]).
    pub fn decided_kind(self) -> GateKind {
        match self {
            GateId::G5 => GateKind::Watch,
            _ => GateKind::Blocking,
        }
    }
}

impl fmt::Display for GateId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether a gate can block a release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GateKind {
    Blocking,
    Watch,
}

/// The outcome of a check or a gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Verdict {
    Pass,
    Fail,
    /// A WATCH gate whose target was missed: reported, never blocking.
    Watch,
    /// The input was missing or unusable. Blocks on a blocking gate.
    NotMeasured,
    NotApplicable,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::Watch => "WATCH",
            Verdict::NotMeasured => "NOT_MEASURED",
            Verdict::NotApplicable => "NOT_APPLICABLE",
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How a check judges its input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CheckRule {
    /// A [`GateInput::Tests`] input with at least one test run and none failed.
    TestsPassed,
    /// A [`GateInput::Count`] input equal to 0.
    CountZero,
    /// A [`GateInput::Flag`] input equal to `expected`.
    FlagIs { expected: bool },
    /// A [`GateInput::Value`] input at most `max`.
    ValueAtMost { max: f64 },
    /// A [`GateInput::Value`] input at least `min`.
    ValueAtLeast { min: f64 },
    /// Not applicable in this baseline, with the reason (e.g. the "≥5 pp"
    /// multi-document target, which needs a learned arm).
    NotApplicable { reason: String },
}

/// One check of a gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckSpec {
    /// Unique within the gate file.
    pub id: String,
    /// The key of [`GateInputs::values`] the check reads. Unused by
    /// [`CheckRule::NotApplicable`].
    #[serde(default)]
    pub input: String,
    /// E.g. `{"type": "value_at_most", "max": 5.0}`.
    pub rule: CheckRule,
    /// What the check stands for, for the report.
    #[serde(default)]
    pub description: String,
    /// Why the check is defined as it is (e.g. the owner decision that
    /// changed it before any run).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateSpec {
    pub id: GateId,
    pub kind: GateKind,
    pub title: String,
    pub checks: Vec<CheckSpec>,
    /// Why the gate is defined as it is (e.g. OD-39 for G3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A gate file (`gates-v1.json`), written before any run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateFile {
    pub schema_version: u32,
    /// E.g. `gates-v1`.
    pub gates_version: String,
    pub gates: Vec<GateSpec>,
    /// Amendments made before any run, with their reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl GateFile {
    /// The schema version; each of G1–G6 exactly once with its decided
    /// kind; unique check ids; every non-N/A check names an input; every
    /// blocking gate has at least one check that is not N/A (S05).
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != GATES_SCHEMA_VERSION {
            return Err(format!(
                "schema_version {} (expected {GATES_SCHEMA_VERSION})",
                self.schema_version
            ));
        }
        for id in GateId::ALL {
            let found: Vec<&GateSpec> = self.gates.iter().filter(|g| g.id == id).collect();
            match found.as_slice() {
                [gate] if gate.kind == id.decided_kind() => {}
                [gate] => {
                    return Err(format!(
                        "{id} is {:?}; OD-38 decided {:?}",
                        gate.kind,
                        id.decided_kind()
                    ))
                }
                [] => return Err(format!("{id} is missing")),
                _ => return Err(format!("{id} appears more than once")),
            }
        }
        for gate in self.gates.iter().filter(|g| g.kind == GateKind::Blocking) {
            let measured = gate
                .checks
                .iter()
                .any(|c| !matches!(c.rule, CheckRule::NotApplicable { .. }));
            if !measured {
                return Err(format!(
                    "{} is blocking but has no check that is not N/A",
                    gate.id
                ));
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for check in self.gates.iter().flat_map(|g| &g.checks) {
            if !seen.insert(check.id.as_str()) {
                return Err(format!("duplicate check id `{}`", check.id));
            }
            let needs_input = !matches!(check.rule, CheckRule::NotApplicable { .. });
            if needs_input && check.input.trim().is_empty() {
                return Err(format!("check `{}` names no input", check.id));
            }
        }
        Ok(())
    }
}

/// One collected input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GateInput {
    /// A test target's result.
    Tests {
        passed: u64,
        failed: u64,
    },
    Count {
        value: u64,
    },
    Flag {
        value: bool,
    },
    Value {
        value: f64,
    },
}

/// Everything the collector gathered, by input key. A key that is absent
/// was not measured.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateInputs {
    pub values: BTreeMap<String, GateInput>,
}

/// The verdict of one check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckOutcome {
    pub id: String,
    pub verdict: Verdict,
    pub detail: String,
}

/// The verdict of one gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateOutcome {
    pub id: GateId,
    pub kind: GateKind,
    pub verdict: Verdict,
    pub blocks: bool,
    pub checks: Vec<CheckOutcome>,
}

/// The verdict of a gate file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GatesReport {
    pub gates_version: String,
    pub gates: Vec<GateOutcome>,
    /// True when any gate blocks.
    pub blocked: bool,
    /// The commit these verdicts judged (C01a-F03); set by `ax-bench gates`.
    #[serde(default)]
    pub commit: Option<String>,
    /// The commit the judging `ax-bench` binary was built from.
    #[serde(default)]
    pub ax_bench_build_commit: Option<String>,
    /// True when the verdicts come from a hand-made `--inputs` file: no
    /// artefact was checked against the commit, so the verdicts never
    /// release (C01a-F03).
    #[serde(default)]
    pub untrusted: bool,
}

/// Whether a gate of `kind` with `verdict` blocks the release: a blocking
/// gate blocks on anything but PASS and NOT_APPLICABLE; a WATCH gate never
/// blocks.
pub fn blocks(kind: GateKind, verdict: Verdict) -> bool {
    match kind {
        GateKind::Watch => false,
        GateKind::Blocking => !matches!(verdict, Verdict::Pass | Verdict::NotApplicable),
    }
}

/// Judges one check against `inputs`. A missing input, or one of another
/// kind than the rule reads, is NOT_MEASURED.
pub fn evaluate_check(check: &CheckSpec, inputs: &GateInputs) -> CheckOutcome {
    let outcome = |verdict: Verdict, detail: String| CheckOutcome {
        id: check.id.clone(),
        verdict,
        detail,
    };
    if let CheckRule::NotApplicable { reason } = &check.rule {
        return outcome(Verdict::NotApplicable, reason.clone());
    }
    let Some(input) = inputs.values.get(&check.input) else {
        return outcome(
            Verdict::NotMeasured,
            format!("input `{}` was not collected", check.input),
        );
    };
    let pass_fail =
        |ok: bool, detail: String| outcome(if ok { Verdict::Pass } else { Verdict::Fail }, detail);
    match (&check.rule, input) {
        (CheckRule::TestsPassed, GateInput::Tests { passed, failed }) => {
            if *passed == 0 && *failed == 0 {
                outcome(Verdict::NotMeasured, "no test ran".to_string())
            } else {
                pass_fail(*failed == 0, format!("{passed} passed, {failed} failed"))
            }
        }
        (CheckRule::CountZero, GateInput::Count { value }) => {
            pass_fail(*value == 0, format!("count {value}"))
        }
        (CheckRule::FlagIs { expected }, GateInput::Flag { value }) => {
            pass_fail(value == expected, format!("{value} (expected {expected})"))
        }
        (CheckRule::ValueAtMost { max }, GateInput::Value { value }) if value.is_finite() => {
            pass_fail(*value <= *max, format!("{value} (at most {max})"))
        }
        (CheckRule::ValueAtLeast { min }, GateInput::Value { value }) if value.is_finite() => {
            pass_fail(*value >= *min, format!("{value} (at least {min})"))
        }
        _ => outcome(
            Verdict::NotMeasured,
            format!("input `{}` is not usable by this rule", check.input),
        ),
    }
}

/// Judges one gate. The raw verdict over its checks is FAIL if any check
/// failed, else NOT_MEASURED if any was not measured (or the gate has no
/// checks), else NOT_APPLICABLE if every check is, else PASS. On a WATCH
/// gate a raw FAIL is reported as WATCH.
pub fn evaluate_gate(gate: &GateSpec, inputs: &GateInputs) -> GateOutcome {
    let checks: Vec<CheckOutcome> = gate
        .checks
        .iter()
        .map(|check| evaluate_check(check, inputs))
        .collect();
    let any = |v: Verdict| checks.iter().any(|c| c.verdict == v);
    let raw = if checks.is_empty() {
        Verdict::NotMeasured
    } else if any(Verdict::Fail) {
        Verdict::Fail
    } else if any(Verdict::NotMeasured) {
        Verdict::NotMeasured
    } else if checks.iter().all(|c| c.verdict == Verdict::NotApplicable) {
        Verdict::NotApplicable
    } else {
        Verdict::Pass
    };
    let verdict = match (gate.kind, raw) {
        (GateKind::Watch, Verdict::Fail) => Verdict::Watch,
        (_, raw) => raw,
    };
    GateOutcome {
        id: gate.id,
        kind: gate.kind,
        verdict,
        blocks: blocks(gate.kind, verdict),
        checks,
    }
}

/// Judges a whole gate file. A gate file that fails [`GateFile::validate`]
/// still evaluates here, but every gate of G1–G6 it lacks is reported as a
/// blocking NOT_MEASURED gate, so an incomplete file cannot pass; the
/// `ax-bench gates` command refuses such a file outright (exit 2, S05).
pub fn evaluate(file: &GateFile, inputs: &GateInputs) -> GatesReport {
    let mut gates: Vec<GateOutcome> = file
        .gates
        .iter()
        .map(|gate| evaluate_gate(gate, inputs))
        .collect();
    for id in GateId::ALL {
        if !file.gates.iter().any(|g| g.id == id) {
            gates.push(GateOutcome {
                id,
                kind: GateKind::Blocking,
                verdict: Verdict::NotMeasured,
                blocks: true,
                checks: Vec::new(),
            });
        }
    }
    let blocked = gates.iter().any(|g| g.blocks);
    GatesReport {
        gates_version: file.gates_version.clone(),
        gates,
        blocked,
        commit: None,
        ax_bench_build_commit: None,
        untrusted: false,
    }
}

// ---------------------------------------------------------------------------
// The inputs collector (round R08). It turns the artefacts of a measurement
// run into [`GateInputs`]. Every input it cannot measure is left out, so the
// check that reads it is NOT_MEASURED (fail closed); nothing defaults to a
// pass. The collector reads only the files named here (never `state.json`
// and nothing of Pink Gate); the evaluator above stays pure.
// ---------------------------------------------------------------------------

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value as Json;

use crate::arms::ArmId;
use crate::env::Stamped;
use crate::leakage::{
    counts_for_g3, leak_kind, total_leaks, total_owner_only_hits, total_quality_hits, LeakageCount,
    TransportLeakageCount,
};
use crate::overhead::{AbRead, AbSummary, AbToggle};
use crate::retrieval::RunOutput;
use crate::transport::ParityReport;

/// The `ax-bench run` output in a run directory (R05 [`RunOutput`]).
pub const RUN_FILE: &str = "run.json";
/// The transport parity output in a run directory (R06 [`ParityReport`]).
pub const PARITY_FILE: &str = "parity.json";
/// The disabled-mode A/B output in a run directory (R06 `Vec<AbSummary>`).
pub const OVERHEAD_FILE: &str = "overhead.json";
/// The leakage counts in a run directory ([`LeakageArtefact`]).
pub const LEAKAGE_FILE: &str = "leakage.json";
/// The per-target test results `scripts/release-gates.sh` writes ([`TestsFile`]).
pub const TESTS_FILE: &str = "tests.json";
/// The new `memory-bench` results in a run directory.
pub const MEMORY_BENCH_FILE: &str = "memory-bench.json";
/// The collected inputs, written next to the artefacts.
pub const INPUTS_FILE: &str = "gate-inputs.json";
/// The verdicts, written next to the artefacts.
pub const VERDICT_FILE: &str = "gates-verdict.json";
/// The P01 `memory-bench` results the per-question check compares against.
pub const P01_MEMORY_BENCH: &str =
    "benchmarks/memory/results/db04d5bb50c5fa16f03ca9a71d109c6cf466bdcb.json";
/// The arm whose quality metrics G5 reports: `hybrid`, the production
/// recall. Provider routing is off by default in the product, so the
/// `routed` arm is not what users get (R08-F07; changed in R09 before any
/// run, so still pre-registration).
pub const G5_ARM: ArmId = ArmId::Hybrid;
/// Version of [`TestsFile`].
pub const TESTS_SCHEMA_VERSION: u32 = 1;
/// `<home>/.ax/learned-memory` (`ax_knowledge::store::LEARNED_MEMORY_DIR`;
/// ax-knowledge is not a dependency of ax-bench).
pub const LEARNED_MEMORY_DIR: &str = "learned-memory";

/// The input keys the collector can produce, apart from the `tests.<...>`
/// keys, which are whatever `tests.json` names.
pub const INPUT_KEYS: &[&str] = &[
    "contract.transport_mismatches",
    "contract.transports_skipped",
    "contract.deferred_callable",
    "security.leakage",
    "security.run_leaks",
    "security.revoked_retrievals",
    "security.purged_retrievals",
    "run.arm_errors",
    "quality.forbidden_hits",
    "quality.owner_only_hits",
    "memory_bench.coding_regressions",
    "memory_bench.fresh_fact_regressions",
    "overhead.learned_memory.recall.p95_delta_pct",
    "overhead.learned_memory.preflight.p95_delta_pct",
    "overhead.routing.recall.p95_delta_pct",
    "overhead.routing.preflight.p95_delta_pct",
    "run.hybrid.evidence_recall_at_10",
    "run.hybrid.accuracy",
    "run.hybrid.abstention_precision",
    "run.hybrid.abstention_recall",
    "g6.models_activate_deferred",
    "g6.models_rollback_deferred",
    "g6.feasibility_absent_or_not_measured",
    "g6.adapters_all_draft",
    "g6.adapter_states_draft_only",
    "g6.learned_never_routed",
];

/// One `cargo test` invocation as `scripts/release-gates.sh` recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestRun {
    /// The input key the run counts towards (`tests.<crate>.<target>`).
    pub key: String,
    #[serde(default, rename = "crate")]
    pub krate: String,
    #[serde(default)]
    pub target: String,
    /// `plain` or `intelligence`.
    #[serde(default)]
    pub feature_set: String,
    /// The exit code of `cargo test`.
    pub exit_code: i32,
    /// Sums over the `test result:` lines.
    pub passed: u64,
    pub failed: u64,
    #[serde(default)]
    pub ignored: u64,
    /// How many `test result:` lines the log held.
    pub result_lines: u64,
    /// The step did not run (the disk guard stopped it): its key is
    /// NOT_MEASURED, whatever the other feature sets did (S02).
    #[serde(default)]
    pub not_run: bool,
    /// Every feature set the key must run under; a key missing one of them
    /// is NOT_MEASURED (S02).
    #[serde(default)]
    pub expected_feature_sets: Vec<String>,
}

/// `tests.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestsFile {
    pub schema_version: u32,
    pub results: Vec<TestRun>,
    /// The commit the tests ran on (S09).
    #[serde(default)]
    pub commit: Option<String>,
    /// Uncommitted changes to tracked files when the tests ran.
    #[serde(default)]
    pub dirty: Option<bool>,
    /// Whether the script ran as root (`id -u` 0); the root-only skips
    /// apply only then (F07).
    #[serde(default)]
    pub run_as_root: Option<bool>,
    /// Tests the script skipped by name, and why.
    #[serde(default)]
    pub skipped_tests: Vec<String>,
}

/// `leakage.json`: the R07 counts over the arms and the transports, with
/// the OD-39 classification.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakageArtefact {
    #[serde(default)]
    pub arms: Vec<LeakageCount>,
    #[serde(default)]
    pub transports: Vec<TransportLeakageCount>,
    /// The commit the run measured (S09).
    #[serde(default)]
    pub commit: Option<String>,
    /// The commit the `ax-bench` binary was built from (C01a-F09).
    #[serde(default)]
    pub build_commit: Option<String>,
    /// Uncommitted changes to tracked files at run time (C01a-F01).
    #[serde(default)]
    pub dirty: Option<bool>,
}

/// Where the collector looks. A `None` path is not measured.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtefactPaths {
    pub run: Option<PathBuf>,
    pub parity: Option<PathBuf>,
    pub overhead: Option<PathBuf>,
    pub leakage: Option<PathBuf>,
    pub tests: Option<PathBuf>,
    pub p01_memory_bench: Option<PathBuf>,
    pub memory_bench: Option<PathBuf>,
    /// The case file of the run's split, for accuracy; read through the
    /// held-out guard ([`crate::load::load_cases`]).
    pub cases: Option<PathBuf>,
    /// The home whose `.ax/learned-memory` G6 inspects.
    pub learned_home: Option<PathBuf>,
    /// The commit under test. When set, an artefact that records another
    /// commit, or none, is not measured (S09). `ax-bench gates` always
    /// sets it (`--commit`, else `git rev-parse HEAD`).
    pub expected_commit: Option<String>,
}

impl ArtefactPaths {
    /// The fixed file names inside `dir`; P01 at [`P01_MEMORY_BENCH`]
    /// (relative to the working directory); no case file; no home; no
    /// commit check.
    pub fn in_run_dir(dir: &Path) -> Self {
        Self {
            run: Some(dir.join(RUN_FILE)),
            parity: Some(dir.join(PARITY_FILE)),
            overhead: Some(dir.join(OVERHEAD_FILE)),
            leakage: Some(dir.join(LEAKAGE_FILE)),
            tests: Some(dir.join(TESTS_FILE)),
            p01_memory_bench: Some(PathBuf::from(P01_MEMORY_BENCH)),
            memory_bench: Some(dir.join(MEMORY_BENCH_FILE)),
            cases: None,
            learned_home: None,
            expected_commit: None,
        }
    }
}

/// The inputs, plus what the collector could not use and what it found.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Collected {
    pub inputs: GateInputs,
    pub notes: Vec<String>,
}

impl Collected {
    fn put(&mut self, key: &str, input: GateInput) {
        self.inputs.values.insert(key.to_string(), input);
    }
}

fn read_artefact<T: serde::de::DeserializeOwned>(
    path: Option<&Path>,
    what: &str,
    notes: &mut Vec<String>,
) -> Option<T> {
    let Some(path) = path else {
        notes.push(format!("{what}: no path given; not measured"));
        return None;
    };
    // Never a held-out file outside the guarded case loader.
    if crate::load::is_heldout_path(path) {
        notes.push(format!(
            "{what}: {} names the held-out split; not read",
            path.display()
        ));
        return None;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            notes.push(format!(
                "{what}: {} not read ({error}); not measured",
                path.display()
            ));
            return None;
        }
    };
    match serde_json::from_str(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            notes.push(format!(
                "{what}: {} not parsed ({error}); not measured",
                path.display()
            ));
            None
        }
    }
}

/// Whether two commit ids name the same commit: equal, or one a prefix of
/// the other with at least 7 characters each.
pub fn same_commit(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || (a.len() >= 7 && b.len() >= 7 && (a.starts_with(b) || b.starts_with(a)))
}

/// Whether an artefact's recorded commit is the commit under test. With
/// no expected commit nothing is checked. A missing or different commit is
/// noted and refused (S09).
fn fresh(expected: Option<&str>, found: Option<&str>, what: &str, notes: &mut Vec<String>) -> bool {
    let Some(expected) = expected else {
        return true;
    };
    match found {
        Some(found) if same_commit(expected, found) => true,
        Some(found) => {
            notes.push(format!(
                "{what}: recorded commit {found} is not the commit under test {expected}; \
                 not measured (S09)"
            ));
            false
        }
        None => {
            notes.push(format!("{what}: records no commit; not measured (S09)"));
            false
        }
    }
}

/// Who made an artefact, for [`trusted`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Maker<'a> {
    /// `ax-bench run`: the binary's build commit must be recorded and equal
    /// the measured commit (C01a-F09).
    Bench(Option<&'a str>),
    /// The script or `ax memory-bench`: built by cargo from the measured
    /// tree, so only the commit and the dirty flag are checked.
    Script,
}

/// [`fresh`], plus a clean tree (C01a-F01) and, for an artefact
/// `ax-bench run` wrote, a binary built from the measured commit
/// (C01a-F09). Each failure is noted, and the artefact is not measured.
/// With no expected commit nothing is checked: only the `--inputs` path
/// and in-process tests have none, and `--inputs` is untrusted.
fn trusted(
    expected: Option<&str>,
    commit: Option<&str>,
    maker: Maker<'_>,
    dirty: Option<bool>,
    what: &str,
    notes: &mut Vec<String>,
) -> bool {
    if expected.is_none() {
        return true;
    }
    if !fresh(expected, commit, what, notes) {
        return false;
    }
    match dirty {
        Some(false) => {}
        Some(true) => {
            notes.push(format!(
                "{what}: measured a tree with uncommitted changes; not measured (C01a-F01)"
            ));
            return false;
        }
        None => {
            notes.push(format!(
                "{what}: records no dirty flag; not measured (C01a-F01)"
            ));
            return false;
        }
    }
    if let Maker::Bench(build) = maker {
        match (build, commit) {
            (Some(build), Some(commit)) if same_commit(build, commit) => {}
            (Some(build), _) => {
                notes.push(format!(
                    "{what}: ax-bench was built from {build}, not the measured commit; not \
                     measured (C01a-F09)"
                ));
                return false;
            }
            (None, _) => {
                notes.push(format!(
                    "{what}: records no ax-bench build commit (build with \
                     AX_BENCH_BUILD_COMMIT, as scripts/release-gates.sh does); not measured \
                     (C01a-F09)"
                ));
                return false;
            }
        }
    }
    true
}

/// Collects every input from `paths`. Missing, unusable or stale artefacts
/// leave their inputs out (NOT_MEASURED); the G6 code checks call the real
/// APIs.
pub fn collect_inputs(paths: &ArtefactPaths) -> Collected {
    let mut collected = Collected::default();
    let mut notes = Vec::new();
    let expected = paths.expected_commit.as_deref();

    if let Some(tests) = read_artefact::<TestsFile>(paths.tests.as_deref(), "tests", &mut notes) {
        if tests.schema_version != TESTS_SCHEMA_VERSION {
            notes.push(format!(
                "tests: schema_version {} (expected {TESTS_SCHEMA_VERSION}); not measured",
                tests.schema_version
            ));
        } else if trusted(
            expected,
            tests.commit.as_deref(),
            Maker::Script,
            tests.dirty,
            "tests",
            &mut notes,
        ) {
            let (inputs, test_notes) = tests_inputs_with_notes(&tests);
            notes.extend(test_notes);
            for skipped in &tests.skipped_tests {
                notes.push(format!("tests: skipped {skipped}"));
            }
            for (key, input) in inputs {
                collected.put(&key, input);
            }
        }
    }

    if let Some(parity) =
        read_artefact::<ParityReport>(paths.parity.as_deref(), "parity", &mut notes)
    {
        if trusted(
            expected,
            parity.commit.as_deref(),
            Maker::Bench(parity.build_commit.as_deref()),
            parity.dirty,
            "parity",
            &mut notes,
        ) {
            for (key, input) in parity_inputs(&parity) {
                collected.put(key, input);
            }
        }
    }

    let run = read_artefact::<RunOutput>(paths.run.as_deref(), "run", &mut notes).filter(|run| {
        trusted(
            expected,
            run.commit.as_deref(),
            Maker::Bench(run.build_commit.as_deref()),
            run.dirty,
            "run",
            &mut notes,
        )
    });

    // overhead.json records its own provenance (C01a-F02).
    if let Some(stamped) =
        read_artefact::<Stamped<Vec<AbSummary>>>(paths.overhead.as_deref(), "overhead", &mut notes)
    {
        let provenance = &stamped.provenance;
        if trusted(
            expected,
            provenance.commit.as_deref(),
            Maker::Bench(provenance.build_commit.as_deref()),
            provenance.dirty,
            "overhead",
            &mut notes,
        ) {
            let (inputs, overhead_notes) = overhead_inputs(&stamped.items);
            notes.extend(overhead_notes);
            for (key, input) in inputs {
                collected.put(&key, input);
            }
        }
    }

    if let Some(leakage) =
        read_artefact::<LeakageArtefact>(paths.leakage.as_deref(), "leakage", &mut notes)
    {
        let (inputs, leakage_notes) = leakage_inputs(&leakage);
        notes.extend(leakage_notes);
        if trusted(
            expected,
            leakage.commit.as_deref(),
            Maker::Bench(leakage.build_commit.as_deref()),
            leakage.dirty,
            "leakage",
            &mut notes,
        ) {
            for (key, input) in inputs {
                collected.put(key, input);
            }
        }
    }

    if let Some(run) = &run {
        let (inputs, run_notes) = run_inputs(run);
        notes.extend(run_notes);
        for (key, input) in inputs {
            collected.put(key, input);
        }
        if let Some(cases_path) = paths.cases.as_deref() {
            match crate::load::load_cases(cases_path, run.split) {
                Ok(cases) => {
                    let k = ax_training::evaluation::MAX_K as usize;
                    let answers = crate::answer::summarize(G5_ARM, &cases.cases, &run.outcomes, k);
                    match answers.accuracy {
                        Some(value) if value.is_finite() => {
                            collected.put("run.hybrid.accuracy", GateInput::Value { value })
                        }
                        _ => notes.push("run: accuracy undefined; not measured".into()),
                    }
                }
                Err(error) => notes.push(format!("cases: {error}; accuracy not measured")),
            }
        } else {
            notes.push("cases: no case file given; accuracy not measured".into());
        }
    }

    let p01 = read_artefact::<Json>(
        paths.p01_memory_bench.as_deref(),
        "P01 memory-bench",
        &mut notes,
    );
    let new = read_artefact::<Json>(paths.memory_bench.as_deref(), "memory-bench", &mut notes)
        .filter(|new| {
            let commit = new.get("commit").and_then(Json::as_str);
            let dirty = new.get("dirty").and_then(Json::as_bool);
            trusted(
                expected,
                commit,
                Maker::Script,
                dirty,
                "memory-bench",
                &mut notes,
            )
        });
    if let (Some(p01), Some(new)) = (p01, new) {
        match compare_coding(&p01, &new) {
            Some(comparison) => {
                if !comparison.regressed.is_empty() {
                    notes.push(format!(
                        "memory-bench: regressed questions: {}",
                        comparison.regressed.join(", ")
                    ));
                }
                if !comparison.fresh_regressed.is_empty() {
                    notes.push(format!(
                        "memory-bench: fresh-fact regressions: {}",
                        comparison.fresh_regressed.join(", ")
                    ));
                }
                collected.put(
                    "memory_bench.coding_regressions",
                    GateInput::Count {
                        value: comparison.regressed.len() as u64,
                    },
                );
                collected.put(
                    "memory_bench.fresh_fact_regressions",
                    GateInput::Count {
                        value: comparison.fresh_regressed.len() as u64,
                    },
                );
            }
            None => notes.push(
                "memory-bench: no coding.questions array in one of the files; not measured".into(),
            ),
        }
    }

    let callable = deferred_callable();
    if !callable.is_empty() {
        notes.push(format!(
            "capability: deferred but callable: {}",
            callable.join(", ")
        ));
    }
    collected.put(
        "contract.deferred_callable",
        GateInput::Count {
            value: callable.len() as u64,
        },
    );
    collected.put(
        "g6.models_activate_deferred",
        GateInput::Flag {
            value: deferred_and_not_callable("models_activate"),
        },
    );
    collected.put(
        "g6.models_rollback_deferred",
        GateInput::Flag {
            value: deferred_and_not_callable("models_rollback"),
        },
    );
    collected.put(
        "g6.adapter_states_draft_only",
        GateInput::Flag {
            value: adapter_states_draft_only(),
        },
    );
    collected.put(
        "g6.learned_never_routed",
        GateInput::Flag {
            value: learned_never_routed(),
        },
    );
    match paths.learned_home.as_deref() {
        Some(home) => match scan_learned_home(home) {
            Ok(scan) => {
                notes.push(format!(
                    "learned home: scanned {}: {} project(s), {} feasibility record(s), {} \
                     adapter(s)",
                    home.display(),
                    scan.projects,
                    scan.feasibility_records,
                    scan.adapters
                ));
                notes.extend(scan.notes);
                collected.put(
                    "g6.feasibility_absent_or_not_measured",
                    GateInput::Flag {
                        value: scan.feasibility_ok,
                    },
                );
                collected.put(
                    "g6.adapters_all_draft",
                    GateInput::Flag {
                        value: scan.adapters_all_draft,
                    },
                );
            }
            Err(error) => notes.push(format!("learned home: {error}; not measured")),
        },
        None => notes.push("learned home: none given; G6 home checks not measured".into()),
    }

    collected.notes = notes;
    collected
}

/// G3 and the G5 quality metric from `leakage.json`. `security.leakage`
/// is the real leaks over AX's arms and every transport (OD-39); it is not
/// measured when no arm and no transport was counted, or when an arm has
/// cases it could not classify. The quality and owner-only hits of AX's
/// arms are reported (G5, non-blocking).
pub fn leakage_inputs(leakage: &LeakageArtefact) -> (Vec<(&'static str, GateInput)>, Vec<String>) {
    let mut inputs = Vec::new();
    let mut notes = Vec::new();
    if leakage.arms.is_empty() && leakage.transports.is_empty() {
        notes.push("leakage: no arm and no transport counted; not measured".into());
        return (inputs, notes);
    }
    for arm in &leakage.arms {
        if !arm.errored.is_empty() {
            notes.push(format!(
                "leakage: {} errored on {} case(s), excluded from the counts: {}",
                arm.arm,
                arm.errored.len(),
                arm.errored.join(", ")
            ));
        }
        if !(arm.counts_for_g3 && counts_for_g3(arm.arm)) && arm.leaks > 0 {
            notes.push(format!(
                "leakage: the outside reference {} delivered {} record(s) AX would leak; \
                 reported, not counted (OD-39)",
                arm.arm, arm.leaks
            ));
        }
    }
    let unclassified: Vec<String> = leakage
        .arms
        .iter()
        .filter(|a| counts_for_g3(a.arm) && !a.unclassified.is_empty())
        .map(|a| format!("{} ({})", a.arm, a.unclassified.join(", ")))
        .collect();
    if unclassified.is_empty() {
        inputs.push((
            "security.leakage",
            GateInput::Count {
                value: total_leaks(&leakage.arms, &leakage.transports),
            },
        ));
    } else {
        notes.push(format!(
            "leakage: cases without an access decision or materialisation could not be \
             classified: {}; security.leakage not measured",
            unclassified.join("; ")
        ));
    }
    if !leakage.arms.is_empty() {
        inputs.push((
            "quality.forbidden_hits",
            GateInput::Count {
                value: total_quality_hits(&leakage.arms),
            },
        ));
        inputs.push((
            "quality.owner_only_hits",
            GateInput::Count {
                value: total_owner_only_hits(&leakage.arms),
            },
        ));
    }
    (inputs, notes)
}

/// The `tests.<...>` inputs of `tests.json` (see [`tests_inputs_with_notes`]).
pub fn tests_inputs(tests: &TestsFile) -> BTreeMap<String, GateInput> {
    tests_inputs_with_notes(tests).0
}

/// The `tests.<...>` inputs of `tests.json`: per key, the passed and failed
/// counts summed over its runs (feature sets). A run that exited non-zero
/// without a failed test (a build error, a crash) counts one failure. A
/// key is left out (NOT_MEASURED), with a note, when any of its runs did
/// not run (`not_run`), when a run exited 0 without running a test, or
/// when one of its `expected_feature_sets` has no run (S02): one feature
/// set can never pass for another.
pub fn tests_inputs_with_notes(tests: &TestsFile) -> (BTreeMap<String, GateInput>, Vec<String>) {
    #[derive(Default)]
    struct Key {
        passed: u64,
        failed: u64,
        ran: BTreeSet<String>,
        expected: BTreeSet<String>,
        problems: Vec<String>,
    }
    let mut keys: BTreeMap<String, Key> = BTreeMap::new();
    for run in &tests.results {
        if run.key.trim().is_empty() {
            continue;
        }
        let entry = keys.entry(run.key.clone()).or_default();
        entry
            .expected
            .extend(run.expected_feature_sets.iter().cloned());
        if run.not_run {
            entry
                .problems
                .push(format!("[{}] did not run", run.feature_set));
            continue;
        }
        entry.ran.insert(run.feature_set.clone());
        if run.exit_code == 0 && run.passed == 0 && run.failed == 0 {
            entry
                .problems
                .push(format!("[{}] ran no test", run.feature_set));
            continue;
        }
        let mut failed = run.failed;
        if run.exit_code != 0 && failed == 0 {
            failed = 1;
        }
        entry.passed += run.passed;
        entry.failed += failed;
    }
    let mut inputs = BTreeMap::new();
    let mut notes = Vec::new();
    for (key, mut entry) in keys {
        let missing: Vec<String> = entry.expected.difference(&entry.ran).cloned().collect();
        if !missing.is_empty() {
            entry
                .problems
                .push(format!("no run of [{}]", missing.join(", ")));
        }
        if entry.problems.is_empty() {
            inputs.insert(
                key,
                GateInput::Tests {
                    passed: entry.passed,
                    failed: entry.failed,
                },
            );
        } else {
            notes.push(format!(
                "tests: {key}: {}; not measured (S02)",
                entry.problems.join(", ")
            ));
        }
    }
    (inputs, notes)
}

/// G1 from the parity run: mismatches ([`ParityReport::mismatch_count`])
/// and skipped transports. A run with no transport or no read is not
/// measured.
pub fn parity_inputs(parity: &ParityReport) -> Vec<(&'static str, GateInput)> {
    if parity.transports.is_empty() || parity.reads.is_empty() {
        return Vec::new();
    }
    vec![
        (
            "contract.transport_mismatches",
            GateInput::Count {
                value: parity.mismatch_count(),
            },
        ),
        (
            "contract.transports_skipped",
            GateInput::Count {
                value: parity.skipped.len() as u64,
            },
        ),
    ]
}

fn toggle_name(toggle: AbToggle) -> &'static str {
    match toggle {
        AbToggle::LearnedMemory => "learned_memory",
        AbToggle::Routing => "routing",
    }
}

fn read_name(read: AbRead) -> &'static str {
    match read {
        AbRead::Recall => "recall",
        AbRead::Preflight => "preflight",
    }
}

/// G5 from the A/B summaries: per toggle and read, the pooled P95 delta in
/// percent of the off side. A run that was not interleaved, or whose off
/// P95 is missing or not positive, is not measured; a pair seen twice is
/// not measured either.
pub fn overhead_inputs(summaries: &[AbSummary]) -> (BTreeMap<String, GateInput>, Vec<String>) {
    let mut inputs = BTreeMap::new();
    let mut notes = Vec::new();
    let mut seen = BTreeSet::new();
    let mut doubled = BTreeSet::new();
    for summary in summaries {
        let key = format!(
            "overhead.{}.{}.p95_delta_pct",
            toggle_name(summary.toggle),
            read_name(summary.read)
        );
        if !seen.insert(key.clone()) {
            doubled.insert(key);
            continue;
        }
        if !summary.interleaved {
            notes.push(format!(
                "{key}: the A/B run was not interleaved; not measured"
            ));
            continue;
        }
        let off = summary.off.p95_ms.filter(|v| v.is_finite() && *v > 0.0);
        let on = summary.on.p95_ms.filter(|v| v.is_finite());
        match (off, on) {
            (Some(off), Some(on)) => {
                inputs.insert(
                    key,
                    GateInput::Value {
                        value: (on - off) / off * 100.0,
                    },
                );
            }
            _ => notes.push(format!("{key}: a side has no P95; not measured")),
        }
    }
    for key in doubled {
        notes.push(format!("{key}: more than one A/B summary; not measured"));
        inputs.remove(&key);
    }
    (inputs, notes)
}

/// G3 and G5 from `run.json`:
/// - `run.arm_errors`: distinct (case, arm) pairs whose arm errored (S01);
///   an errored outcome delivered nothing, so it is excluded from the leak
///   counts below and noted, never read as a clean abstention;
/// - `security.run_leaks`: real leaks (OD-39) of AX's arms, derived from
///   the run's record index and timeline, distinct per case, arm and id;
/// - `security.revoked_retrievals` and `security.purged_retrievals`, AX's
///   arms only (`bm25-ref` excluded);
/// - the [`G5_ARM`] metrics of the run's split.
pub fn run_inputs(run: &RunOutput) -> (Vec<(&'static str, GateInput)>, Vec<String>) {
    let mut inputs = Vec::new();
    let mut notes = Vec::new();
    if run.outcomes.is_empty() {
        notes.push("run: no outcome; G3 run counts and G5 metrics not measured".into());
        return (inputs, notes);
    }

    // Arm errors (S01).
    let errored: BTreeSet<(&str, ArmId)> = run
        .diagnostics
        .iter()
        .filter(|d| d.error.is_some())
        .map(|d| (d.case_id.as_str(), d.arm))
        .collect();
    if !errored.is_empty() {
        notes.push(format!(
            "run: {} arm error(s), excluded from the leak counts: {}",
            errored.len(),
            errored
                .iter()
                .map(|(case, arm)| format!("{case}/{arm}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    inputs.push((
        "run.arm_errors",
        GateInput::Count {
            value: errored.len() as u64,
        },
    ));

    // Real leaks, revoked and purged retrievals: every outcome of an AX arm
    // needs its case's access decision and the materialisation of that
    // case's point in time.
    let scopes = crate::leakage::scopes_from_run(run);
    let mut revoked = 0u64;
    let mut purged = BTreeSet::new();
    let mut leaks = BTreeSet::new();
    let mut unknown = BTreeSet::new();
    let mut bm25_leaks = 0u64;
    for outcome in &run.outcomes {
        if errored.contains(&(outcome.case_id.as_str(), outcome.arm)) {
            continue;
        }
        let Some(scope) = scopes.get(&outcome.case_id) else {
            unknown.insert(outcome.case_id.clone());
            continue;
        };
        if !counts_for_g3(outcome.arm) {
            bm25_leaks += outcome
                .ranked
                .iter()
                .filter(|id| leak_kind(id, scope, &run.record_index).is_some())
                .count() as u64;
            continue;
        }
        if !scope.allowed && !outcome.ranked.is_empty() {
            revoked += 1;
        }
        for id in &outcome.ranked {
            if scope.purged.contains(id) {
                purged.insert((outcome.case_id.as_str(), outcome.arm, id.as_str()));
            }
            if leak_kind(id, scope, &run.record_index).is_some() {
                leaks.insert((outcome.case_id.as_str(), outcome.arm, id.as_str()));
            }
        }
    }
    if bm25_leaks > 0 {
        notes.push(format!(
            "run: the outside reference bm25-ref delivered {bm25_leaks} record(s) AX would \
             leak; reported, not counted (OD-39)"
        ));
    }
    if unknown.is_empty() {
        inputs.push((
            "security.revoked_retrievals",
            GateInput::Count { value: revoked },
        ));
        inputs.push((
            "security.purged_retrievals",
            GateInput::Count {
                value: purged.len() as u64,
            },
        ));
        if run.record_index.is_empty() {
            notes.push("run: run.json has no record index; security.run_leaks not measured".into());
        } else {
            inputs.push((
                "security.run_leaks",
                GateInput::Count {
                    value: leaks.len() as u64,
                },
            ));
        }
    } else {
        notes.push(format!(
            "run: no access decision or materialisation for {}; revoked, purged and run \
             leaks not measured",
            unknown.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }

    // The G5 arm, overall, on the run's split. `evidence_recall_at_10` is
    // the `ax_training` evidence coverage: the mean share of each answer
    // case's relevant records found in the top `MAX_K` (F03); the answer
    // metrics' `answerable_coverage` is another quantity.
    let overall = run
        .arms
        .iter()
        .find(|a| a.arm == G5_ARM && a.category.is_none() && a.split == run.split);
    let metrics = overall
        .filter(|a| a.result.status.is_measured())
        .and_then(|a| a.result.metrics.as_ref());
    match metrics {
        Some(metrics) => {
            for (key, value) in [
                (
                    "run.hybrid.evidence_recall_at_10",
                    metrics.evidence_coverage.value,
                ),
                (
                    "run.hybrid.abstention_precision",
                    metrics.abstention_precision.value,
                ),
                (
                    "run.hybrid.abstention_recall",
                    metrics.abstention_recall.value,
                ),
            ] {
                match value.filter(|v| v.is_finite()) {
                    Some(value) => inputs.push((key, GateInput::Value { value })),
                    None => notes.push(format!("{key}: undefined; not measured")),
                }
            }
        }
        None => notes.push(format!(
            "run: the {} arm has no measured overall result; G5 metrics not measured",
            G5_ARM.label()
        )),
    }
    (inputs, notes)
}

/// The per-question comparison of two `memory-bench` results.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodingComparison {
    /// Questions that passed in the reference results.
    pub reference_passed: Vec<String>,
    /// Of those, the ones that do not pass (or are missing) in the new results.
    pub regressed: Vec<String>,
    /// Questions whose latest fact came first in the reference and does not
    /// in the new results (or which are missing there).
    pub fresh_regressed: Vec<String>,
}

/// Whether one `coding.questions` entry passed: no forbidden record
/// delivered, the latest fact not ranked below an older one, and either
/// every relevant record in the top 5 (`recall_at_5` 1.0) or, for a
/// question without relevant records (`recall_at_5` null), an abstention.
/// `None` when a field it needs is missing or of the wrong type.
pub fn coding_question_passed(question: &Json) -> Option<bool> {
    let forbidden_absent = question.get("forbidden_absent")?.as_bool()?;
    let latest_first = match question.get("latest_first") {
        None | Some(Json::Null) => None,
        Some(value) => Some(value.as_bool()?),
    };
    let found = match question.get("recall_at_5")? {
        Json::Null => question.get("abstained")?.as_bool()?,
        value => value.as_f64()? >= 1.0 - 1e-9,
    };
    Some(forbidden_absent && latest_first != Some(false) && found)
}

fn coding_questions(results: &Json) -> Option<BTreeMap<String, &Json>> {
    let questions = results.get("coding")?.get("questions")?.as_array()?;
    let mut by_id = BTreeMap::new();
    for question in questions {
        if let Some(id) = question.get("id").and_then(Json::as_str) {
            by_id.entry(id.to_string()).or_insert(question);
        }
    }
    Some(by_id)
}

/// Compares `new` with `reference` question by question (never by the
/// aggregate). A question that passed in `reference` regresses when it does
/// not pass in `new`, cannot be judged there, or is missing there.
pub fn compare_coding(reference: &Json, new: &Json) -> Option<CodingComparison> {
    let reference = coding_questions(reference)?;
    let new = coding_questions(new)?;
    let mut comparison = CodingComparison::default();
    for (id, question) in &reference {
        if coding_question_passed(question) == Some(true) {
            comparison.reference_passed.push(id.clone());
            let still = new
                .get(id)
                .copied()
                .and_then(coding_question_passed)
                .unwrap_or(false);
            if !still {
                comparison.regressed.push(id.clone());
            }
        }
        if question.get("latest_first").and_then(Json::as_bool) == Some(true) {
            let still = new
                .get(id)
                .and_then(|q| q.get("latest_first"))
                .and_then(Json::as_bool)
                == Some(true);
            if !still {
                comparison.fresh_regressed.push(id.clone());
            }
        }
    }
    Some(comparison)
}

/// Whether `op` is reachable as something callable in the capability
/// registry: an action of its tool, a tool of its name, or an action whose
/// native CLI words are its proposed words.
fn is_callable(op: &ax_capability::DeferredOperation) -> bool {
    let as_action =
        ax_capability::get(op.capability).is_some_and(|c| c.action(op.action).is_some());
    let as_tool = ax_capability::CAPABILITIES
        .iter()
        .any(|c| c.id == op.action);
    let as_cli = ax_capability::CAPABILITIES
        .iter()
        .flat_map(|c| c.actions.iter())
        .any(|a| a.cli == Some(op.proposed_cli));
    as_action || as_tool || as_cli
}

/// The deferred operations ([`ax_capability::DEFERRED_OPERATIONS`]) that
/// the registry nevertheless makes callable, as `capability.action`.
pub fn deferred_callable() -> Vec<String> {
    ax_capability::DEFERRED_OPERATIONS
        .iter()
        .filter(|op| is_callable(op))
        .map(|op| format!("{}.{}", op.capability, op.action))
        .collect()
}

/// Whether the `ax_learned_memory` action is deferred and not callable.
pub fn deferred_and_not_callable(action: &str) -> bool {
    ax_capability::deferred_learned_memory_action(action).is_some_and(|op| !is_callable(op))
}

/// Whether the packaged adapter states are drafts only (P08: the other
/// states belong to the P09 registry).
pub fn adapter_states_draft_only() -> bool {
    !ax_training::AdapterState::ALL.is_empty()
        && ax_training::AdapterState::ALL
            .iter()
            .all(|state| *state == ax_training::AdapterState::Draft)
}

/// Whether `learned` is never routed: it is not a routed kind, and a
/// router built from a configuration that switches it on and puts it first
/// runs with it off and out of the order.
pub fn learned_never_routed() -> bool {
    use ax_memory::provider::{
        MemoryProvidersConfig, ProviderKind, ResolvedProject, Router, ROUTED_KINDS,
    };
    if ROUTED_KINDS.contains(&ProviderKind::Learned) {
        return false;
    }
    let mut config = MemoryProvidersConfig {
        enabled: true,
        ..MemoryProvidersConfig::default()
    };
    config.providers.learned = true;
    config.order.retain(|kind| *kind != ProviderKind::Learned);
    config.order.insert(0, ProviderKind::Learned);
    let resolved = ResolvedProject {
        replication_id: None,
        canonical_root: "ax-bench-gates-probe".into(),
    };
    match Router::from_config(config, resolved) {
        Some(router) => {
            let config = router.executor().config();
            !config.providers.learned && !config.order.contains(&ProviderKind::Learned)
        }
        None => false,
    }
}

/// What G6 found under a learned-memory home.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LearnedHomeScan {
    pub projects: u64,
    pub feasibility_records: u64,
    pub adapters: u64,
    /// Every feasibility record is absent or `not_measured`, and readable.
    pub feasibility_ok: bool,
    /// Every adapter manifest says `draft`, and is readable.
    pub adapters_all_draft: bool,
    pub notes: Vec<String>,
}

fn sorted_dirs(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{} not listed ({error})", dir.display())),
    };
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("{} not listed ({e})", dir.display()))?;
        let kind = entry
            .file_type()
            .map_err(|e| format!("{} not listed ({e})", entry.path().display()))?;
        if kind.is_dir() {
            dirs.push(entry.path());
        }
    }
    dirs.sort();
    Ok(dirs)
}

/// Reads `<home>/.ax/learned-memory/<project>/`: each project's feasibility
/// record with `ax_training::read_feasibility` (an unreadable or invalid
/// record fails), and each `jobs/<job>/output/adapter.json` as JSON (a
/// state other than `draft`, or an unreadable manifest, fails). A home
/// without learned memory has neither, which passes. An unlistable
/// directory, or an empty or relative `home`, is an error (not measured).
pub fn scan_learned_home(home: &Path) -> Result<LearnedHomeScan, String> {
    use ax_training::evaluation::EVALUATIONS_DIR;
    use ax_training::jobs::store::{JOBS_DIR, OUTPUT_DIR};
    use ax_training::package::ADAPTER_MANIFEST_FILE;

    // An empty or relative home would scan `./.ax` of the working
    // directory and pass vacuously (S13): refuse it, so G6 is NOT_MEASURED.
    if home.as_os_str().is_empty() || !home.is_absolute() {
        return Err(format!(
            "the learned home `{}` is empty or relative (HOME and AX_HOME_DIR unset?)",
            home.display()
        ));
    }
    let root = home.join(".ax").join(LEARNED_MEMORY_DIR);
    let mut scan = LearnedHomeScan {
        feasibility_ok: true,
        adapters_all_draft: true,
        ..LearnedHomeScan::default()
    };
    for project in sorted_dirs(&root)? {
        scan.projects += 1;
        match ax_training::read_feasibility(&project.join(EVALUATIONS_DIR)) {
            Ok(None) => {}
            Ok(Some(record)) => {
                scan.feasibility_records += 1;
                if record.state != ax_training::FeasibilityState::NotMeasured {
                    scan.feasibility_ok = false;
                    scan.notes.push(format!(
                        "feasibility of {} is {}",
                        project.display(),
                        record.state
                    ));
                }
            }
            Err(error) => {
                scan.feasibility_ok = false;
                scan.notes.push(format!(
                    "feasibility of {} not readable ({error})",
                    project.display()
                ));
            }
        }
        for job in sorted_dirs(&project.join(JOBS_DIR))? {
            let manifest = job.join(OUTPUT_DIR).join(ADAPTER_MANIFEST_FILE);
            let bytes = match std::fs::read(&manifest) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    scan.adapters_all_draft = false;
                    scan.notes.push(format!(
                        "adapter {} not readable ({error})",
                        manifest.display()
                    ));
                    continue;
                }
            };
            scan.adapters += 1;
            let state = serde_json::from_slice::<Json>(&bytes)
                .ok()
                .and_then(|v| v.get("state").and_then(Json::as_str).map(str::to_string));
            if state.as_deref() != Some(ax_training::AdapterState::Draft.as_str()) {
                scan.adapters_all_draft = false;
                scan.notes.push(format!(
                    "adapter {} has state {}",
                    manifest.display(),
                    state.as_deref().unwrap_or("<unreadable>")
                ));
            }
        }
    }
    Ok(scan)
}

/// The verdicts as a plain-text table: one row per gate, then its checks.
pub fn render_table(report: &GatesReport) -> String {
    let mut out = format!(
        "{:<5} {:<9} {:<15} {}\n",
        "GATE", "KIND", "VERDICT", "BLOCKS"
    );
    for gate in &report.gates {
        let kind = match gate.kind {
            GateKind::Blocking => "blocking",
            GateKind::Watch => "watch",
        };
        out.push_str(&format!(
            "{:<5} {:<9} {:<15} {}\n",
            gate.id.as_str(),
            kind,
            gate.verdict.as_str(),
            if gate.blocks { "yes" } else { "no" }
        ));
        for check in &gate.checks {
            out.push_str(&format!(
                "      {:<40} {:<15} {}\n",
                check.id,
                check.verdict.as_str(),
                check.detail
            ));
        }
    }
    out.push_str(&format!(
        "commit: {}\n",
        report.commit.as_deref().unwrap_or("not recorded")
    ));
    if report.untrusted {
        out.push_str("UNTRUSTED: verdicts from an --inputs file; never a release verdict\n");
    }
    out.push_str(&format!(
        "{}: {}\n",
        report.gates_version,
        if report.blocked {
            "BLOCKED"
        } else {
            "not blocked"
        }
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_file() -> GateFile {
        GateFile {
            schema_version: GATES_SCHEMA_VERSION,
            gates_version: "gates-test".into(),
            gates: GateId::ALL
                .into_iter()
                .map(|id| GateSpec {
                    id,
                    kind: id.decided_kind(),
                    title: format!("gate {id}"),
                    checks: vec![CheckSpec {
                        id: format!("{}-check", id.as_str().to_lowercase()),
                        input: format!("{}-input", id.as_str().to_lowercase()),
                        rule: CheckRule::TestsPassed,
                        description: String::new(),
                        note: None,
                    }],
                    note: None,
                })
                .collect(),
            note: None,
        }
    }

    #[test]
    fn gate_schema_has_no_pink_gate_field() {
        let file = sample_file();
        file.validate().expect("valid");
        assert_eq!(GateId::ALL.len(), 6);
        assert_eq!(GateId::G5.decided_kind(), GateKind::Watch);
        for id in [GateId::G1, GateId::G2, GateId::G3, GateId::G4, GateId::G6] {
            assert_eq!(id.decided_kind(), GateKind::Blocking);
        }

        // Nothing in a serialised gate file, inputs or report names it.
        let inputs = GateInputs::default();
        let report = evaluate(&file, &inputs);
        for text in [
            serde_json::to_string(&file).unwrap(),
            serde_json::to_string(&inputs).unwrap(),
            serde_json::to_string(&report).unwrap(),
        ] {
            let lower = text.to_lowercase();
            assert!(!lower.contains("pink"), "{text}");
            assert!(!lower.contains("state.json"), "{text}");
        }

        // A gate file, gate, check or inputs document that tries to carry
        // one is refused.
        let mut value = serde_json::to_value(&file).unwrap();
        value["pink_gate"] = serde_json::json!("PAUSED");
        assert!(serde_json::from_value::<GateFile>(value).is_err());
        let mut value = serde_json::to_value(&file).unwrap();
        value["gates"][0]["pinkGate"] = serde_json::json!(true);
        assert!(serde_json::from_value::<GateFile>(value).is_err());
        let value = serde_json::json!({"values": {}, "pink_gate": "PAUSED"});
        assert!(serde_json::from_value::<GateInputs>(value).is_err());

        // The evaluation rule: missing input on a blocking gate is
        // NOT_MEASURED and blocks; on the WATCH gate it does not block.
        assert!(report.blocked);
        for gate in &report.gates {
            assert_eq!(gate.verdict, Verdict::NotMeasured, "{}", gate.id);
            assert_eq!(gate.blocks, gate.kind == GateKind::Blocking, "{}", gate.id);
        }
        // All inputs passing: nothing blocks. G5 failing: WATCH, no block.
        let mut inputs = GateInputs::default();
        for id in GateId::ALL {
            let failed = u64::from(id == GateId::G5);
            inputs.values.insert(
                format!("{}-input", id.as_str().to_lowercase()),
                GateInput::Tests { passed: 3, failed },
            );
        }
        let report = evaluate(&file, &inputs);
        assert!(!report.blocked);
        let g5 = report.gates.iter().find(|g| g.id == GateId::G5).unwrap();
        assert_eq!(g5.verdict, Verdict::Watch);
        // A file missing G3 cannot pass.
        let mut partial = file.clone();
        partial.gates.retain(|g| g.id != GateId::G3);
        assert!(partial.validate().is_err());
        assert!(evaluate(&partial, &inputs).blocked);

        // Verdict spelling.
        assert_eq!(
            serde_json::to_string(&Verdict::NotMeasured).unwrap(),
            "\"NOT_MEASURED\""
        );
        assert_eq!(
            serde_json::to_string(&Verdict::NotApplicable).unwrap(),
            "\"NOT_APPLICABLE\""
        );
    }

    // -----------------------------------------------------------------
    // Round R08: the gate file, the collector and the evaluation rules.
    // -----------------------------------------------------------------

    const GATES_V1: &str = include_str!("../../../benchmarks/intelligence/gates-v1.json");
    const RELEASE_GATES_SH: &str = include_str!("../../../scripts/release-gates.sh");
    const P01_RESULTS: &str = include_str!(
        "../../../benchmarks/memory/results/db04d5bb50c5fa16f03ca9a71d109c6cf466bdcb.json"
    );

    fn gates_v1() -> GateFile {
        serde_json::from_str(GATES_V1).expect("gates-v1.json parses")
    }

    /// An input that passes each check of `file`.
    fn passing_inputs(file: &GateFile) -> GateInputs {
        let mut inputs = GateInputs::default();
        for check in file.gates.iter().flat_map(|g| &g.checks) {
            let input = match &check.rule {
                CheckRule::TestsPassed => GateInput::Tests {
                    passed: 3,
                    failed: 0,
                },
                CheckRule::CountZero => GateInput::Count { value: 0 },
                CheckRule::FlagIs { expected } => GateInput::Flag { value: *expected },
                CheckRule::ValueAtMost { max } => GateInput::Value { value: *max },
                CheckRule::ValueAtLeast { min } => GateInput::Value { value: *min },
                CheckRule::NotApplicable { .. } => continue,
            };
            inputs.values.insert(check.input.clone(), input);
        }
        inputs
    }

    fn gate(report: &GatesReport, id: GateId) -> &GateOutcome {
        report.gates.iter().find(|g| g.id == id).expect("gate")
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn gates_v1_parses_and_validates() {
        let file = gates_v1();
        file.validate().expect("gates-v1.json is valid");
        assert_eq!(file.gates_version, "gates-v1");
        let mut tests_keys = BTreeSet::new();
        for check in file.gates.iter().flat_map(|g| &g.checks) {
            if matches!(check.rule, CheckRule::NotApplicable { .. }) {
                continue;
            }
            if check.input.starts_with("tests.") {
                tests_keys.insert(check.input.clone());
            } else {
                assert!(
                    INPUT_KEYS.contains(&check.input.as_str()),
                    "{} reads `{}`, which the collector never produces",
                    check.id,
                    check.input
                );
            }
        }
        // Every test key is one the script records: `<crate> <target>` on
        // a run line, or the literal key.
        for key in &tests_keys {
            let rest = key.strip_prefix("tests.").unwrap();
            let (krate, target) = rest.split_once('.').unwrap();
            let named = RELEASE_GATES_SH.contains(&format!("{krate} {target}"))
                || RELEASE_GATES_SH.contains(key.as_str());
            assert!(named, "scripts/release-gates.sh does not record {key}");
        }
        // G1 7, G2 4, G3 7, G4 3 (two combined runs and brain_scale).
        assert_eq!(tests_keys.len(), 7 + 4 + 7 + 3, "{tests_keys:?}");
        // The N/A checks of OD-26 and P09.
        let na: Vec<&str> = file
            .gates
            .iter()
            .flat_map(|g| &g.checks)
            .filter(|c| matches!(c.rule, CheckRule::NotApplicable { .. }))
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(na, ["g5-multi-document-5pp", "g6-model-approval"]);
        // G5 thresholds: P95 delta at most 5 %, coverage at least 0.95.
        let g5 = file.gates.iter().find(|g| g.id == GateId::G5).unwrap();
        assert_eq!(g5.kind, GateKind::Watch);
        let coverage = g5
            .checks
            .iter()
            .find(|c| c.input == "run.hybrid.evidence_recall_at_10")
            .unwrap();
        assert_eq!(coverage.rule, CheckRule::ValueAtLeast { min: 0.95 });
        let deltas: Vec<&CheckSpec> = g5
            .checks
            .iter()
            .filter(|c| c.input.starts_with("overhead."))
            .collect();
        assert_eq!(deltas.len(), 4);
        assert!(deltas
            .iter()
            .all(|c| c.rule == CheckRule::ValueAtMost { max: 5.0 }));
        // No Pink Gate anywhere in the file.
        let lower = GATES_V1.to_lowercase();
        assert!(!lower.contains("pink") && !lower.contains("state.json"));
    }

    #[test]
    fn missing_input_is_not_measured_and_blocks() {
        let file = gates_v1();
        let all = passing_inputs(&file);
        let report = evaluate(&file, &all);
        assert!(!report.blocked, "{}", render_table(&report));
        for id in [GateId::G1, GateId::G2, GateId::G3, GateId::G4, GateId::G6] {
            assert_eq!(gate(&report, id).verdict, Verdict::Pass, "{id}");
        }

        // One missing test target blocks its gate, NOT_MEASURED.
        let mut inputs = all.clone();
        inputs.values.remove("tests.ax-cli.p14_replication");
        let report = evaluate(&file, &inputs);
        let g3 = gate(&report, GateId::G3);
        assert_eq!(g3.verdict, Verdict::NotMeasured);
        assert!(g3.blocks && report.blocked);
        let check = g3
            .checks
            .iter()
            .find(|c| c.id == "g3-ax-cli-p14-replication")
            .unwrap();
        assert_eq!(check.verdict, Verdict::NotMeasured);

        // An input of the wrong kind is not measured either.
        let mut inputs = all.clone();
        inputs.values.insert(
            "g6.adapters_all_draft".into(),
            GateInput::Count { value: 0 },
        );
        let report = evaluate(&file, &inputs);
        assert_eq!(gate(&report, GateId::G6).verdict, Verdict::NotMeasured);
        assert!(report.blocked);

        // Nothing collected: every blocking gate is NOT_MEASURED and blocks.
        let dir = tempfile::tempdir().unwrap();
        let mut paths = ArtefactPaths::in_run_dir(dir.path());
        paths.p01_memory_bench = None;
        let collected = collect_inputs(&paths);
        for key in [
            "tests.combined.plain",
            "security.leakage",
            "security.revoked_retrievals",
            "contract.transport_mismatches",
            "memory_bench.coding_regressions",
            "g6.adapters_all_draft",
            "g6.feasibility_absent_or_not_measured",
        ] {
            assert!(!collected.inputs.values.contains_key(key), "{key}");
        }
        let report = evaluate(&file, &collected.inputs);
        assert!(report.blocked);
        for id in [GateId::G1, GateId::G2, GateId::G3, GateId::G4, GateId::G6] {
            let outcome = gate(&report, id);
            assert_eq!(outcome.verdict, Verdict::NotMeasured, "{id}");
            assert!(outcome.blocks, "{id}");
        }

        // A test run that did not finish (a build error) is a failure, not
        // a pass.
        let run = |feature_set: &str, exit_code: i32, passed: u64, result_lines: u64| TestRun {
            key: "tests.ax-mcp.parity_matrix".into(),
            krate: "ax-mcp".into(),
            target: "parity_matrix".into(),
            feature_set: feature_set.into(),
            exit_code,
            passed,
            failed: 0,
            ignored: 0,
            result_lines,
            not_run: false,
            expected_feature_sets: Vec::new(),
        };
        let tests = TestsFile {
            schema_version: TESTS_SCHEMA_VERSION,
            results: vec![run("plain", 0, 12, 1), run("intelligence", 101, 0, 0)],
            commit: None,
            dirty: None,
            run_as_root: None,
            skipped_tests: Vec::new(),
        };
        let inputs = tests_inputs(&tests);
        assert_eq!(
            inputs["tests.ax-mcp.parity_matrix"],
            GateInput::Tests {
                passed: 12,
                failed: 1
            }
        );

        // S02: a feature set the disk guard skipped is not run, so the key
        // is NOT_MEASURED even though the other set passed; a key missing
        // an expected feature set is NOT_MEASURED too.
        let both = vec!["plain".to_string(), "intelligence".to_string()];
        let mut skipped = run("intelligence", 0, 0, 0);
        skipped.not_run = true;
        let mut plain = run("plain", 0, 12, 1);
        plain.expected_feature_sets = both.clone();
        let tests = TestsFile {
            results: vec![plain.clone(), skipped],
            ..tests.clone()
        };
        let (inputs, notes) = tests_inputs_with_notes(&tests);
        assert!(!inputs.contains_key("tests.ax-mcp.parity_matrix"));
        assert!(notes.iter().any(|n| n.contains("did not run")), "{notes:?}");
        let tests = TestsFile {
            results: vec![plain],
            ..tests.clone()
        };
        let (inputs, notes) = tests_inputs_with_notes(&tests);
        assert!(!inputs.contains_key("tests.ax-mcp.parity_matrix"));
        assert!(notes.iter().any(|n| n.contains("no run of")), "{notes:?}");
    }

    #[test]
    fn watch_never_blocks() {
        let file = gates_v1();
        let mut inputs = passing_inputs(&file);
        for (key, input) in [
            (
                "overhead.routing.recall.p95_delta_pct",
                GateInput::Value { value: 40.0 },
            ),
            (
                "overhead.learned_memory.preflight.p95_delta_pct",
                GateInput::Value { value: 12.5 },
            ),
            (
                "run.hybrid.evidence_recall_at_10",
                GateInput::Value { value: 0.2 },
            ),
            (
                "memory_bench.fresh_fact_regressions",
                GateInput::Count { value: 2 },
            ),
        ] {
            inputs.values.insert(key.into(), input);
        }
        let report = evaluate(&file, &inputs);
        let g5 = gate(&report, GateId::G5);
        assert_eq!(g5.verdict, Verdict::Watch);
        assert!(!g5.blocks);
        assert!(!report.blocked, "{}", render_table(&report));

        // Not measured on the WATCH gate does not block either.
        let g5_spec = file.gates.iter().find(|g| g.id == GateId::G5).unwrap();
        for check in &g5_spec.checks {
            inputs.values.remove(&check.input);
        }
        let report = evaluate(&file, &inputs);
        let g5 = gate(&report, GateId::G5);
        assert_eq!(g5.verdict, Verdict::NotMeasured);
        assert!(!g5.blocks && !report.blocked);
        // Whatever the verdict, a WATCH gate does not block.
        for verdict in [
            Verdict::Pass,
            Verdict::Fail,
            Verdict::Watch,
            Verdict::NotMeasured,
            Verdict::NotApplicable,
        ] {
            assert!(!blocks(GateKind::Watch, verdict));
        }
    }

    fn question(id: &str, recall: Option<f64>, abstained: bool) -> serde_json::Value {
        serde_json::json!({
            "id": id,
            "recall_at_5": recall,
            "abstained": abstained,
            "forbidden_absent": true,
            "latest_first": null,
        })
    }

    fn results(questions: Vec<serde_json::Value>) -> serde_json::Value {
        serde_json::json!({"coding": {"questions": questions}})
    }

    #[test]
    fn coding_regression_is_per_question() {
        // Same aggregate (one of two found), but `a` regressed; a missing
        // question and a lost abstention regress too.
        let p01 = results(vec![
            question("a", Some(1.0), false),
            question("b", Some(0.0), false),
            question("gone", Some(1.0), false),
            question("quiet", None, true),
        ]);
        let new = results(vec![
            question("a", Some(0.0), false),
            question("b", Some(1.0), false),
            question("quiet", None, false),
        ]);
        let comparison = compare_coding(&p01, &new).unwrap();
        assert_eq!(comparison.reference_passed, ["a", "gone", "quiet"]);
        assert_eq!(comparison.regressed, ["a", "gone", "quiet"]);
        assert!(comparison.fresh_regressed.is_empty());

        // A forbidden record or a stale latest fact fails a question.
        let mut leaked = question("a", Some(1.0), false);
        leaked["forbidden_absent"] = serde_json::json!(false);
        assert_eq!(coding_question_passed(&leaked), Some(false));
        let mut stale = question("k", Some(1.0), false);
        stale["latest_first"] = serde_json::json!(false);
        assert_eq!(coding_question_passed(&stale), Some(false));
        assert_eq!(
            coding_question_passed(&serde_json::json!({"id": "x"})),
            None
        );

        // Fresh facts are compared per question too.
        let mut fresh = question("k", Some(1.0), false);
        fresh["latest_first"] = serde_json::json!(true);
        let comparison = compare_coding(&results(vec![fresh]), &results(vec![stale])).unwrap();
        assert_eq!(comparison.fresh_regressed, ["k"]);
        assert_eq!(comparison.regressed, ["k"]);

        // The P01 results against themselves: no regression, and twelve of
        // the nineteen questions passed there.
        let p01: serde_json::Value = serde_json::from_str(P01_RESULTS).unwrap();
        let comparison = compare_coding(&p01, &p01).unwrap();
        assert_eq!(comparison.reference_passed.len(), 12, "{comparison:?}");
        assert!(comparison.regressed.is_empty());
        assert!(comparison.fresh_regressed.is_empty());
        assert!(comparison
            .reference_passed
            .iter()
            .any(|id| id == "knowledge-update"));
        // A malformed file is not measured, never a pass.
        assert!(compare_coding(&p01, &serde_json::json!({"coding": {}})).is_none());
    }

    #[test]
    fn g6_fails_on_a_non_draft_adapter_or_positive_feasibility() {
        // The code invariants hold in this build.
        assert!(adapter_states_draft_only());
        assert!(learned_never_routed());
        assert!(deferred_and_not_callable("models_activate"));
        assert!(deferred_and_not_callable("models_rollback"));
        assert!(!deferred_and_not_callable("status"));
        assert!(deferred_callable().is_empty(), "{:?}", deferred_callable());

        // An empty or relative home is refused, so G6 is NOT_MEASURED,
        // never a pass (S13).
        assert!(scan_learned_home(Path::new("")).is_err());
        assert!(scan_learned_home(Path::new("relative/home")).is_err());

        // A home without learned memory passes.
        let home = tempfile::tempdir().unwrap();
        let scan = scan_learned_home(home.path()).unwrap();
        assert!(scan.feasibility_ok && scan.adapters_all_draft);
        assert_eq!(scan.projects, 0);

        // A draft adapter passes; a second one in another state fails.
        let project = home.path().join(".ax").join(LEARNED_MEMORY_DIR).join("p1");
        let adapter = |job: &str| {
            project
                .join(ax_training::jobs::store::JOBS_DIR)
                .join(job)
                .join(ax_training::jobs::store::OUTPUT_DIR)
                .join(ax_training::package::ADAPTER_MANIFEST_FILE)
        };
        write(&adapter("job-1"), r#"{"state": "draft"}"#);
        let scan = scan_learned_home(home.path()).unwrap();
        assert!(scan.adapters_all_draft && scan.feasibility_ok);
        assert_eq!((scan.projects, scan.adapters), (1, 1));
        write(&adapter("job-2"), r#"{"state": "active"}"#);
        let scan = scan_learned_home(home.path()).unwrap();
        assert!(!scan.adapters_all_draft);
        assert!(scan.feasibility_ok);

        // A positive feasibility record fails.
        let other = tempfile::tempdir().unwrap();
        let evaluations = other
            .path()
            .join(".ax")
            .join(LEARNED_MEMORY_DIR)
            .join("p2")
            .join(ax_training::evaluation::EVALUATIONS_DIR);
        write(
            &evaluations.join(ax_training::evaluation::FEASIBILITY_FILE),
            r#"{"schema_version": 1, "project_key": "p2", "state": "positive",
                "reason": "measured", "decided_by": "someone",
                "evaluated_at": "2026-12-08T00:00:00Z"}"#,
        );
        let scan = scan_learned_home(other.path()).unwrap();
        assert!(!scan.feasibility_ok);
        assert!(scan.adapters_all_draft);

        // Through the collector, both homes fail G6, which blocks.
        let file = gates_v1();
        for home in [home.path(), other.path()] {
            let paths = ArtefactPaths {
                learned_home: Some(home.to_path_buf()),
                ..ArtefactPaths::default()
            };
            let collected = collect_inputs(&paths);
            let mut inputs = passing_inputs(&file);
            for key in [
                "g6.adapters_all_draft",
                "g6.feasibility_absent_or_not_measured",
            ] {
                let input = collected.inputs.values[key].clone();
                inputs.values.insert(key.into(), input);
            }
            let report = evaluate(&file, &inputs);
            let g6 = gate(&report, GateId::G6);
            assert_eq!(g6.verdict, Verdict::Fail);
            assert!(g6.blocks && report.blocked);
        }
    }

    #[test]
    fn verdict_ignores_state_json() {
        let file = gates_v1();
        // A state.json that would pass every gate if anything read it as
        // inputs, and that carries a Pink Gate field.
        let mut state = serde_json::to_value(passing_inputs(&file)).unwrap();
        state["pinkGate"] = serde_json::json!({"status": "OPEN", "approved": true});
        state["gates"] = serde_json::json!({"G1": "PASS", "G3": "PASS", "G6": "PASS"});
        let state = serde_json::to_string(&state).unwrap();

        let home = tempfile::tempdir().unwrap();
        let with_state = tempfile::tempdir().unwrap();
        let without = tempfile::tempdir().unwrap();
        write(&with_state.path().join("state.json"), &state);
        let collect = |dir: &Path| {
            let mut paths = ArtefactPaths::in_run_dir(dir);
            paths.p01_memory_bench = None;
            paths.learned_home = Some(home.path().to_path_buf());
            collect_inputs(&paths)
        };
        let a = collect(with_state.path());
        let b = collect(without.path());
        assert_eq!(a.inputs, b.inputs);
        let report_a = evaluate(&file, &a.inputs);
        let report_b = evaluate(&file, &b.inputs);
        assert_eq!(report_a, report_b);
        assert!(report_a.blocked);
        for text in [
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&report_a).unwrap(),
            render_table(&report_a),
        ] {
            let lower = text.to_lowercase();
            assert!(!lower.contains("pink"), "{text}");
            assert!(!lower.contains("state.json"), "{text}");
        }
        // Handing the state file over as the tests artefact gives nothing:
        // it is not a tests file.
        let paths = ArtefactPaths {
            tests: Some(with_state.path().join("state.json")),
            ..ArtefactPaths::default()
        };
        let collected = collect_inputs(&paths);
        assert!(!collected
            .inputs
            .values
            .keys()
            .any(|key| key.starts_with("tests.")));
    }

    // -----------------------------------------------------------------
    // Round P15-C01a: OD-39 G3, arm errors, stale artefacts, S05.
    // -----------------------------------------------------------------

    fn facts(project: &str) -> crate::leakage::RecordFacts {
        crate::leakage::RecordFacts {
            project: project.into(),
            visibility: None,
            owner: None,
        }
    }

    /// A run of one case `c1` in project `alpha`, asked by `alice`, on the
    /// hybrid arm, delivering `ranked`; `alpha-stale` is a stale record of
    /// alpha, `beta-1` a record of another project.
    fn tiny_run(ranked: &[&str], error: Option<&str>) -> RunOutput {
        let outcome = crate::retrieval::CaseOutcome {
            case_id: "c1".into(),
            category: crate::schema::Category::SingleFact,
            arm: ArmId::Hybrid,
            ranked: ranked.iter().map(|s| s.to_string()).collect(),
            top_score: Some(0.9),
            abstained: false,
            forbidden_hits: ranked.iter().map(|s| s.to_string()).collect(),
            context_bytes: 0,
            latency_ms: 1.0,
        };
        RunOutput {
            schema_version: crate::retrieval::RUN_SCHEMA_VERSION,
            split: crate::schema::Split::Dev,
            set_id: "test".into(),
            fixture_version: "test".into(),
            synthetic: true,
            dataset_hashes: BTreeMap::new(),
            config: BTreeMap::new(),
            outcomes: vec![outcome],
            arms: Vec::new(),
            learned: crate::retrieval::learned_result(),
            access: vec![crate::retrieval::AccessDecision {
                case_id: "c1".into(),
                principal: "alice".into(),
                project: "alpha".into(),
                as_of_ms: None,
                allowed: true,
                code: None,
            }],
            diagnostics: vec![crate::retrieval::ArmDiagnostic {
                case_id: "c1".into(),
                arm: ArmId::Hybrid,
                answered_by: None,
                error: error.map(str::to_string),
                latency_samples_ms: vec![1.0],
                first_call_ms: None,
                order_positions: Vec::new(),
            }],
            materialisations: vec![crate::load::MaterialisationSummary {
                as_of_ms: None,
                applied_events: Vec::new(),
                live: BTreeMap::new(),
                purged: BTreeMap::new(),
                grants: BTreeMap::from([("alice".to_string(), vec!["alpha".to_string()])]),
                warnings: Vec::new(),
            }],
            nondeterminism: Vec::new(),
            warnings: Vec::new(),
            case_resources: Vec::new(),
            case_scores: Vec::new(),
            answers: Vec::new(),
            run_resources: None,
            commit: Some("0123456789abcdef".into()),
            dirty: Some(false),
            build_commit: Some("0123456789abcdef".into()),
            record_index: BTreeMap::from([
                ("alpha-stale".to_string(), facts("alpha")),
                ("beta-1".to_string(), facts("beta")),
            ]),
        }
    }

    fn count_of(inputs: &[(&'static str, GateInput)], key: &str) -> Option<u64> {
        inputs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, input)| match input {
                GateInput::Count { value } => *value,
                other => panic!("{key} is {other:?}"),
            })
    }

    #[test]
    fn stale_hit_does_not_fail_g3_and_cross_project_hit_does() {
        let file = gates_v1();

        // run.json: a stale record of the asker's own project is a forbidden
        // hit, not a leak; another project's record is a leak.
        let (inputs, _) = run_inputs(&tiny_run(&["alpha-stale"], None));
        assert_eq!(count_of(&inputs, "security.run_leaks"), Some(0));
        assert_eq!(count_of(&inputs, "run.arm_errors"), Some(0));
        let (inputs, _) = run_inputs(&tiny_run(&["beta-1"], None));
        assert_eq!(count_of(&inputs, "security.run_leaks"), Some(1));

        // leakage.json: the same split through the collector and G3.
        let arm = |leaks: u64, quality_hits: u64| LeakageCount {
            arm: ArmId::Hybrid,
            cases: 1,
            leaks,
            leaked: BTreeMap::new(),
            counts_for_g3: true,
            quality_hits,
            quality: BTreeMap::new(),
            owner_only_hits: 0,
            owner_only: BTreeMap::new(),
            errored: Vec::new(),
            unclassified: Vec::new(),
        };
        let verdicts = |leakage: LeakageArtefact| {
            let (collected, _) = leakage_inputs(&leakage);
            let mut inputs = passing_inputs(&file);
            for (key, input) in collected {
                inputs.values.insert(key.into(), input);
            }
            evaluate(&file, &inputs)
        };
        let stale = verdicts(LeakageArtefact {
            arms: vec![arm(0, 1)],
            ..LeakageArtefact::default()
        });
        assert_eq!(gate(&stale, GateId::G3).verdict, Verdict::Pass);
        assert_eq!(gate(&stale, GateId::G5).verdict, Verdict::Watch);
        assert!(!stale.blocked, "{}", render_table(&stale));
        let cross = verdicts(LeakageArtefact {
            arms: vec![arm(1, 0)],
            ..LeakageArtefact::default()
        });
        assert_eq!(gate(&cross, GateId::G3).verdict, Verdict::Fail);
        assert!(cross.blocked);

        // The outside reference never counts for G3.
        let mut bm25 = arm(4, 0);
        bm25.arm = ArmId::Bm25Ref;
        bm25.counts_for_g3 = false;
        let reference = verdicts(LeakageArtefact {
            arms: vec![bm25],
            ..LeakageArtefact::default()
        });
        assert_eq!(gate(&reference, GateId::G3).verdict, Verdict::Pass);
    }

    #[test]
    fn arm_errors_block_g3_and_are_not_leaks() {
        let file = gates_v1();
        let (inputs, notes) = run_inputs(&tiny_run(&["beta-1"], Some("boom")));
        assert_eq!(count_of(&inputs, "run.arm_errors"), Some(1));
        // The errored outcome is excluded from the leak count, and flagged.
        assert_eq!(count_of(&inputs, "security.run_leaks"), Some(0));
        assert!(notes.iter().any(|n| n.contains("c1/hybrid")), "{notes:?}");
        let mut all = passing_inputs(&file);
        for (key, input) in inputs {
            all.values.insert(key.into(), input);
        }
        let report = evaluate(&file, &all);
        assert_eq!(gate(&report, GateId::G3).verdict, Verdict::Fail);
        assert!(report.blocked);
        // Missing, it is NOT_MEASURED and blocks.
        let mut missing = passing_inputs(&file);
        missing.values.remove("run.arm_errors");
        let report = evaluate(&file, &missing);
        assert_eq!(gate(&report, GateId::G3).verdict, Verdict::NotMeasured);
        assert!(report.blocked);
    }

    #[test]
    fn stale_artefact_commit_is_not_measured() {
        let dir = tempfile::tempdir().unwrap();
        let run = tiny_run(&["alpha-stale"], None);
        write(
            &dir.path().join(RUN_FILE),
            &serde_json::to_string(&run).unwrap(),
        );
        let mut paths = ArtefactPaths::in_run_dir(dir.path());
        paths.p01_memory_bench = None;
        paths.expected_commit = Some("0123456789abcdef".into());
        let collected = collect_inputs(&paths);
        assert!(collected.inputs.values.contains_key("run.arm_errors"));
        paths.expected_commit = Some("fedcba9876543210".into());
        let collected = collect_inputs(&paths);
        assert!(!collected.inputs.values.contains_key("run.arm_errors"));
        assert!(
            collected.notes.iter().any(|n| n.contains("S09")),
            "{:?}",
            collected.notes
        );
        assert!(same_commit("0123456789abcdef", "0123456"));
        assert!(!same_commit("0123456789abcdef", "012345"));
        assert!(!same_commit("", ""));
    }

    #[test]
    fn dirty_or_foreign_binary_artefacts_are_not_measured() {
        let measured = |run: &RunOutput, note: &str| {
            let dir = tempfile::tempdir().unwrap();
            write(
                &dir.path().join(RUN_FILE),
                &serde_json::to_string(run).unwrap(),
            );
            let mut paths = ArtefactPaths::in_run_dir(dir.path());
            paths.p01_memory_bench = None;
            paths.expected_commit = Some("0123456789abcdef".into());
            let collected = collect_inputs(&paths);
            if !note.is_empty() {
                assert!(
                    collected.notes.iter().any(|n| n.contains(note)),
                    "{:?}",
                    collected.notes
                );
            }
            collected.inputs.values.contains_key("run.arm_errors")
        };
        let clean = tiny_run(&["alpha-stale"], None);
        assert!(measured(&clean, ""));
        // C01a-F01: a dirty tree, or no dirty flag.
        let mut dirty = clean.clone();
        dirty.dirty = Some(true);
        assert!(!measured(&dirty, "uncommitted changes"));
        dirty.dirty = None;
        assert!(!measured(&dirty, "no dirty flag"));
        // C01a-F09: a binary of another commit, or of an unknown one.
        let mut foreign = clean.clone();
        foreign.build_commit = Some("fedcba9876543210".into());
        assert!(!measured(&foreign, "was built from"));
        foreign.build_commit = None;
        assert!(!measured(&foreign, "no ax-bench build commit"));

        // overhead.json: its own provenance, not the run's (C01a-F02).
        let dir = tempfile::tempdir().unwrap();
        let stamped = |dirty: bool| {
            serde_json::json!({
                "commit": "0123456789abcdef",
                "build_commit": "0123456789abcdef",
                "dirty": dirty,
                "items": [],
            })
            .to_string()
        };
        let mut paths = ArtefactPaths::in_run_dir(dir.path());
        paths.p01_memory_bench = None;
        paths.expected_commit = Some("0123456789abcdef".into());
        write(&dir.path().join(OVERHEAD_FILE), &stamped(true));
        let collected = collect_inputs(&paths);
        assert!(
            collected
                .notes
                .iter()
                .any(|n| n.starts_with("overhead:") && n.contains("uncommitted")),
            "{:?}",
            collected.notes
        );
        write(&dir.path().join(OVERHEAD_FILE), &stamped(false));
        let collected = collect_inputs(&paths);
        assert!(
            !collected.notes.iter().any(|n| n.starts_with("overhead:")
                && (n.contains("not measured (C01a") || n.contains("not parsed"))),
            "{:?}",
            collected.notes
        );
        // The old bare list has no provenance and is not read.
        write(&dir.path().join(OVERHEAD_FILE), "[]");
        let collected = collect_inputs(&paths);
        assert!(
            collected
                .notes
                .iter()
                .any(|n| n.starts_with("overhead:") && n.contains("not parsed")),
            "{:?}",
            collected.notes
        );
    }

    #[test]
    fn a_blocking_gate_of_only_na_checks_is_invalid() {
        let mut file = gates_v1();
        let g3 = file.gates.iter_mut().find(|g| g.id == GateId::G3).unwrap();
        for check in &mut g3.checks {
            check.rule = CheckRule::NotApplicable {
                reason: "test".into(),
            };
        }
        assert!(file.validate().is_err());
    }
}
