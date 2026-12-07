//! Datasets of reflections (spec §5.2, P07 decisions 6 to 9).
//!
//! - [`manifest`]: the immutable dataset manifest, its version hash, and
//!   the atomic write, verified read and revocation of
//!   `<learned-memory root>/<project>/datasets/<dataset_version>/`
//!   (decision 7).
//! - [`partition`]: union-find leakage groups and the seeded held-out,
//!   train, validation and test assignment (decision 6).
//! - [`leakage`]: the leakage check over a finished split (decision 6).
//! - [`build`]: the dataset build under the project's build lock
//!   (decisions 6 to 8).
//! - [`regenerate`]: incremental regeneration from the knowledge event
//!   feed, reconciliation of every stored reflection against the current
//!   view, and revocation (decision 8).
//! - [`report`]: the quality report of a build (decision 9).
//!
//! Datasets are never in git, never replicated and never transferred
//! (`crate::transfer`, T2).

pub mod build;
pub mod leakage;
pub mod manifest;
pub mod partition;
pub mod regenerate;
pub mod report;

pub use crate::reflection::model::Partition;
pub use build::{
    build_dataset, default_held_out_seed, fixed_answer_forms, load_view, BuildOptions,
    BuildOutcome, BuildStatus, RowCounts, DEFAULT_SEED, HELD_OUT_SEED_DOMAIN,
};
pub use leakage::{
    check as check_leakage, DuplicateQuestion, GroupCrossing, GroupIdMismatch, LeakageReport,
};
pub use manifest::{
    build_manifest, compute_dataset_version, dataset_exists, delete_items, is_dataset_version,
    list_dataset_versions, read_items, read_manifest, remove_orphan_dirs, remove_temp_dirs,
    verify_manifest, write_dataset, DatasetConfiguration, DatasetManifest, ManifestEvidence,
    ManifestHeader, ManifestItem, DATASET_VERSION_PREFIX, ITEMS_FILE, MANIFEST_FILE,
    MANIFEST_SCHEMA_VERSION,
};
pub use partition::{
    assign_partition, group_id, group_ids, partition_reflections, PartitionOptions,
    GROUP_ID_PREFIX, HELD_OUT_DOMAIN, SPLIT_DOMAIN,
};
pub use regenerate::{
    apply_regeneration, delete_revoked_items, plan_regeneration, plan_with_view,
    purge_expired_reflections, regenerate, snapshot_view, EventFeed, RegenerationPlan,
    RegenerationReport,
};
pub use report::{quality_report, QualityReport, Ratio, ReportInputs, StepReport};
