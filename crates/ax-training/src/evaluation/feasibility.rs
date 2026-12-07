//! The prototype feasibility record (spec P08 feasibility gate, plan
//! decision 8, owner decision OD-26).
//!
//! `evaluations/feasibility.json` records the state of the gate, why, who
//! decided, the hardware report, and summaries of the baseline and the
//! learned side when they were evaluated. Like the reports, it holds ids
//! and metrics only.
//!
//! **States.** `not_measured`, `positive`, `negative`, `inconclusive`.
//! Anything but `not_measured` is a judgement on measured value against
//! the strongest baseline, so it needs a learned-side result with status
//! `measured` and a measured baseline: [`FeasibilityRecord::decided`]
//! refuses otherwise, and [`FeasibilityRecord::verify`] (run on every write
//! and read) refuses such a document however it was built. Nothing in P08
//! measures the learned side, so in P08 the only record that can be
//! written is `not_measured` with the reason [`NOT_MEASURED_REASON`],
//! decided by [`NOT_MEASURED_DECIDED_BY`]. Under the spec that defers
//! P09–P11.

use std::path::{Path, PathBuf};

use ax_knowledge::Partition;
use serde::{Deserialize, Serialize};

use super::contract::{
    read_document, write_json_atomic, EvaluationReport, SystemResult, SYSTEM_LEARNED,
    SYSTEM_RETRIEVAL_BASELINE,
};
use super::metrics::RECALL_KS;
use crate::error::{Result, TrainingError};
use crate::hardware::HardwareReport;

/// Version of the [`FeasibilityRecord`] document.
pub const FEASIBILITY_SCHEMA_VERSION: u32 = 1;
/// File name of the record inside the evaluations directory.
pub const FEASIBILITY_FILE: &str = "feasibility.json";
/// The reason of the P08 record. It also says that only the memory-recall
/// baseline is measured: the graph-retrieval and hybrid baselines P08.H
/// names are outstanding (P08-R06/SV-F04). The state stays `not_measured`.
pub const NOT_MEASURED_REASON: &str = "no capable hardware (OD-26); only the memory-recall baseline is measured, the graph-retrieval and hybrid baselines are outstanding";
/// Who decided the P08 record.
pub const NOT_MEASURED_DECIDED_BY: &str = "OD-26";
/// The longest reason and `decided_by` (bytes).
pub const MAX_REASON_BYTES: usize = 1024;

string_enum! {
    /// The state of the feasibility gate.
    pub enum FeasibilityState {
        /// No learned-side measurement exists (P08 under OD-26).
        NotMeasured => "not_measured",
        /// Measured value over the strongest baseline at acceptable cost.
        Positive => "positive",
        /// Measured, and inferior or too costly.
        Negative => "negative",
        /// Measured, but the uncertainty does not support a decision.
        Inconclusive => "inconclusive",
    }
}

fn invalid(message: impl Into<String>) -> TrainingError {
    TrainingError::Invalid(message.into())
}

/// Recall at one cut-off, as summarised.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RecallSummary {
    pub k: u32,
    pub value: Option<f64>,
}

/// One system's result in an evaluation, summarised (values only; the
/// report keeps the intervals).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemSummary {
    pub system: String,
    pub eval_id: String,
    pub dataset_version: String,
    pub manifest_hash: String,
    pub set_partition: Partition,
    pub item_count: u64,
    pub measured: bool,
    /// The reason when not measured.
    pub reason: Option<String>,
    pub recall_at_k: Vec<RecallSummary>,
    pub mrr: Option<f64>,
    pub evidence_coverage: Option<f64>,
    pub abstention_precision: Option<f64>,
    pub abstention_recall: Option<f64>,
    pub latency_p50_ms: Option<f64>,
    pub latency_p95_ms: Option<f64>,
}

