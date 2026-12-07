//! Draft adapter packaging (P08.G, plan decision 7).
//!
//! On `done`, the runner (P08-R02) checksums the trainer's artifact and
//! writes `adapter.json` next to it ([`package_adapter`]). The manifest
//! records the adapter id, project, job, base model id and exact revision,
//! method, runtime name and version, protocol version, dataset version and
//! manifest hash, hyperparameters, seed, metrics, the artifact checksum and
//! size, compatibility facts, `created_at`, nondeterminism notes, and
//! `state = "draft"`.
//!
//! - **Draft only.** [`AdapterState`] has one value, `draft`; a manifest
//!   with any other state does not parse. Nothing reads a manifest for
//!   inference and there is no activation path (P09 owns the registry).
//! - **Id.** `adapter_id = "adp_" + 32 hex digits` of a length-prefixed
//!   blake3 over the project, job, base model id and revision, method,
//!   dataset version and manifest hash, canonical hyperparameters, seed and
//!   artifact checksum. The creation time is not part of it.
//! - **Checksums** ([`checksum_path`]): a file is `blake3:` + the plain
//!   blake3 of its bytes (what `b3sum` prints); a directory is `blake3:` +
//!   a length-prefixed blake3 over every file's relative path (`/`
//!   separators), size and content hash, in sorted path order. Symlinks and
//!   special files are refused.
//! - **Atomic, write-once.** The manifest is written to a temporary file in
//!   the same directory, flushed, and renamed into place; an existing
//!   `adapter.json` is never replaced.
//! - **Verified reads.** [`read_adapter_manifest`] refuses unknown fields,
//!   another schema version, a recomputed id that differs, and an artifact
//!   whose checksum or size differs (tampering).
//! - **Formats** ([`ADAPTER_FORMATS`], P08-R06/SV-F03). The artifact format
//!   the trainer reports must be one of `safetensors`, `gguf` or `mlx`;
//!   any other format is refused, and the runner fails the job as
//!   `packaging_failed`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Result, TrainingError};
use crate::models::{BaseModelDescriptor, ModelFormat};
use crate::protocol::{Hyperparameters, TrainingMethod, PROTOCOL_VERSION};

/// Version of the adapter manifest document.
pub const ADAPTER_SCHEMA_VERSION: u32 = 1;
/// File name of the manifest, next to the artifact.
pub const ADAPTER_MANIFEST_FILE: &str = "adapter.json";
/// Prefix of an adapter id.
pub const ADAPTER_ID_PREFIX: &str = "adp_";
/// Hex digits of an adapter id after the prefix.
pub const ADAPTER_ID_HEX_LEN: usize = 32;
/// Most files in a directory artifact.
pub const MAX_ARTIFACT_FILES: usize = 100_000;
/// Prefix of a checksum.
pub const CHECKSUM_PREFIX: &str = "blake3:";
/// The adapter artifact formats ax packages. Anything else is refused.
pub const ADAPTER_FORMATS: &[&str] = &["safetensors", "gguf", "mlx"];

/// Whether `format` is one of [`ADAPTER_FORMATS`] (exact match).
pub fn is_allowed_adapter_format(format: &str) -> bool {
    ADAPTER_FORMATS.contains(&format)
}

string_enum! {
    /// The lifecycle state of a packaged adapter. P08 packages drafts only;
    /// the other §5.3 states belong to the P09 registry.
    pub enum AdapterState {
        Draft => "draft",
    }
}

fn invalid(message: impl Into<String>) -> TrainingError {
    TrainingError::Invalid(message.into())
}

fn absorb(hasher: &mut blake3::Hasher, field: &[u8]) {
    hasher.update(&(field.len() as u64).to_le_bytes());
    hasher.update(field);
}

/// A checksum and the size it covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checksum {
    /// `blake3:` + 64 hex digits.
    pub digest: String,
    pub size_bytes: u64,
}

fn file_hash(path: &Path) -> Result<(blake3::Hash, u64)> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let size = std::io::copy(&mut file, &mut hasher)?;
    Ok((hasher.finalize(), size))
}

/// The checksum of one regular file: `blake3:` + the blake3 of its bytes.
pub fn checksum_file(path: &Path) -> Result<Checksum> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() {
        return Err(invalid("not a regular file"));
    }
    let (hash, size_bytes) = file_hash(path)?;
    Ok(Checksum {
        digest: format!("{CHECKSUM_PREFIX}{}", hash.to_hex()),
        size_bytes,
    })
}

