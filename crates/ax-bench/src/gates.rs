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
}

/// One gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateSpec {
    pub id: GateId,
    pub kind: GateKind,
    pub title: String,
    pub checks: Vec<CheckSpec>,
}

/// A gate file (`gates-v1.json`), written before any run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateFile {
    pub schema_version: u32,
    /// E.g. `gates-v1`.
    pub gates_version: String,
    pub gates: Vec<GateSpec>,
}

impl GateFile {
    /// The schema version; each of G1–G6 exactly once with its decided
    /// kind; unique check ids; every non-N/A check names an input.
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
/// still evaluates, but every gate of G1–G6 it lacks is reported as a
/// blocking NOT_MEASURED gate, so an incomplete file cannot pass.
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
    }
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
                    }],
                })
                .collect(),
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
}
