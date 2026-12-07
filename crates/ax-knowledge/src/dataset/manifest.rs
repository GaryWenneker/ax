//! The immutable dataset manifest (P07 decision 7, §5.2, §6.3).
//!
//! A finished dataset is a directory
//! `<learned-memory root>/<project>/datasets/<dataset_version>/` holding
//! `manifest.json` and one `<partition>/items.jsonl` per non-empty
//! partition (one reflection per line).
//!
//! - **Version.** `dataset_version = "ds_" + 32 hex digits` of a
//!   length-prefixed blake3 over the manifest JSON with `dataset_version`
//!   empty and `created_at` zeroed ([`compute_dataset_version`]). The
//!   creation time is left out so that unchanged inputs give the same
//!   version (decision 8: an idempotent build reports `unchanged`); it is
//!   still recorded in the manifest. Every item's content hash is in the
//!   hashed body, so the version pins every item's content.
//! - **Stable bytes.** Fields serialise in declaration order, maps are
//!   `BTreeMap`s, and items are sorted by reflection id, so the same inputs
//!   give the same bytes.
//! - **Atomic, write-once.** [`write_dataset`] writes everything into a
//!   temporary directory beside the target and renames it into place in
//!   one step. An existing dataset directory is never overwritten.
//! - **Verified reads.** [`read_manifest`] recomputes the version hash and
//!   refuses a manifest that does not match it, names another version, or
//!   claims it may be transferred. [`read_items`] checks every line against
//!   the manifest.
//! - **Revocation.** [`delete_items`] deletes the items files and keeps the
//!   manifest, which holds ids, hashes and lineage but no question or answer
//!   text (the §5.3 deletion contract).
//! - `may_transfer` is always false: datasets are never in git, never
//!   replicated and never transferred (T2).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::canonical::ID_HEX_LEN;
use crate::config::DatasetLimits;
use crate::error::{KnowledgeError, Result};
use crate::model::{AccessScope, Classification};
use crate::reflection::model::{
    absorb, intersect_access, Partition, Reflection, ReflectionCategory, REFLECTION_SCHEMA_VERSION,
};
use crate::reflection::store::make_private_dir;

/// Version of the manifest document.
pub const MANIFEST_SCHEMA_VERSION: u32 = 1;
/// Prefix of a dataset version.
pub const DATASET_VERSION_PREFIX: &str = "ds_";
/// File name of the manifest inside a dataset directory.
pub const MANIFEST_FILE: &str = "manifest.json";
/// File name of a partition's items inside `<dataset>/<partition>/`.
pub const ITEMS_FILE: &str = "items.jsonl";
/// Prefix of the temporary directory a dataset is written into.
const TEMP_PREFIX: &str = ".tmp-";

/// The build configuration recorded in a manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetConfiguration {
    pub train_percent: u64,
    pub validation_percent: u64,
    pub test_percent: u64,
    pub held_out_percent: u64,
    pub max_reflections_per_build: u64,
}

impl From<&DatasetLimits> for DatasetConfiguration {
    fn from(limits: &DatasetLimits) -> Self {
        Self {
            train_percent: limits.train_percent,
            validation_percent: limits.validation_percent,
            test_percent: limits.test_percent,
            held_out_percent: limits.held_out_percent,
            max_reflections_per_build: limits.max_reflections_per_build,
        }
    }
}

/// One evidence record of an item, at the content hash it had.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ManifestEvidence {
    pub knowledge_id: String,
    pub content_hash: String,
}

/// One item of a dataset: no question or answer text, only identity,
/// placement and lineage.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestItem {
    pub reflection_id: String,
    pub content_hash: String,
    pub partition: Partition,
    pub category: ReflectionCategory,
    pub group_id: Option<String>,
    pub classification: Classification,
    /// Sorted by knowledge id.
    pub evidence: Vec<ManifestEvidence>,
    /// Sorted.
    pub source_revisions: Vec<String>,
}