impl SystemSummary {
    /// The summary of `system` in `report`, if the report has it.
    pub fn from_report(report: &EvaluationReport, system: &str) -> Option<Self> {
        let result: &SystemResult = report.system(system)?;
        let metrics = result.metrics.as_ref();
        let reason = match &result.status {
            super::contract::SystemStatus::Measured => None,
            super::contract::SystemStatus::NotMeasured { reason } => Some(reason.clone()),
        };
        Some(Self {
            system: result.system.clone(),
            eval_id: report.eval_id.clone(),
            dataset_version: report.dataset_version.clone(),
            manifest_hash: report.manifest_hash.clone(),
            set_partition: report.set_partition,
            item_count: report.item_count,
            measured: result.is_measured(),
            reason,
            recall_at_k: metrics
                .map(|metrics| {
                    RECALL_KS
                        .iter()
                        .map(|&k| RecallSummary {
                            k,
                            value: metrics.recall(k).and_then(|metric| metric.value),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            mrr: metrics.and_then(|metrics| metrics.mrr.value),
            evidence_coverage: metrics.and_then(|metrics| metrics.evidence_coverage.value),
            abstention_precision: metrics.and_then(|metrics| metrics.abstention_precision.value),
            abstention_recall: metrics.and_then(|metrics| metrics.abstention_recall.value),
            latency_p50_ms: result.latency.and_then(|latency| latency.p50_ms),
            latency_p95_ms: result.latency.and_then(|latency| latency.p95_ms),
        })
    }
}

/// The feasibility record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeasibilityRecord {
    pub schema_version: u32,
    pub project_key: String,
    pub state: FeasibilityState,
    pub reason: String,
    /// An owner decision id (`OD-26`) or the decider.
    pub decided_by: String,
    pub hardware: HardwareReport,
    /// The retrieval baseline, when an evaluation computed it.
    pub baseline: Option<SystemSummary>,
    /// The learned side; always `None` or not measured in P08.
    pub learned: Option<SystemSummary>,
    /// ISO-8601.
    pub evaluated_at: String,
}

fn check_text(name: &str, text: &str) -> Result<()> {
    if text.trim().is_empty() || text.len() > MAX_REASON_BYTES {
        return Err(invalid(format!(
            "the feasibility {name} is 1 to {MAX_REASON_BYTES} bytes"
        )));
    }
    Ok(())
}

impl FeasibilityRecord {
    /// The P08 record: `not_measured`, [`NOT_MEASURED_REASON`], decided by
    /// [`NOT_MEASURED_DECIDED_BY`], with the baseline (and the learned
    /// side's not-measured entry) of `evaluation` when one was computed.
    /// `invalid` when `evaluation` belongs to another project.
    pub fn not_measured(
        project_key: &str,
        hardware: HardwareReport,
        evaluation: Option<&EvaluationReport>,
        evaluated_at_ms: i64,
    ) -> Result<Self> {
        if let Some(report) = evaluation {
            if report.project_key != project_key {
                return Err(invalid("the evaluation belongs to another project"));
            }
            report.verify()?;
        }
        let record = Self {
            schema_version: FEASIBILITY_SCHEMA_VERSION,
            project_key: project_key.to_string(),
            state: FeasibilityState::NotMeasured,
            reason: NOT_MEASURED_REASON.to_string(),
            decided_by: NOT_MEASURED_DECIDED_BY.to_string(),
            hardware,
            baseline: evaluation
                .and_then(|report| SystemSummary::from_report(report, SYSTEM_RETRIEVAL_BASELINE)),
            learned: evaluation
                .and_then(|report| SystemSummary::from_report(report, SYSTEM_LEARNED)),
            evaluated_at: ax_knowledge::model::iso_from_ms(evaluated_at_ms),
        };
        record.verify()?;
        Ok(record)
    }

    /// A decision other than `not_measured` from `evaluation`. `invalid`
    /// when `state` is `not_measured` (use [`FeasibilityRecord::not_measured`]),
    /// the evaluation belongs to another project, or it lacks a measured
    /// learned-side result and a measured baseline. In P08 the learned side
    /// is never measured, so this always fails.
    pub fn decided(
        project_key: &str,
        state: FeasibilityState,
        reason: &str,
        decided_by: &str,
        hardware: HardwareReport,
        evaluation: &EvaluationReport,
        evaluated_at_ms: i64,
    ) -> Result<Self> {
        if state == FeasibilityState::NotMeasured {
            return Err(invalid(
                "a not_measured record is built with FeasibilityRecord::not_measured",
            ));
        }
        if evaluation.project_key != project_key {
            return Err(invalid("the evaluation belongs to another project"));
        }
        evaluation.verify()?;
        let record = Self {
            schema_version: FEASIBILITY_SCHEMA_VERSION,
            project_key: project_key.to_string(),
            state,
            reason: reason.to_string(),
            decided_by: decided_by.to_string(),
            hardware,
            baseline: SystemSummary::from_report(evaluation, SYSTEM_RETRIEVAL_BASELINE),
            learned: SystemSummary::from_report(evaluation, SYSTEM_LEARNED),
            evaluated_at: ax_knowledge::model::iso_from_ms(evaluated_at_ms),
        };
        record.verify()?;
        Ok(record)
    }

    /// Check the document on its own (see the module documentation).
    pub fn verify(&self) -> Result<()> {
        if self.schema_version != FEASIBILITY_SCHEMA_VERSION {
            return Err(invalid(format!(
                "feasibility schema {} is not one this build reads ({FEASIBILITY_SCHEMA_VERSION})",
                self.schema_version
            )));
        }
        if self.project_key.is_empty() {
            return Err(invalid("the feasibility record names its project"));
        }
        check_text("reason", &self.reason)?;
        check_text("decider", &self.decided_by)?;
        for summary in [&self.baseline, &self.learned].into_iter().flatten() {
            if summary.measured != summary.reason.is_none() {
                return Err(invalid(
                    "a summary is measured exactly when it has no not-measured reason",
                ));
            }
        }
        if let Some(baseline) = &self.baseline {
            if baseline.system != SYSTEM_RETRIEVAL_BASELINE {
                return Err(invalid("the baseline summary names another system"));
            }
        }
        if let Some(learned) = &self.learned {
            if learned.system != SYSTEM_LEARNED {
                return Err(invalid("the learned summary names another system"));
            }
        }
        let learned_measured = self
            .learned
            .as_ref()
            .is_some_and(|learned| learned.measured);
        let baseline_measured = self
            .baseline
            .as_ref()
            .is_some_and(|baseline| baseline.measured);
        match self.state {
            FeasibilityState::NotMeasured if learned_measured => Err(invalid(
                "a measured learned side cannot be recorded as not_measured",
            )),
            FeasibilityState::NotMeasured => Ok(()),
            _ if !learned_measured => Err(invalid(format!(
                "feasibility {} needs a measured learned-side result; none exists in P08 (OD-26)",
                self.state
            ))),
            _ if !baseline_measured => Err(invalid(format!(
                "feasibility {} needs a measured baseline to compare with",
                self.state
            ))),
            _ => {
                let same = self.learned.as_ref().map(|summary| &summary.eval_id)
                    == self.baseline.as_ref().map(|summary| &summary.eval_id);
                if same {
                    Ok(())
                } else {
                    Err(invalid(
                        "the learned side and the baseline must come from the same evaluation",
                    ))
                }
            }
        }
    }
}

/// Write `record` as `evaluations_dir/feasibility.json` after
/// [`FeasibilityRecord::verify`], atomically, replacing the previous
/// record. Returns the path.
pub fn record_feasibility(evaluations_dir: &Path, record: &FeasibilityRecord) -> Result<PathBuf> {
    record.verify()?;
    write_json_atomic(evaluations_dir, FEASIBILITY_FILE, record)
}

/// Read and verify the record; `None` when none was recorded.
pub fn read_feasibility(evaluations_dir: &Path) -> Result<Option<FeasibilityRecord>> {
    let Some(bytes) = read_document(&evaluations_dir.join(FEASIBILITY_FILE))? else {
        return Ok(None);
    };
    let record: FeasibilityRecord = serde_json::from_slice(&bytes)
        .map_err(|_| invalid("the feasibility record is malformed"))?;
    record.verify()?;
    Ok(Some(record))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evaluation::contract::tests::{hardware, set};
    use crate::evaluation::contract::{SystemStatus, LEARNED_NOT_MEASURED_REASON};
    use crate::evaluation::metrics::{compute_retrieval_metrics, BootstrapConfig, RankingOutcome};

    fn measured(system: &str) -> SystemResult {
        let ranking = [RankingOutcome {
            first_relevant_rank: Some(1),
            evidence_with_source: 1,
            evidence_covered: 1,
        }];
        SystemResult {
            system: system.into(),
            status: SystemStatus::Measured,
            metrics: Some(compute_retrieval_metrics(
                &ranking,
                &[],
                BootstrapConfig::default(),
            )),
            counts: None,
            latency: None,
            config: Default::default(),
        }
    }

    fn evaluation(learned: SystemResult) -> EvaluationReport {
        EvaluationReport::new(
            &set(),
            vec![measured(SYSTEM_RETRIEVAL_BASELINE), learned],
            hardware(),
            Vec::new(),
            0,
        )
        .expect("evaluation")
    }

    #[test]
    fn p08_records_not_measured_with_the_baseline() {
        let report = evaluation(SystemResult::learned_not_measured());
        let record =
            FeasibilityRecord::not_measured("project-key", hardware(), Some(&report), 1_000)
                .expect("record");
        assert_eq!(record.state, FeasibilityState::NotMeasured);
        assert_eq!(record.reason, NOT_MEASURED_REASON);
        assert_eq!(record.decided_by, "OD-26");
        let baseline = record.baseline.as_ref().expect("baseline");
        assert!(baseline.measured);
        assert_eq!(baseline.eval_id, report.eval_id);
        assert_eq!(baseline.mrr, Some(1.0));
        let learned = record.learned.as_ref().expect("learned");
        assert!(!learned.measured);
        assert_eq!(learned.reason.as_deref(), Some(LEARNED_NOT_MEASURED_REASON));

        let without = FeasibilityRecord::not_measured("project-key", hardware(), None, 1_000)
            .expect("without");
        assert!(without.baseline.is_none());
        assert!(
            FeasibilityRecord::not_measured("other", hardware(), Some(&report), 0).is_err(),
            "another project's evaluation"
        );
    }

    #[test]
    fn positive_needs_a_measured_learned_result() {
        let report = evaluation(SystemResult::learned_not_measured());
        for state in [
            FeasibilityState::Positive,
            FeasibilityState::Negative,
            FeasibilityState::Inconclusive,
        ] {
            let refused = FeasibilityRecord::decided(
                "project-key",
                state,
                "looks good",
                "owner",
                hardware(),
                &report,
                0,
            );
            assert_eq!(refused.unwrap_err().code(), "invalid", "{state}");
        }
        assert!(FeasibilityRecord::decided(
            "project-key",
            FeasibilityState::NotMeasured,
            "x",
            "owner",
            hardware(),
            &report,
            0,
        )
        .is_err());

        // A hand-built positive record is refused on write and on read.
        let mut forged =
            FeasibilityRecord::not_measured("project-key", hardware(), Some(&report), 0)
                .expect("record");
        forged.state = FeasibilityState::Positive;
        assert_eq!(forged.verify().unwrap_err().code(), "invalid");
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(record_feasibility(dir.path(), &forged).is_err());
        std::fs::write(
            dir.path().join(FEASIBILITY_FILE),
            serde_json::to_vec(&forged).expect("json"),
        )
        .expect("write");
        assert_eq!(read_feasibility(dir.path()).unwrap_err().code(), "invalid");
        // A forged "measured" learned summary without its baseline fails too.
        forged.learned.as_mut().unwrap().measured = true;
        forged.learned.as_mut().unwrap().reason = None;
        forged.baseline = None;
        assert!(forged.verify().is_err());
    }

    #[test]
    fn a_measured_learned_side_can_decide() {
        // Not reachable in P08: nothing measures the learned side. This
        // checks that the rule is the measurement, not the state name.
        let report = evaluation(measured(SYSTEM_LEARNED));
        let record = FeasibilityRecord::decided(
            "project-key",
            FeasibilityState::Inconclusive,
            "the interval overlaps the baseline",
            "owner",
            hardware(),
            &report,
            0,
        )
        .expect("decided");
        assert_eq!(record.state, FeasibilityState::Inconclusive);
        assert!(
            FeasibilityRecord::not_measured("project-key", hardware(), Some(&report), 0).is_err(),
            "a measured learned side is never recorded as not measured"
        );
    }

    #[test]
    fn the_record_round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let evaluations = dir.path().join("evaluations");
        assert_eq!(read_feasibility(&evaluations).expect("none"), None);
        let report = evaluation(SystemResult::learned_not_measured());
        let record = FeasibilityRecord::not_measured("project-key", hardware(), Some(&report), 5)
            .expect("record");
        let path = record_feasibility(&evaluations, &record).expect("write");
        assert_eq!(path, evaluations.join(FEASIBILITY_FILE));
        assert_eq!(read_feasibility(&evaluations).expect("read"), Some(record));
        let text = std::fs::read_to_string(&path).expect("text");
        assert!(text.contains("\"not_measured\""));
    }
}