fn collect_files(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(invalid("an artifact may not contain symbolic links"));
        }
        if kind.is_dir() {
            collect_files(base, &path, out)?;
        } else if kind.is_file() {
            let relative = path
                .strip_prefix(base)
                .map_err(|_| invalid("artifact file outside its directory"))?;
            let mut parts = Vec::new();
            for component in relative.components() {
                let part = component
                    .as_os_str()
                    .to_str()
                    .ok_or_else(|| invalid("artifact file names must be UTF-8"))?;
                parts.push(part.to_string());
            }
            out.push((parts.join("/"), path));
            if out.len() > MAX_ARTIFACT_FILES {
                return Err(invalid(format!(
                    "an artifact may hold at most {MAX_ARTIFACT_FILES} files"
                )));
            }
        } else {
            return Err(invalid("an artifact may only hold files and directories"));
        }
    }
    Ok(())
}

/// The checksum of a directory tree: see the module documentation. An
/// empty tree is refused.
pub fn checksum_tree(dir: &Path) -> Result<Checksum> {
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.file_type().is_dir() {
        return Err(invalid("not a directory"));
    }
    let mut files = Vec::new();
    collect_files(dir, dir, &mut files)?;
    if files.is_empty() {
        return Err(invalid("an artifact directory may not be empty"));
    }
    files.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-adapter/tree/v1");
    let mut total: u64 = 0;
    for (relative, path) in &files {
        let (hash, size) = file_hash(path)?;
        absorb(&mut hasher, relative.as_bytes());
        absorb(&mut hasher, &size.to_le_bytes());
        absorb(&mut hasher, hash.as_bytes());
        total = total.saturating_add(size);
    }
    Ok(Checksum {
        digest: format!("{CHECKSUM_PREFIX}{}", hasher.finalize().to_hex()),
        size_bytes: total,
    })
}

/// The checksum of a file or a directory tree. Symlinks are refused.
pub fn checksum_path(path: &Path) -> Result<Checksum> {
    let meta = std::fs::symlink_metadata(path)?;
    let kind = meta.file_type();
    if kind.is_file() {
        checksum_file(path)
    } else if kind.is_dir() {
        checksum_tree(path)
    } else {
        Err(invalid("an artifact must be a file or a directory"))
    }
}

/// The base model an adapter was trained on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaseModelRef {
    pub id: String,
    pub revision: String,
    pub licence: String,
    pub format: ModelFormat,
    pub parameters: u64,
}

/// The trainer runtime that made an adapter (from its `hello`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeRef {
    pub name: String,
    pub version: String,
}

/// The dataset an adapter was trained on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatasetRef {
    pub dataset_version: String,
    /// `blake3:` + hex of the dataset's `manifest.json`.
    pub manifest_hash: String,
}

/// The artifact, next to the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactRef {
    /// The artifact's file or directory name in the manifest's directory.
    pub path: String,
    pub format: String,
    pub checksum: String,
    pub size_bytes: u64,
}

/// What an adapter needs to be used: the exact base model, the method and
/// the protocol and runtime that made it (checked by P09 before any
/// activation).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compatibility {
    pub base_model_id: String,
    pub base_model_revision: String,
    pub base_model_format: ModelFormat,
    pub method: TrainingMethod,
    pub protocol_version: u32,
    pub runtime_name: String,
}

/// The `adapter.json` document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterManifest {
    pub schema_version: u32,
    pub adapter_id: String,
    /// Always `draft`.
    pub state: AdapterState,
    pub project_key: String,
    pub job_id: String,
    pub attempt: u32,
    pub base_model: BaseModelRef,
    pub method: TrainingMethod,
    pub runtime: RuntimeRef,
    pub protocol_version: u32,
    pub dataset: DatasetRef,
    pub hyperparameters: Hyperparameters,
    /// Decimal text.
    pub seed: String,
    /// Final metrics by name; finite values only.
    pub metrics: BTreeMap<String, f64>,
    pub artifact: ArtifactRef,
    pub compatibility: Compatibility,
    /// RFC 3339, UTC, milliseconds.
    pub created_at: String,
    /// Sorted. Empty only when the trainer reported a bit-for-bit
    /// reproducible run.
    pub nondeterminism: Vec<String>,
    /// Always false: adapters never leave the machine in P08 (T2).
    pub may_transfer: bool,
}