/// What the build supplies; the rest of the manifest is derived from the
/// items by [`build_manifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestHeader {
    pub project_key: String,
    pub created_at_ms: i64,
    pub seed: u64,
    /// The generator seed of the held-out evaluation set.
    pub held_out_seed: u64,
    pub configuration: DatasetConfiguration,
    /// The knowledge store schema version the evidence was read from.
    pub knowledge_schema_version: u32,
    /// The last knowledge event seq the build saw.
    pub knowledge_event_seq: i64,
    /// Every input that was not deterministic; empty when the build is
    /// reproducible bit for bit.
    pub nondeterminism: Vec<String>,
}

/// The immutable manifest of one dataset (decision 7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetManifest {
    pub schema_version: u32,
    /// See [`compute_dataset_version`].
    pub dataset_version: String,
    pub project_key: String,
    /// Recorded, but not part of the version hash.
    #[serde(rename = "created_at", with = "iso_ms")]
    pub created_at_ms: i64,
    /// Every generator revision that made an item, sorted.
    pub generator_revisions: Vec<String>,
    #[serde(with = "crate::reflection::model::seed_text")]
    pub seed: u64,
    #[serde(with = "crate::reflection::model::seed_text")]
    pub held_out_seed: u64,
    pub configuration: DatasetConfiguration,
    pub knowledge_schema_version: u32,
    pub reflection_schema_version: u32,
    pub knowledge_event_seq: i64,
    pub item_count: u64,
    /// `{category: {partition: n}}`.
    pub counts: BTreeMap<String, BTreeMap<String, u64>>,
    /// The maximum classification over the items.
    pub max_classification: Classification,
    /// The intersection of the items' access scopes.
    pub access: AccessScope,
    /// Sorted. Empty when every input was deterministic.
    pub nondeterminism: Vec<String>,
    /// Always false.
    pub may_transfer: bool,
    /// Sorted by reflection id.
    pub items: Vec<ManifestItem>,
}

