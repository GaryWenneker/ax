//! Datasets of reflections (spec §5.2, P07 decisions 6 to 9).
//!
//! - [`manifest`]: the immutable dataset manifest, its version hash, and
//!   the atomic write, verified read and revocation of
//!   `<learned-memory root>/<project>/datasets/<dataset_version>/`
//!   (decision 7).
//!
//! Partitioning, the leakage check (P07-R03), the build, the quality report
//! and regeneration (P07-R04) build on these. Datasets are never in git,
//! never replicated and never transferred (`crate::transfer`, T2).

pub mod manifest;

pub use crate::reflection::model::Partition;
pub use manifest::{
    build_manifest, compute_dataset_version, dataset_exists, delete_items, is_dataset_version,
    list_dataset_versions, read_items, read_manifest, remove_temp_dirs, verify_manifest,
    write_dataset, DatasetConfiguration, DatasetManifest, ManifestEvidence, ManifestHeader,
    ManifestItem, DATASET_VERSION_PREFIX, ITEMS_FILE, MANIFEST_FILE, MANIFEST_SCHEMA_VERSION,
};