/// What the runner supplies to package an adapter.
#[derive(Debug, Clone, PartialEq)]
pub struct AdapterInput {
    pub project_key: String,
    pub job_id: String,
    pub attempt: u32,
    pub base_model: BaseModelDescriptor,
    pub method: TrainingMethod,
    pub runtime_name: String,
    pub runtime_version: String,
    pub dataset_version: String,
    pub dataset_manifest_hash: String,
    pub hyperparameters: Hyperparameters,
    pub seed: u64,
    pub metrics: BTreeMap<String, f64>,
    /// Absolute path of the artifact (file or directory); the manifest is
    /// written into its parent directory.
    pub artifact_path: PathBuf,
    pub artifact_format: String,
    pub created_at_ms: i64,
    pub nondeterminism: Vec<String>,
}

/// The adapter id of `manifest` (its `adapter_id` field is ignored).
pub fn compute_adapter_id(manifest: &AdapterManifest) -> String {
    let mut hasher = blake3::Hasher::new();
    absorb(&mut hasher, b"ax-adapter/id/v1");
    for field in [
        manifest.project_key.as_str(),
        manifest.job_id.as_str(),
        manifest.base_model.id.as_str(),
        manifest.base_model.revision.as_str(),
        manifest.method.as_str(),
        manifest.dataset.dataset_version.as_str(),
        manifest.dataset.manifest_hash.as_str(),
        manifest.hyperparameters.canonical_json().as_str(),
        manifest.seed.as_str(),
        manifest.artifact.checksum.as_str(),
    ] {
        absorb(&mut hasher, field.as_bytes());
    }
    let hex = hasher.finalize().to_hex();
    format!("{ADAPTER_ID_PREFIX}{}", &hex.as_str()[..ADAPTER_ID_HEX_LEN])
}