/// Whether `text` has the form of a dataset version (`ds_` + 32 lowercase
/// hex digits). Callers check this before using a version in a path.
pub fn is_dataset_version(text: &str) -> bool {
    text.strip_prefix(DATASET_VERSION_PREFIX)
        .is_some_and(|hex| {
            hex.len() == ID_HEX_LEN
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

/// The version of `manifest`: `ds_` + 32 hex digits of blake3 over its JSON
/// with `dataset_version` empty and `created_at` zeroed.
pub fn compute_dataset_version(manifest: &DatasetManifest) -> String {
    let mut body = manifest.clone();
    body.dataset_version = String::new();
    body.created_at_ms = 0;
    // Serialising this plain struct cannot fail; the fallback still hashes
    // a stable string.
    let bytes = serde_json::to_vec(&body)
        .unwrap_or_else(|error| format!("unserialisable:{error}").into_bytes());
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-dataset/version/v1");
    absorb(&mut hasher, &bytes);
    let hex = hasher.finalize().to_hex();
    format!("{DATASET_VERSION_PREFIX}{}", &hex.as_str()[..ID_HEX_LEN])
}

fn invalid(message: String) -> KnowledgeError {
    KnowledgeError::Invalid(message)
}

/// The sealed manifest of a dataset holding `items` (by partition). Pure.
/// Refused (`invalid`) when there are no items, an item is not a valid
/// reflection of this project with its text (or fails
/// [`Reflection::check`]), or a reflection appears twice.
pub fn build_manifest(
    header: &ManifestHeader,
    items: &BTreeMap<Partition, Vec<Reflection>>,
) -> Result<DatasetManifest> {
    let mut seen = BTreeSet::new();
    let mut entries = Vec::new();
    let mut counts: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    let mut revisions = BTreeSet::new();
    let mut max_classification: Option<Classification> = None;
    let mut scopes = Vec::new();
    for (partition, list) in items {
        for reflection in list {
            reflection.check()?;
            if !reflection.is_dataset_candidate() {
                return Err(invalid(format!(
                    "reflection {} is not valid and may not enter a dataset",
                    reflection.reflection_id
                )));
            }
            if reflection.project_id != header.project_key {
                return Err(invalid(format!(
                    "reflection {} belongs to another project",
                    reflection.reflection_id
                )));
            }
            if !seen.insert(reflection.reflection_id.clone()) {
                return Err(invalid(format!(
                    "reflection {} is listed twice",
                    reflection.reflection_id
                )));
            }
            let mut source_revisions = reflection.source_revisions.clone();
            source_revisions.sort();
            source_revisions.dedup();
            let mut evidence: Vec<ManifestEvidence> = reflection
                .evidence_ids
                .iter()
                .zip(reflection.evidence_content_hashes.iter())
                .map(|(knowledge_id, content_hash)| ManifestEvidence {
                    knowledge_id: knowledge_id.clone(),
                    content_hash: content_hash.clone(),
                })
                .collect();
            evidence.sort();
            evidence.dedup();
            entries.push(ManifestItem {
                reflection_id: reflection.reflection_id.clone(),
                content_hash: reflection.content_hash.clone(),
                partition: *partition,
                category: reflection.category,
                group_id: reflection.group_id.clone(),
                classification: reflection.classification,
                evidence,
                source_revisions,
            });
            *counts
                .entry(reflection.category.as_str().to_string())
                .or_default()
                .entry(partition.as_str().to_string())
                .or_insert(0) += 1;
            revisions.insert(reflection.generator_revision.clone());
            max_classification = max_classification.max(Some(reflection.classification));
            scopes.push(reflection.access.clone());
        }
    }
    let Some(max_classification) = max_classification else {
        return Err(invalid("a dataset needs at least one item".into()));
    };
    entries.sort_by(|a, b| a.reflection_id.cmp(&b.reflection_id));
    let mut nondeterminism = header.nondeterminism.clone();
    nondeterminism.sort();
    nondeterminism.dedup();
    let mut manifest = DatasetManifest {
        schema_version: MANIFEST_SCHEMA_VERSION,
        dataset_version: String::new(),
        project_key: header.project_key.clone(),
        created_at_ms: header.created_at_ms,
        generator_revisions: revisions.into_iter().collect(),
        seed: header.seed,
        held_out_seed: header.held_out_seed,
        configuration: header.configuration,
        knowledge_schema_version: header.knowledge_schema_version,
        reflection_schema_version: REFLECTION_SCHEMA_VERSION,
        knowledge_event_seq: header.knowledge_event_seq,
        item_count: entries.len() as u64,
        counts,
        max_classification,
        access: intersect_access(&header.project_key, scopes.iter()),
        nondeterminism,
        may_transfer: false,
        items: entries,
    };
    manifest.dataset_version = compute_dataset_version(&manifest);
    Ok(manifest)
}

/// Check a manifest on its own: known schema, a well-formed version that
/// matches the hash, a consistent item count, and `may_transfer` false.
pub fn verify_manifest(manifest: &DatasetManifest) -> Result<()> {
    if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
        return Err(invalid(format!(
            "dataset manifest schema {} is not one this build reads ({MANIFEST_SCHEMA_VERSION})",
            manifest.schema_version
        )));
    }
    if !is_dataset_version(&manifest.dataset_version) {
        return Err(invalid("malformed dataset version".into()));
    }
    if compute_dataset_version(manifest) != manifest.dataset_version {
        return Err(invalid(format!(
            "the manifest of {} does not match its version hash",
            manifest.dataset_version
        )));
    }
    if manifest.item_count != manifest.items.len() as u64 {
        return Err(invalid(format!(
            "the manifest of {} miscounts its items",
            manifest.dataset_version
        )));
    }
    if manifest.may_transfer {
        return Err(KnowledgeError::Prohibited(format!(
            "the manifest of {} claims it may be transferred; datasets never leave the machine",
            manifest.dataset_version
        )));
    }
    Ok(())
}

/// Whether a finished dataset `dataset_version` exists in `datasets_dir`.
pub fn dataset_exists(datasets_dir: &Path, dataset_version: &str) -> bool {
    is_dataset_version(dataset_version)
        && datasets_dir
            .join(dataset_version)
            .join(MANIFEST_FILE)
            .is_file()
}

fn already_exists(dataset_version: &str) -> KnowledgeError {
    invalid(format!(
        "dataset {dataset_version} already exists; a finished manifest is never rewritten"
    ))
}

/// Write the dataset of `manifest` with `items` (by partition) into
/// `datasets_dir/<dataset_version>/`, atomically: everything goes to a
/// temporary directory beside it, which is renamed into place. Refused
/// (`invalid`) when the manifest fails [`verify_manifest`], the items do not
/// match it exactly, or the dataset already exists. Each items line carries
/// `dataset_version`. Returns the dataset directory.
pub fn write_dataset(
    datasets_dir: &Path,
    manifest: &DatasetManifest,
    items: &BTreeMap<Partition, Vec<Reflection>>,
) -> Result<PathBuf> {
    verify_manifest(manifest)?;
    let version = manifest.dataset_version.as_str();
    let expected: BTreeMap<&str, &ManifestItem> = manifest
        .items
        .iter()
        .map(|item| (item.reflection_id.as_str(), item))
        .collect();
    let mut seen = BTreeSet::new();
    let mut files: BTreeMap<Partition, Vec<u8>> = BTreeMap::new();
    for (partition, list) in items {
        let mut sorted: Vec<&Reflection> = list.iter().collect();
        sorted.sort_by(|a, b| a.reflection_id.cmp(&b.reflection_id));
        for reflection in sorted {
            reflection.check()?;
            let matches = expected
                .get(reflection.reflection_id.as_str())
                .is_some_and(|item| {
                    item.partition == *partition && item.content_hash == reflection.content_hash
                });
            if !matches || !seen.insert(reflection.reflection_id.as_str()) {
                return Err(invalid(format!(
                    "reflection {} does not match the manifest of {version}",
                    reflection.reflection_id
                )));
            }
            let mut line = reflection.clone();
            line.dataset_version = Some(version.to_string());
            let buffer = files.entry(*partition).or_default();
            serde_json::to_writer(&mut *buffer, &line)?;
            buffer.push(b'\n');
        }
    }
    if seen.len() != manifest.items.len() {
        return Err(invalid(format!(
            "the items do not cover the manifest of {version}"
        )));
    }

    make_private_dir(datasets_dir)?;
    let final_dir = datasets_dir.join(version);
    if final_dir.exists() {
        return Err(already_exists(version));
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let temp = datasets_dir.join(format!(
        "{TEMP_PREFIX}{version}-{}-{nanos}",
        std::process::id()
    ));
    let written = (|| -> Result<()> {
        make_private_dir(&temp)?;
        for (partition, bytes) in &files {
            let dir = temp.join(partition.as_str());
            make_private_dir(&dir)?;
            write_private_file(&dir.join(ITEMS_FILE), bytes)?;
            sync_dir(&dir);
        }
        let mut text = serde_json::to_vec_pretty(manifest)?;
        text.push(b'\n');
        write_private_file(&temp.join(MANIFEST_FILE), &text)?;
        sync_dir(&temp);
        Ok(())
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_dir_all(&temp);
        return Err(error);
    }
    // Renaming a directory onto an existing non-empty one fails, so a
    // dataset written concurrently is never replaced.
    if let Err(error) = std::fs::rename(&temp, &final_dir) {
        let _ = std::fs::remove_dir_all(&temp);
        if final_dir.exists() {
            return Err(already_exists(version));
        }
        return Err(error.into());
    }
    sync_dir(datasets_dir);
    Ok(final_dir)
}

/// Read and verify the manifest of `dataset_version` ([`verify_manifest`],
/// and the version it names must be the directory's). `not_found` when
/// there is none.
pub fn read_manifest(datasets_dir: &Path, dataset_version: &str) -> Result<DatasetManifest> {
    if !is_dataset_version(dataset_version) {
        return Err(invalid("not a dataset version".into()));
    }
    let path = datasets_dir.join(dataset_version).join(MANIFEST_FILE);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(KnowledgeError::NotFound(format!(
                "no dataset {dataset_version}"
            )));
        }
        Err(error) => return Err(error.into()),
    };
    let manifest: DatasetManifest = serde_json::from_slice(&bytes)
        .map_err(|_| invalid(format!("the manifest of {dataset_version} is malformed")))?;
    if manifest.dataset_version != dataset_version {
        return Err(invalid(format!(
            "the manifest in {dataset_version} names another version"
        )));
    }
    verify_manifest(&manifest)?;
    Ok(manifest)
}

/// The items of a verified manifest, by partition, each line checked:
/// a well-formed reflection ([`Reflection::check`]) of this dataset, in
/// the partition and with the content hash the manifest lists, every
/// manifest item exactly once. `not_found` when the items were deleted
/// (a revoked dataset).
pub fn read_items(
    datasets_dir: &Path,
    manifest: &DatasetManifest,
) -> Result<BTreeMap<Partition, Vec<Reflection>>> {
    verify_manifest(manifest)?;
    let version = manifest.dataset_version.as_str();
    let dir = datasets_dir.join(version);
    let expected: BTreeMap<&str, &ManifestItem> = manifest
        .items
        .iter()
        .map(|item| (item.reflection_id.as_str(), item))
        .collect();
    let partitions: BTreeSet<Partition> =
        manifest.items.iter().map(|item| item.partition).collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut out: BTreeMap<Partition, Vec<Reflection>> = BTreeMap::new();
    for partition in partitions {
        let path = dir.join(partition.as_str()).join(ITEMS_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(KnowledgeError::NotFound(format!(
                    "the items of dataset {version} are deleted"
                )));
            }
            Err(error) => return Err(error.into()),
        };
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let reflection: Reflection = serde_json::from_str(line)
                .map_err(|_| invalid(format!("an item of {version} is malformed")))?;
            reflection.check()?;
            let matches = expected
                .get(reflection.reflection_id.as_str())
                .is_some_and(|item| {
                    item.partition == partition && item.content_hash == reflection.content_hash
                });
            if !matches
                || reflection.dataset_version.as_deref() != Some(version)
                || !seen.insert(reflection.reflection_id.clone())
            {
                return Err(invalid(format!(
                    "item {} does not match the manifest of {version}",
                    reflection.reflection_id
                )));
            }
            out.entry(partition).or_default().push(reflection);
        }
    }
    if seen.len() != manifest.items.len() {
        return Err(invalid(format!(
            "the items of {version} do not cover its manifest"
        )));
    }
    Ok(out)
}