/// Whether `text` has the form of an adapter id.
pub fn is_adapter_id(text: &str) -> bool {
    text.strip_prefix(ADAPTER_ID_PREFIX).is_some_and(|hex| {
        hex.len() == ADAPTER_ID_HEX_LEN
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

fn single_name(path: &Path) -> Result<String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| invalid("the artifact needs a UTF-8 file name"))?;
    if name == ADAPTER_MANIFEST_FILE || name.starts_with('.') {
        return Err(invalid(format!(
            "the artifact may not be named {ADAPTER_MANIFEST_FILE} or start with a dot"
        )));
    }
    Ok(name.to_string())
}

/// Whether `name` is a single artifact name in its directory: one normal
/// component, not the manifest's name, not starting with a dot.
pub fn is_single_artifact_name(name: &str) -> bool {
    check_artifact_name(name).is_ok()
}

fn check_artifact_name(name: &str) -> Result<()> {
    let path = Path::new(name);
    let single = path.components().count() == 1
        && matches!(
            path.components().next(),
            Some(std::path::Component::Normal(_))
        );
    if !single || name == ADAPTER_MANIFEST_FILE || name.starts_with('.') {
        return Err(invalid(
            "the manifest's artifact path must be one name in its directory",
        ));
    }
    Ok(())
}

impl AdapterManifest {
    /// A draft manifest for `input`: checksums the artifact and derives the
    /// id. Refused (`invalid`) for a relative or missing artifact, a
    /// non-finite metric, or a base model that fails its shape check.
    pub fn draft(input: &AdapterInput) -> Result<Self> {
        input.base_model.validate_shape()?;
        if !input.artifact_path.is_absolute() {
            return Err(invalid("the artifact path must be absolute"));
        }
        if !crate::jobs::model::is_job_id(&input.job_id) {
            return Err(invalid("not a job id"));
        }
        if input.metrics.values().any(|value| !value.is_finite()) {
            return Err(invalid("metrics must be finite"));
        }
        if input.runtime_name.is_empty() || input.runtime_version.is_empty() {
            return Err(invalid("the runtime name and version are required"));
        }
        if !is_allowed_adapter_format(&input.artifact_format) {
            return Err(invalid(format!(
                "the artifact format is not one of {}",
                ADAPTER_FORMATS.join(", ")
            )));
        }
        let name = single_name(&input.artifact_path)?;
        let checksum = checksum_path(&input.artifact_path)?;
        let mut nondeterminism = input.nondeterminism.clone();
        nondeterminism.sort();
        nondeterminism.dedup();
        let model = &input.base_model;
        let mut manifest = Self {
            schema_version: ADAPTER_SCHEMA_VERSION,
            adapter_id: String::new(),
            state: AdapterState::Draft,
            project_key: input.project_key.clone(),
            job_id: input.job_id.clone(),
            attempt: input.attempt,
            base_model: BaseModelRef {
                id: model.id.clone(),
                revision: model.revision.clone(),
                licence: model.licence.clone(),
                format: model.format,
                parameters: model.parameters,
            },
            method: input.method,
            runtime: RuntimeRef {
                name: input.runtime_name.clone(),
                version: input.runtime_version.clone(),
            },
            protocol_version: PROTOCOL_VERSION,
            dataset: DatasetRef {
                dataset_version: input.dataset_version.clone(),
                manifest_hash: input.dataset_manifest_hash.clone(),
            },
            hyperparameters: input.hyperparameters.clone(),
            seed: input.seed.to_string(),
            metrics: input.metrics.clone(),
            artifact: ArtifactRef {
                path: name,
                format: input.artifact_format.clone(),
                checksum: checksum.digest,
                size_bytes: checksum.size_bytes,
            },
            compatibility: Compatibility {
                base_model_id: model.id.clone(),
                base_model_revision: model.revision.clone(),
                base_model_format: model.format,
                method: input.method,
                protocol_version: PROTOCOL_VERSION,
                runtime_name: input.runtime_name.clone(),
            },
            created_at: ax_knowledge::model::iso_from_ms(input.created_at_ms),
            nondeterminism,
            may_transfer: false,
        };
        manifest.adapter_id = compute_adapter_id(&manifest);
        Ok(manifest)
    }

    /// Check the document alone (no file system): schema version, id,
    /// transfer flag, artifact name, metrics, compatibility agreeing with
    /// the base model.
    pub fn verify(&self) -> Result<()> {
        if self.schema_version != ADAPTER_SCHEMA_VERSION {
            return Err(invalid(format!(
                "adapter manifest schema {} is not {ADAPTER_SCHEMA_VERSION}",
                self.schema_version
            )));
        }
        if self.may_transfer {
            return Err(invalid(
                "an adapter may never be transferred in this release",
            ));
        }
        check_artifact_name(&self.artifact.path)?;
        if self.metrics.values().any(|value| !value.is_finite()) {
            return Err(invalid("metrics must be finite"));
        }
        let compatible = self.compatibility.base_model_id == self.base_model.id
            && self.compatibility.base_model_revision == self.base_model.revision
            && self.compatibility.base_model_format == self.base_model.format
            && self.compatibility.method == self.method
            && self.compatibility.protocol_version == self.protocol_version
            && self.compatibility.runtime_name == self.runtime.name;
        if !compatible {
            return Err(invalid(
                "the compatibility block disagrees with the manifest",
            ));
        }
        if !is_adapter_id(&self.adapter_id) || compute_adapter_id(self) != self.adapter_id {
            return Err(invalid("the adapter id does not match the manifest"));
        }
        Ok(())
    }
}

/// Create `path` (which must not exist) with `bytes`, 0600 on Unix, and
/// flush it.
fn write_new_file(path: &Path, bytes: &[u8]) -> Result<()> {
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

/// Write `manifest` as `dir/adapter.json`, atomically (temporary file,
/// flush, rename) and only once: `invalid` when it already exists or the
/// manifest fails [`AdapterManifest::verify`]. Returns the path.
pub fn write_adapter_manifest(dir: &Path, manifest: &AdapterManifest) -> Result<PathBuf> {
    manifest.verify()?;
    let target = dir.join(ADAPTER_MANIFEST_FILE);
    if target.exists() {
        return Err(invalid(
            "adapter.json already exists; a manifest is never rewritten",
        ));
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let temp = dir.join(format!(
        ".{ADAPTER_MANIFEST_FILE}.tmp-{}-{nanos}",
        std::process::id()
    ));
    let mut text = serde_json::to_vec_pretty(manifest)?;
    text.push(b'\n');
    if let Err(error) = write_new_file(&temp, &text) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    if target.exists() {
        let _ = std::fs::remove_file(&temp);
        return Err(invalid(
            "adapter.json already exists; a manifest is never rewritten",
        ));
    }
    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    sync_dir(dir);
    Ok(target)
}

/// Build the draft manifest of `input` and write it next to the artifact.
/// Returns the manifest and its path.
pub fn package_adapter(input: &AdapterInput) -> Result<(AdapterManifest, PathBuf)> {
    let manifest = AdapterManifest::draft(input)?;
    let dir = input
        .artifact_path
        .parent()
        .ok_or_else(|| invalid("the artifact has no parent directory"))?;
    let path = write_adapter_manifest(dir, &manifest)?;
    Ok((manifest, path))
}

/// Read `dir/adapter.json` and verify it: the document
/// ([`AdapterManifest::verify`]) and the artifact's checksum and size.
/// `not_found` when there is no manifest; `invalid` on any mismatch.
pub fn read_adapter_manifest(dir: &Path) -> Result<AdapterManifest> {
    let path = dir.join(ADAPTER_MANIFEST_FILE);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(TrainingError::NotFound("no adapter manifest".into()))
        }
        Err(error) => return Err(error.into()),
    };
    let manifest: AdapterManifest = serde_json::from_slice(&bytes)
        .map_err(|error| invalid(format!("malformed adapter manifest: {error}")))?;
    manifest.verify()?;
    let artifact = dir.join(&manifest.artifact.path);
    let checksum = checksum_path(&artifact).map_err(|error| {
        invalid(format!(
            "the artifact cannot be verified: {}",
            error.message()
        ))
    })?;
    if checksum.digest != manifest.artifact.checksum
        || checksum.size_bytes != manifest.artifact.size_bytes
    {
        return Err(invalid(
            "the artifact checksum does not match the manifest (tampered or incomplete)",
        ));
    }
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn input(dir: &Path, artifact: PathBuf) -> AdapterInput {
        AdapterInput {
            project_key: "proj-1".into(),
            job_id: format!("job_{}", "a".repeat(32)),
            attempt: 1,
            base_model: crate::models::tests::descriptor(dir),
            method: TrainingMethod::Lora,
            runtime_name: "stub".into(),
            runtime_version: "0.1".into(),
            dataset_version: format!("ds_{}", "b".repeat(32)),
            dataset_manifest_hash: format!("blake3:{}", "c".repeat(64)),
            hyperparameters: Hyperparameters::from_value(json!({"rank": 8})).expect("hp"),
            seed: 7,
            metrics: BTreeMap::from([("loss".to_string(), 0.25)]),
            artifact_path: artifact,
            artifact_format: "safetensors".into(),
            created_at_ms: 1_700_000_000_000,
            nondeterminism: vec!["gpu kernels".into(), "gpu kernels".into()],
        }
    }

    #[test]
    fn file_checksums_are_plain_blake3() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("f");
        std::fs::write(&file, b"abc").expect("write");
        let sum = checksum_path(&file).expect("sum");
        assert_eq!(
            sum.digest,
            format!("blake3:{}", blake3::hash(b"abc").to_hex())
        );
        assert_eq!(sum.size_bytes, 3);
    }

    #[test]
    fn tree_checksums_cover_names_and_contents() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tree = dir.path().join("adapter");
        std::fs::create_dir_all(tree.join("sub")).expect("dirs");
        std::fs::write(tree.join("a.bin"), b"one").expect("a");
        std::fs::write(tree.join("sub").join("b.bin"), b"two").expect("b");
        let first = checksum_path(&tree).expect("sum");
        assert_eq!(first.size_bytes, 6);
        assert_eq!(checksum_path(&tree).expect("again"), first);
        std::fs::rename(tree.join("a.bin"), tree.join("c.bin")).expect("rename");
        assert_ne!(checksum_path(&tree).expect("renamed").digest, first.digest);
        std::fs::write(tree.join("c.bin"), b"ONE").expect("edit");
        assert_ne!(checksum_path(&tree).expect("edited").digest, first.digest);
        let empty = dir.path().join("empty");
        std::fs::create_dir_all(&empty).expect("empty");
        assert!(checksum_path(&empty).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc/hostname", tree.join("link")).expect("link");
            assert!(checksum_path(&tree).is_err());
        }
    }

    #[test]
    fn a_draft_is_written_once_and_read_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path().join("output");
        std::fs::create_dir_all(out.join("adapter")).expect("dirs");
        std::fs::write(out.join("adapter").join("weights.bin"), b"weights").expect("w");
        let input = input(dir.path(), out.join("adapter"));
        let (manifest, path) = package_adapter(&input).expect("package");
        assert_eq!(path, out.join(ADAPTER_MANIFEST_FILE));
        assert_eq!(manifest.state, AdapterState::Draft);
        assert!(is_adapter_id(&manifest.adapter_id));
        assert_eq!(manifest.nondeterminism, vec!["gpu kernels".to_string()]);
        assert!(!manifest.may_transfer);
        assert_eq!(read_adapter_manifest(&out).expect("read"), manifest);
        // The same inputs give the same id, whenever they are packaged.
        let mut later = input.clone();
        later.created_at_ms += 1000;
        assert_eq!(
            AdapterManifest::draft(&later).expect("draft").adapter_id,
            manifest.adapter_id
        );
        // Never rewritten.
        assert_eq!(
            package_adapter(&input).expect_err("twice").code(),
            "invalid"
        );
        // No temporary file is left behind.
        let names: Vec<String> = std::fs::read_dir(&out)
            .expect("list")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
    }

    #[test]
    fn tampering_is_detected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path().join("output");
        std::fs::create_dir_all(&out).expect("dir");
        let artifact = out.join("adapter.safetensors");
        std::fs::write(&artifact, b"weights").expect("w");
        package_adapter(&input(dir.path(), artifact.clone())).expect("package");
        assert!(read_adapter_manifest(&out).is_ok());

        // The artifact changes.
        std::fs::write(&artifact, b"WEIGHTS").expect("tamper");
        assert_eq!(
            read_adapter_manifest(&out).expect_err("artifact").code(),
            "invalid"
        );
        std::fs::write(&artifact, b"weights").expect("restore");

        let path = out.join(ADAPTER_MANIFEST_FILE);
        let original: Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
        let edits: [(&str, Value); 5] = [
            ("state", json!("active")),
            ("may_transfer", json!(true)),
            ("seed", json!("8")),
            ("unexpected", json!(1)),
            (
                "artifact",
                json!({"path": "../x", "format": "f", "checksum": "c", "size_bytes": 1}),
            ),
        ];
        for (key, value) in edits {
            let mut edited = original.clone();
            edited[key] = value;
            std::fs::write(&path, serde_json::to_vec(&edited).expect("json")).expect("write");
            assert_eq!(
                read_adapter_manifest(&out).expect_err(key).code(),
                "invalid",
                "{key}"
            );
        }
        std::fs::remove_file(&path).expect("remove");
        assert_eq!(
            read_adapter_manifest(&out).expect_err("gone").code(),
            "not_found"
        );
    }

    #[test]
    fn drafts_refuse_bad_inputs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let artifact = dir.path().join("a.bin");
        std::fs::write(&artifact, b"x").expect("w");
        let good = input(dir.path(), artifact);
        let mut bad = good.clone();
        bad.metrics.insert("nan".into(), f64::NAN);
        assert!(AdapterManifest::draft(&bad).is_err());
        let mut bad = good.clone();
        bad.artifact_path = PathBuf::from("relative.bin");
        assert!(AdapterManifest::draft(&bad).is_err());
        let mut bad = good.clone();
        bad.artifact_path = dir.path().join(ADAPTER_MANIFEST_FILE);
        assert!(AdapterManifest::draft(&bad).is_err());
        let mut bad = good.clone();
        bad.base_model.licence = "unknown".into();
        assert!(AdapterManifest::draft(&bad).is_err());
        for format in ["pickle", "pt", "", "SAFETENSORS"] {
            let mut bad = good.clone();
            bad.artifact_format = format.into();
            assert!(AdapterManifest::draft(&bad).is_err(), "{format}");
        }
        for format in ADAPTER_FORMATS {
            let mut ok = good.clone();
            ok.artifact_format = (*format).into();
            assert!(AdapterManifest::draft(&ok).is_ok(), "{format}");
        }
    }
}