/// Delete the items files of `dataset_version` and keep its manifest (a
/// revoked dataset). Returns how many partition directories were removed;
/// 0 when they were already gone. `not_found` when there is no manifest.
pub fn delete_items(datasets_dir: &Path, dataset_version: &str) -> Result<u64> {
    if !is_dataset_version(dataset_version) {
        return Err(invalid("not a dataset version".into()));
    }
    let dir = datasets_dir.join(dataset_version);
    if !dir.join(MANIFEST_FILE).is_file() {
        return Err(KnowledgeError::NotFound(format!(
            "no dataset {dataset_version}"
        )));
    }
    let mut removed = 0;
    for partition in Partition::ALL {
        let partition_dir = dir.join(partition.as_str());
        if partition_dir.is_dir() {
            std::fs::remove_dir_all(&partition_dir)?;
            removed += 1;
        }
    }
    sync_dir(&dir);
    Ok(removed)
}

/// The versions of every finished dataset in `datasets_dir`, sorted.
/// Empty when the directory does not exist.
pub fn list_dataset_versions(datasets_dir: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(datasets_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut out = Vec::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if dataset_exists(datasets_dir, &name) {
            out.push(name);
        }
    }
    out.sort();
    Ok(out)
}

/// Remove temporary directories an interrupted write left in
/// `datasets_dir`. Call only while holding the project's build lock.
/// Returns how many were removed.
pub fn remove_temp_dirs(datasets_dir: &Path) -> Result<u64> {
    let entries = match std::fs::read_dir(datasets_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    let mut removed = 0;
    for entry in entries {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(TEMP_PREFIX)
            && entry.file_type()?.is_dir()
        {
            std::fs::remove_dir_all(entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Remove every finished dataset directory in `datasets_dir` whose version
/// is not in `recorded` (P07-R06-F04). [`write_dataset`] renames the
/// directory into place before the build's transaction commits, so a crash
/// or a failed commit between the two leaves a complete directory that no
/// `dataset_state` row lists: it would never be listed, revoked or swept,
/// and its items could outlive the deletion of their evidence. Only
/// directories named like a dataset version are touched (temporary
/// directories are [`remove_temp_dirs`]'s). Call only while holding the
/// project's build lock, with `recorded` read under it: a running build's
/// directory has no row until it commits. Returns how many were removed.
pub fn remove_orphan_dirs(datasets_dir: &Path, recorded: &BTreeSet<String>) -> Result<u64> {
    let entries = match std::fs::read_dir(datasets_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error.into()),
    };
    let mut removed = 0;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_dataset_version(&name) && !recorded.contains(&name) && entry.file_type()?.is_dir() {
            std::fs::remove_dir_all(entry.path())?;
            removed += 1;
        }
    }
    if removed > 0 {
        sync_dir(datasets_dir);
    }
    Ok(removed)
}

/// Create `path` (which must not exist) with `bytes`, 0600 on Unix, and
/// flush it to disk.
fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

/// Flush a directory's entries to disk where the platform allows it. Best
/// effort: the data files themselves are already synced.
fn sync_dir(path: &Path) {
    #[cfg(unix)]
    {
        if let Ok(dir) = std::fs::File::open(path) {
            let _ = dir.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

mod iso_ms {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(ms: &i64, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&crate::model::iso_from_ms(*ms))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
        let text = String::deserialize(deserializer)?;
        crate::model::ms_from_iso(&text)
            .ok_or_else(|| serde::de::Error::custom("expected an RFC 3339 timestamp"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflection::model::tests::{sample, KEY};
    use crate::reflection::model::{ReflectionInvalidationReason, ReflectionStatus};

    fn header(created_at_ms: i64, seed: u64) -> ManifestHeader {
        ManifestHeader {
            project_key: KEY.into(),
            created_at_ms,
            seed,
            held_out_seed: seed.wrapping_add(1),
            configuration: DatasetConfiguration::from(&DatasetLimits::default()),
            knowledge_schema_version: 2,
            knowledge_event_seq: 40,
            nondeterminism: Vec::new(),
        }
    }

    fn items() -> BTreeMap<Partition, Vec<Reflection>> {
        let mut items = BTreeMap::new();
        items.insert(Partition::Train, vec![sample("b?"), sample("a?")]);
        items.insert(Partition::Test, vec![sample("c?")]);
        items
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("read dir")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_version_is_a_hash_of_the_body() {
        let one = build_manifest(&header(1, 7), &items()).expect("manifest");
        assert!(is_dataset_version(&one.dataset_version));
        assert_eq!(compute_dataset_version(&one), one.dataset_version);
        assert!(verify_manifest(&one).is_ok());
        // The creation time is recorded but not hashed.
        let later = build_manifest(&header(99, 7), &items()).expect("manifest");
        assert_eq!(later.dataset_version, one.dataset_version);
        assert_eq!(later.created_at_ms, 99);
        // Any input change is a new version.
        let reseeded = build_manifest(&header(1, 8), &items()).expect("manifest");
        assert_ne!(reseeded.dataset_version, one.dataset_version);
        let mut moved = items();
        let item = moved.get_mut(&Partition::Test).expect("test").remove(0);
        moved.entry(Partition::Validation).or_default().push(item);
        let moved = build_manifest(&header(1, 7), &moved).expect("manifest");
        assert_ne!(moved.dataset_version, one.dataset_version);

        assert_eq!(one.item_count, 3);
        assert_eq!(one.counts["multi_hop"]["train"], 2);
        assert_eq!(one.counts["multi_hop"]["test"], 1);
        assert_eq!(one.max_classification, Classification::Internal);
        assert_eq!(one.access, AccessScope::project(KEY));
        assert!(!one.may_transfer);
        assert!(one.nondeterminism.is_empty());
        let ids: Vec<&str> = one.items.iter().map(|i| i.reflection_id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted);
        assert_eq!(one.items[0].evidence.len(), 2);

        let value = serde_json::to_value(&one).expect("json");
        assert_eq!(value["seed"], "7");
        assert!(value["may_transfer"] == false);
    }

    #[test]
    fn refuses_unusable_items() {
        assert!(build_manifest(&header(1, 7), &BTreeMap::new()).is_err());
        let mut gone = sample("a?");
        gone.invalidate(ReflectionInvalidationReason::EvidenceStale);
        let mut bad = BTreeMap::new();
        bad.insert(Partition::Train, vec![gone]);
        assert!(build_manifest(&header(1, 7), &bad).is_err());
        let mut rejected = sample("a?");
        rejected.reject("unsupported");
        assert_eq!(rejected.status, ReflectionStatus::Rejected);
        bad.insert(Partition::Train, vec![rejected]);
        assert!(build_manifest(&header(1, 7), &bad).is_err());
        let mut twice = BTreeMap::new();
        twice.insert(Partition::Train, vec![sample("a?")]);
        twice.insert(Partition::Test, vec![sample("a?")]);
        assert_eq!(
            build_manifest(&header(1, 7), &twice)
                .expect_err("twice")
                .code(),
            "invalid"
        );
    }

    #[test]
    fn write_and_read_round_trip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let datasets = dir.path().join("datasets");
        let manifest = build_manifest(&header(1, 7), &items()).expect("manifest");
        let written = write_dataset(&datasets, &manifest, &items()).expect("write");
        assert_eq!(written, datasets.join(&manifest.dataset_version));
        assert!(dataset_exists(&datasets, &manifest.dataset_version));
        assert_eq!(
            list_dataset_versions(&datasets).expect("list"),
            vec![manifest.dataset_version.clone()]
        );
        // No temporary directory is left behind.
        assert_eq!(entries(&datasets), vec![manifest.dataset_version.clone()]);
        assert_eq!(
            entries(&written),
            vec!["manifest.json".to_string(), "test".into(), "train".into()]
        );

        let back = read_manifest(&datasets, &manifest.dataset_version).expect("read");
        assert_eq!(back, manifest);
        let read = read_items(&datasets, &back).expect("items");
        assert_eq!(read[&Partition::Train].len(), 2);
        assert_eq!(read[&Partition::Test].len(), 1);
        for reflection in read.values().flatten() {
            assert_eq!(
                reflection.dataset_version.as_deref(),
                Some(manifest.dataset_version.as_str())
            );
        }
        let original = items();
        assert_eq!(
            read[&Partition::Test][0].content_hash,
            original[&Partition::Test][0].content_hash
        );
    }

    #[test]
    fn a_finished_dataset_is_never_rewritten() {
        let dir = tempfile::tempdir().expect("tempdir");
        let datasets = dir.path().join("datasets");
        let manifest = build_manifest(&header(1, 7), &items()).expect("manifest");
        write_dataset(&datasets, &manifest, &items()).expect("write");
        let before = std::fs::read(datasets.join(&manifest.dataset_version).join(MANIFEST_FILE))
            .expect("manifest bytes");
        let again = build_manifest(&header(2, 7), &items()).expect("manifest");
        assert_eq!(again.dataset_version, manifest.dataset_version);
        assert_eq!(
            write_dataset(&datasets, &again, &items())
                .expect_err("exists")
                .code(),
            "invalid"
        );
        let after = std::fs::read(datasets.join(&manifest.dataset_version).join(MANIFEST_FILE))
            .expect("manifest bytes");
        assert_eq!(before, after);
        assert_eq!(entries(&datasets), vec![manifest.dataset_version.clone()]);

        // Items that do not match the manifest are refused before anything
        // is written.
        let other = dir.path().join("other");
        let mut fewer = items();
        fewer.remove(&Partition::Test);
        assert!(write_dataset(&other, &manifest, &fewer).is_err());
        assert!(!other.exists());
    }

    #[test]
    fn tampering_is_detected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let datasets = dir.path().join("datasets");
        let manifest = build_manifest(&header(1, 7), &items()).expect("manifest");
        write_dataset(&datasets, &manifest, &items()).expect("write");
        let path = datasets.join(&manifest.dataset_version).join(MANIFEST_FILE);

        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
        value["knowledge_event_seq"] = serde_json::json!(41);
        std::fs::write(&path, serde_json::to_vec(&value).expect("json")).expect("write");
        assert_eq!(
            read_manifest(&datasets, &manifest.dataset_version)
                .expect_err("tampered")
                .code(),
            "invalid"
        );

        // A manifest claiming it may be transferred is refused even with a
        // matching hash.
        let mut transfer = manifest.clone();
        transfer.may_transfer = true;
        transfer.dataset_version = compute_dataset_version(&transfer);
        assert_eq!(
            verify_manifest(&transfer).expect_err("transfer").code(),
            "prohibited"
        );

        // An edited item line is refused.
        std::fs::write(&path, serde_json::to_vec_pretty(&manifest).expect("json"))
            .expect("restore");
        let items_path = datasets
            .join(&manifest.dataset_version)
            .join("test")
            .join(ITEMS_FILE);
        let text = std::fs::read_to_string(&items_path).expect("items");
        std::fs::write(&items_path, text.replace("ax.db", "ax.sqlite")).expect("tamper");
        let back = read_manifest(&datasets, &manifest.dataset_version).expect("manifest");
        assert_eq!(
            read_items(&datasets, &back).expect_err("tampered").code(),
            "invalid"
        );

        // Versions that are not dataset versions never reach a path.
        for bad in ["../x", "ds_", "ds_ZZ", "manifest.json"] {
            assert_eq!(
                read_manifest(&datasets, bad).expect_err("bad").code(),
                "invalid"
            );
        }
        assert_eq!(
            read_manifest(&datasets, &format!("ds_{}", "0".repeat(32)))
                .expect_err("missing")
                .code(),
            "not_found"
        );
    }

    #[test]
    fn revocation_deletes_items_and_keeps_the_manifest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let datasets = dir.path().join("datasets");
        let manifest = build_manifest(&header(1, 7), &items()).expect("manifest");
        write_dataset(&datasets, &manifest, &items()).expect("write");
        assert_eq!(
            delete_items(&datasets, &manifest.dataset_version).expect("delete"),
            2
        );
        assert_eq!(
            delete_items(&datasets, &manifest.dataset_version).expect("again"),
            0
        );
        let kept = read_manifest(&datasets, &manifest.dataset_version).expect("kept");
        assert_eq!(kept, manifest);
        assert_eq!(
            entries(&datasets.join(&manifest.dataset_version)),
            vec!["manifest.json".to_string()]
        );
        assert_eq!(
            read_items(&datasets, &kept).expect_err("deleted").code(),
            "not_found"
        );
        // The kept manifest holds no question or answer text.
        let text =
            std::fs::read_to_string(datasets.join(&manifest.dataset_version).join(MANIFEST_FILE))
                .expect("manifest");
        assert!(!text.contains("ax.db"));
        assert!(!text.contains("a?"));
        assert_eq!(
            delete_items(&datasets, &format!("ds_{}", "1".repeat(32)))
                .expect_err("missing")
                .code(),
            "not_found"
        );
    }

    #[test]
    fn orphan_dataset_dirs_are_removed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let datasets = dir.path().join("datasets");
        let recorded_set = BTreeSet::new();
        assert_eq!(
            remove_orphan_dirs(&datasets, &recorded_set).expect("none"),
            0
        );
        let manifest = build_manifest(&header(1, 7), &items()).expect("manifest");
        write_dataset(&datasets, &manifest, &items()).expect("write");
        let other = build_manifest(&header(1, 8), &items()).expect("manifest");
        write_dataset(&datasets, &other, &items()).expect("write");
        std::fs::create_dir_all(datasets.join("keep")).expect("keep");
        let mut recorded_set = BTreeSet::new();
        recorded_set.insert(manifest.dataset_version.clone());
        assert_eq!(
            remove_orphan_dirs(&datasets, &recorded_set).expect("sweep"),
            1
        );
        let mut expected = vec![manifest.dataset_version.clone(), "keep".to_string()];
        expected.sort();
        assert_eq!(entries(&datasets), expected);
    }

    #[test]
    fn temp_dirs_are_removed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let datasets = dir.path().join("datasets");
        assert_eq!(remove_temp_dirs(&datasets).expect("none"), 0);
        std::fs::create_dir_all(datasets.join(".tmp-ds_x-1-2")).expect("temp");
        std::fs::create_dir_all(datasets.join("keep")).expect("keep");
        assert_eq!(remove_temp_dirs(&datasets).expect("remove"), 1);
        assert_eq!(entries(&datasets), vec!["keep".to_string()]);
        assert!(list_dataset_versions(&datasets).expect("list").is_empty());
    }
}
