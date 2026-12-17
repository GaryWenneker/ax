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
//! - **Content** ([`check_artifact_content`], P14-R05, plan decision 9,
//!   finding F07). [`package_adapter`] also checks the declared format
//!   against the bytes before the manifest is written: a `safetensors`
//!   file starts with an 8-byte little-endian header length followed by a
//!   JSON object; a `gguf` file starts with `GGUF`; an `mlx` directory
//!   holds only `*.safetensors` files (each checked the same way, at least
//!   one) and `*.json` files that parse. A pickle (`0x80` and a protocol
//!   byte 2-5) or zip (`PK\x03\x04`) payload is refused by name. A failed
//!   check fails packaging, so the job fails as `packaging_failed`.
//! - **Revocation** (P14-R05, plan decision 9, finding F08).
//!   [`revoke_adapters_for`] writes `revocation.json`
//!   ([`REVOCATION_FILE`]) once beside the `adapter.json` of every draft
//!   adapter trained on a revoked dataset; the write-once manifest is not
//!   touched. [`read_adapter_manifest`] refuses an adapter with that
//!   marker, or with the recovery sweep's
//!   [`crate::runner::recover::ARTIFACT_REVOKED_FILE`], as `revoked`,
//!   before it reads anything else.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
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

/// File name of the revocation marker, beside `adapter.json`.
pub const REVOCATION_FILE: &str = "revocation.json";
/// Largest `safetensors` JSON header accepted (the format's own limit).
pub const MAX_SAFETENSORS_HEADER_BYTES: u64 = 100 * 1024 * 1024;
/// The first bytes of a `gguf` file.
pub const GGUF_MAGIC: &[u8; 4] = b"GGUF";
/// The first bytes of a zip archive (PyTorch `.pt`/`.bin` checkpoints are
/// zipped pickles).
pub const ZIP_MAGIC: &[u8; 4] = b"PK\x03\x04";
/// The pickle `PROTO` opcode; a pickle of protocol 2-5 starts with it.
pub const PICKLE_PROTO: u8 = 0x80;

string_enum! {
    /// Why a draft adapter was revoked.
    pub enum RevocationReason {
        /// The dataset it was trained on was revoked.
        DatasetRevoked => "dataset_revoked",
    }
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

/// Create `dir/name` with `bytes`, atomically (temporary file, flush,
/// rename) and only once. `Ok(false)` when it already exists.
fn write_once(dir: &Path, name: &str, bytes: &[u8]) -> Result<bool> {
    let target = dir.join(name);
    if std::fs::symlink_metadata(&target).is_ok() {
        return Ok(false);
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let temp = dir.join(format!(".{name}.tmp-{}-{nanos}", std::process::id()));
    if let Err(error) = write_new_file(&temp, bytes) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    if std::fs::symlink_metadata(&target).is_ok() {
        let _ = std::fs::remove_file(&temp);
        return Ok(false);
    }
    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    sync_dir(dir);
    Ok(true)
}

/// Write `manifest` as `dir/adapter.json`, atomically (temporary file,
/// flush, rename) and only once: `invalid` when it already exists or the
/// manifest fails [`AdapterManifest::verify`]. Returns the path.
pub fn write_adapter_manifest(dir: &Path, manifest: &AdapterManifest) -> Result<PathBuf> {
    manifest.verify()?;
    let mut text = serde_json::to_vec_pretty(manifest)?;
    text.push(b'\n');
    if !write_once(dir, ADAPTER_MANIFEST_FILE, &text)? {
        return Err(invalid(
            "adapter.json already exists; a manifest is never rewritten",
        ));
    }
    Ok(dir.join(ADAPTER_MANIFEST_FILE))
}

/// Check the artifact's content against its declared format
/// ([`check_artifact_content`]), build the draft manifest of `input` and
/// write it next to the artifact. Returns the manifest and its path.
pub fn package_adapter(input: &AdapterInput) -> Result<(AdapterManifest, PathBuf)> {
    if !input.artifact_path.is_absolute() {
        return Err(invalid("the artifact path must be absolute"));
    }
    check_artifact_content(&input.artifact_path, &input.artifact_format)?;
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
/// `revoked` when the adapter carries a revocation marker
/// ([`is_adapter_revoked`], checked first); `not_found` when there is no
/// manifest; `invalid` on any mismatch.
pub fn read_adapter_manifest(dir: &Path) -> Result<AdapterManifest> {
    if is_adapter_revoked(dir) {
        return Err(TrainingError::Revoked(
            "the adapter is revoked: the dataset it was trained on was revoked".into(),
        ));
    }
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

// ---- content check (P14-R05, plan decision 9) ----

/// Whether `prefix` (the first bytes of a file) starts like an executable
/// payload: a pickle of protocol 2-5 or a zip archive.
pub fn is_executable_payload(prefix: &[u8]) -> bool {
    let pickle = prefix.len() >= 2 && prefix[0] == PICKLE_PROTO && (2..=5).contains(&prefix[1]);
    pickle || prefix.starts_with(ZIP_MAGIC)
}

/// The refusal for content that is not `format`. The text names the
/// allow-listed format only, never file content or a path.
fn not_format(prefix: &[u8], format: &str) -> TrainingError {
    if is_executable_payload(prefix) {
        invalid(format!(
            "the artifact holds an executable payload (pickle or zip), not {format}"
        ))
    } else {
        invalid(format!("the artifact content is not {format}"))
    }
}

/// Open `path` if it is a regular file (not a symlink), with its size.
fn open_regular(path: &Path, format: &str) -> Result<(std::fs::File, u64)> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.file_type().is_file() {
        return Err(invalid(format!(
            "a {format} artifact must be a regular file"
        )));
    }
    let file = std::fs::File::open(path)?;
    Ok((file, meta.len()))
}

/// Up to `n` first bytes of `file`.
fn read_prefix(file: &mut std::fs::File, n: u64) -> Result<Vec<u8>> {
    let mut prefix = Vec::new();
    std::io::Read::by_ref(file)
        .take(n)
        .read_to_end(&mut prefix)?;
    Ok(prefix)
}

/// A `safetensors` file: an 8-byte little-endian header length `n`
/// (1 <= `n` <= [`MAX_SAFETENSORS_HEADER_BYTES`], within the file), then
/// `n` bytes that parse as one JSON object. The structure decides: a
/// pickle or zip cannot pass it, and a real header length whose low byte
/// is `0x80` is not mistaken for a pickle.
fn check_safetensors(path: &Path) -> Result<()> {
    const FORMAT: &str = "safetensors";
    let (mut file, size) = open_regular(path, FORMAT)?;
    let prefix = read_prefix(&mut file, 8)?;
    let Ok(length) = <[u8; 8]>::try_from(prefix.as_slice()) else {
        return Err(not_format(&prefix, FORMAT));
    };
    let length = u64::from_le_bytes(length);
    if length == 0 || length > MAX_SAFETENSORS_HEADER_BYTES || length > size.saturating_sub(8) {
        return Err(not_format(&prefix, FORMAT));
    }
    let mut header = Vec::new();
    std::io::Read::by_ref(&mut file)
        .take(length)
        .read_to_end(&mut header)?;
    match serde_json::from_slice::<serde_json::Value>(&header) {
        Ok(serde_json::Value::Object(_)) => Ok(()),
        _ => Err(not_format(&prefix, FORMAT)),
    }
}

/// A `gguf` file: starts with [`GGUF_MAGIC`].
fn check_gguf(path: &Path) -> Result<()> {
    const FORMAT: &str = "gguf";
    let (mut file, _) = open_regular(path, FORMAT)?;
    let prefix = read_prefix(&mut file, 8)?;
    if is_executable_payload(&prefix) || !prefix.starts_with(GGUF_MAGIC) {
        return Err(not_format(&prefix, FORMAT));
    }
    Ok(())
}

/// A JSON file of an `mlx` adapter: no executable payload, and it parses.
fn check_json(path: &Path) -> Result<()> {
    const FORMAT: &str = "json";
    let (mut file, _) = open_regular(path, FORMAT)?;
    let prefix = read_prefix(&mut file, 8)?;
    if is_executable_payload(&prefix) {
        return Err(not_format(&prefix, FORMAT));
    }
    let file = std::fs::File::open(path)?;
    serde_json::from_reader::<_, serde::de::IgnoredAny>(std::io::BufReader::new(file))
        .map(|_| ())
        .map_err(|_| not_format(&prefix, FORMAT))
}

/// An `mlx` adapter: a directory (no symlinks or special files) holding
/// only `*.safetensors` files, at least one, each passing the
/// `safetensors` check, and `*.json` files that parse.
fn check_mlx(path: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.file_type().is_dir() {
        return Err(invalid("an mlx artifact must be a directory"));
    }
    let mut files = Vec::new();
    collect_files(path, path, &mut files)?;
    files.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut weights = 0usize;
    for (relative, file) in &files {
        if relative.ends_with(".safetensors") {
            check_safetensors(file)?;
            weights += 1;
        } else if relative.ends_with(".json") {
            check_json(file)?;
        } else {
            return Err(invalid(
                "an mlx artifact may hold only .safetensors and .json files",
            ));
        }
    }
    if weights == 0 {
        return Err(invalid(
            "an mlx artifact needs at least one .safetensors file",
        ));
    }
    Ok(())
}

/// Check that the artifact at `path` is what `format` declares (see the
/// module documentation). `invalid` for a format off the allow-list, for
/// content that does not match, and for any pickle or zip payload.
pub fn check_artifact_content(path: &Path, format: &str) -> Result<()> {
    match format {
        "safetensors" => check_safetensors(path),
        "gguf" => check_gguf(path),
        "mlx" => check_mlx(path),
        _ => Err(invalid(format!(
            "the artifact format is not one of {}",
            ADAPTER_FORMATS.join(", ")
        ))),
    }
}

// ---- revocation (P14-R05, plan decision 9) ----

/// The `revocation.json` document, written once beside `adapter.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterRevocation {
    pub adapter_id: String,
    pub reason: RevocationReason,
    pub dataset_version: String,
    pub revoked_at_ms: i64,
}

/// Whether the adapter in `dir` carries a revocation marker: this
/// module's [`REVOCATION_FILE`] or the recovery sweep's
/// [`crate::runner::recover::ARTIFACT_REVOKED_FILE`]. Any entry by either
/// name counts, so a damaged marker still revokes (fail closed).
pub fn is_adapter_revoked(dir: &Path) -> bool {
    [
        REVOCATION_FILE,
        crate::runner::recover::ARTIFACT_REVOKED_FILE,
    ]
    .iter()
    .any(|name| std::fs::symlink_metadata(dir.join(name)).is_ok())
}

/// Write `revocation` as `dir/revocation.json`, atomically and only once.
/// `Ok(false)` when a marker is already there (it is never rewritten).
pub fn write_revocation(dir: &Path, revocation: &AdapterRevocation) -> Result<bool> {
    if !is_adapter_id(&revocation.adapter_id) {
        return Err(invalid("not an adapter id"));
    }
    let mut text = serde_json::to_vec_pretty(revocation)?;
    text.push(b'\n');
    write_once(dir, REVOCATION_FILE, &text)
}

/// What [`revoke_adapters_for`] did. Ids and counts only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AdapterRevocationReport {
    /// Adapters newly marked revoked (or, in a dry run, that would be),
    /// sorted.
    pub revoked: Vec<String>,
    /// Adapters of a listed dataset that were already marked.
    pub already_revoked: usize,
    /// Job outputs with an `adapter.json` that could not be read; left as
    /// they are.
    pub unreadable: usize,
    pub dry_run: bool,
}

/// What an adapter's manifest says about its lineage.
enum Lineage {
    /// No `adapter.json`.
    Missing,
    /// The manifest cannot be read or lacks an id or dataset version.
    Unreadable,
    /// The adapter id and dataset version.
    Found(String, String),
}

/// The adapter id and dataset version of the manifest in `output`, read
/// loosely (no checksum: the artifact may already be deleted).
fn adapter_lineage(output: &Path) -> Lineage {
    let bytes = match std::fs::read(output.join(ADAPTER_MANIFEST_FILE)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Lineage::Missing,
        Err(_) => return Lineage::Unreadable,
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Lineage::Unreadable;
    };
    match (
        value["adapter_id"].as_str(),
        value["dataset"]["dataset_version"].as_str(),
    ) {
        (Some(id), Some(version)) if is_adapter_id(id) => {
            Lineage::Found(id.to_string(), version.to_string())
        }
        _ => Lineage::Unreadable,
    }
}

/// Mark every draft adapter under `jobs_dir` (`<job id>/output/
/// adapter.json`) whose dataset version is in `datasets` with
/// `revocation.json` (reason `dataset_revoked`, `now_ms`). Adapters of
/// other datasets are not touched; an existing marker is kept. With
/// `dry_run`, nothing is written and the report says what would be. A
/// missing `jobs_dir` has no adapters.
pub fn revoke_adapters_for(
    jobs_dir: &Path,
    datasets: &BTreeSet<String>,
    now_ms: i64,
    dry_run: bool,
) -> Result<AdapterRevocationReport> {
    let mut report = AdapterRevocationReport {
        dry_run,
        ..AdapterRevocationReport::default()
    };
    if datasets.is_empty() {
        return Ok(report);
    }
    let entries = match std::fs::read_dir(jobs_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(report),
        Err(error) => return Err(error.into()),
    };
    let mut job_dirs = Vec::new();
    for entry in entries {
        let entry = entry?;
        let is_job = entry
            .file_name()
            .to_str()
            .is_some_and(crate::jobs::model::is_job_id);
        if is_job && entry.file_type()?.is_dir() {
            job_dirs.push(entry.path());
        }
    }
    job_dirs.sort();
    for job_dir in job_dirs {
        let output = job_dir.join(crate::jobs::store::OUTPUT_DIR);
        let (adapter_id, dataset_version) = match adapter_lineage(&output) {
            Lineage::Found(id, version) => (id, version),
            Lineage::Missing => continue,
            Lineage::Unreadable => {
                report.unreadable += 1;
                continue;
            }
        };
        if !datasets.contains(&dataset_version) {
            continue;
        }
        if std::fs::symlink_metadata(output.join(REVOCATION_FILE)).is_ok() {
            report.already_revoked += 1;
            continue;
        }
        if !dry_run {
            let revocation = AdapterRevocation {
                adapter_id: adapter_id.clone(),
                reason: RevocationReason::DatasetRevoked,
                dataset_version,
                revoked_at_ms: now_ms,
            };
            if !write_revocation(&output, &revocation)? {
                report.already_revoked += 1;
                continue;
            }
        }
        report.revoked.push(adapter_id);
    }
    report.revoked.sort();
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    /// A minimal valid `safetensors` file: the header length, a JSON
    /// header naming one tensor, and its bytes.
    fn safetensors_bytes(marker: &str) -> Vec<u8> {
        let header = json!({
            "__metadata__": {"marker": marker},
            "w": {"dtype": "F32", "shape": [1], "data_offsets": [0, 4]}
        })
        .to_string();
        let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
        bytes.extend_from_slice(header.as_bytes());
        bytes.extend_from_slice(&[0, 0, 128, 63]);
        bytes
    }

    /// The start of a protocol-4 pickle (`PROTO 4`, `FRAME`, ...).
    const PICKLE: &[u8] = b"\x80\x04\x95\x10\x00\x00\x00\x00\x00\x00\x00}\x94.";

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
        std::fs::write(
            out.join("adapter").join("weights.safetensors"),
            safetensors_bytes("w"),
        )
        .expect("w");
        let mut input = input(dir.path(), out.join("adapter"));
        input.artifact_format = "mlx".into();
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
        std::fs::write(&artifact, safetensors_bytes("one")).expect("w");
        package_adapter(&input(dir.path(), artifact.clone())).expect("package");
        assert!(read_adapter_manifest(&out).is_ok());

        // The artifact changes.
        std::fs::write(&artifact, safetensors_bytes("two")).expect("tamper");
        assert_eq!(
            read_adapter_manifest(&out).expect_err("artifact").code(),
            "invalid"
        );
        std::fs::write(&artifact, safetensors_bytes("one")).expect("restore");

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

    // ---- P14-R05: content check and revocation ----

    fn write(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("dirs");
        }
        std::fs::write(path, bytes).expect("write");
    }

    fn refused(path: &Path, format: &str) -> String {
        let error = check_artifact_content(path, format).expect_err(format);
        assert_eq!(error.code(), "invalid", "{error}");
        error.message().to_string()
    }

    #[test]
    fn pickle_labelled_safetensors_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = dir.path().join("output");
        let artifact = out.join("adapter.safetensors");
        write(&artifact, PICKLE);
        let message = refused(&artifact, "safetensors");
        assert!(message.contains("executable payload"), "{message}");
        // Packaging refuses it before any manifest exists.
        let input = input(dir.path(), artifact.clone());
        assert_eq!(
            package_adapter(&input).expect_err("pickle").code(),
            "invalid"
        );
        assert!(!out.join(ADAPTER_MANIFEST_FILE).exists());

        // Other content that is not safetensors.
        for bytes in [
            &b""[..],
            b"short",
            b"{\"not\": \"length-prefixed\"}",
            &[2u8, 0, 0, 0, 0, 0, 0, 0, b'[', b']'],
            &[200u8, 0, 0, 0, 0, 0, 0, 0, b'{', b'}'],
            &[0u8; 8],
        ] {
            write(&artifact, bytes);
            refused(&artifact, "safetensors");
        }
        // A directory is not a safetensors file.
        refused(&out, "safetensors");

        // A valid file passes, also when its header length starts with the
        // bytes a pickle starts with (0x80 0x02: a 640-byte header).
        write(&artifact, &safetensors_bytes("ok"));
        check_artifact_content(&artifact, "safetensors").expect("valid");
        let mut header = json!({"__metadata__": {"m": "x"}}).to_string();
        while header.len() < 0x280 {
            header.push(' ');
        }
        let mut padded = (header.len() as u64).to_le_bytes().to_vec();
        assert_eq!(&padded[..2], &[0x80u8, 0x02]);
        padded.extend_from_slice(header.as_bytes());
        write(&artifact, &padded);
        check_artifact_content(&artifact, "safetensors").expect("padded header");

        // The valid file packages.
        write(&artifact, &safetensors_bytes("ok"));
        package_adapter(&input).expect("package");
        assert!(read_adapter_manifest(&out).is_ok());
    }

    #[test]
    fn zip_payload_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let zip = b"PK\x03\x04\x14\x00\x00\x00\x08\x00archive/data.pkl";
        let file = dir.path().join("adapter.bin");
        write(&file, zip);
        for format in ["safetensors", "gguf"] {
            let message = refused(&file, format);
            assert!(
                message.contains("executable payload"),
                "{format}: {message}"
            );
        }
        for name in ["weights.safetensors", "config.json"] {
            let mlx = dir.path().join(format!("mlx-{name}"));
            write(&mlx.join("weights.safetensors"), &safetensors_bytes("w"));
            write(&mlx.join("config.json"), b"{}");
            check_artifact_content(&mlx, "mlx").expect("valid mlx");
            write(&mlx.join(name), zip);
            let message = refused(&mlx, "mlx");
            assert!(message.contains("executable payload"), "{name}: {message}");
        }
        // A format off the allow-list is refused whatever the content.
        write(&file, &safetensors_bytes("ok"));
        for format in ["pickle", "pt", "zip", "", "SAFETENSORS"] {
            refused(&file, format);
        }
    }

    #[test]
    fn gguf_needs_its_magic() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("adapter.gguf");
        write(&file, b"GGUF\x03\x00\x00\x00\x00\x00\x00\x00");
        check_artifact_content(&file, "gguf").expect("gguf");
        for bytes in [&b""[..], b"GGU", b"GGML\x01\x00", b"gguf\x03\x00", PICKLE] {
            write(&file, bytes);
            refused(&file, "gguf");
        }
        // A gguf file is not a safetensors file, nor the other way round.
        write(&file, b"GGUF\x03\x00\x00\x00\x00\x00\x00\x00");
        refused(&file, "safetensors");
        write(&file, &safetensors_bytes("ok"));
        refused(&file, "gguf");
        // A directory is not a gguf file.
        refused(dir.path(), "gguf");
    }

    #[test]
    fn mlx_dir_allows_only_safetensors_and_json() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mlx = dir.path().join("adapter");
        write(&mlx.join("adapters.safetensors"), &safetensors_bytes("a"));
        write(&mlx.join("adapter_config.json"), b"{\"rank\": 8}");
        write(
            &mlx.join("sub").join("more.safetensors"),
            &safetensors_bytes("b"),
        );
        check_artifact_content(&mlx, "mlx").expect("mlx");

        // Any other file is refused, whatever its content.
        for name in [
            "model.bin",
            "data.pkl",
            "weights.pt",
            "README",
            "x.safetensors.bak",
        ] {
            write(&mlx.join(name), &safetensors_bytes("c"));
            refused(&mlx, "mlx");
            std::fs::remove_file(mlx.join(name)).expect("remove");
        }
        // Each file must match its extension.
        write(&mlx.join("bad.safetensors"), b"not safetensors");
        refused(&mlx, "mlx");
        std::fs::remove_file(mlx.join("bad.safetensors")).expect("remove");
        write(&mlx.join("bad.json"), b"{ not json");
        refused(&mlx, "mlx");
        std::fs::remove_file(mlx.join("bad.json")).expect("remove");
        check_artifact_content(&mlx, "mlx").expect("clean again");

        // At least one weights file; a directory, not a file.
        let only_json = dir.path().join("only-json");
        write(&only_json.join("adapter_config.json"), b"{}");
        refused(&only_json, "mlx");
        refused(&mlx.join("adapters.safetensors"), "mlx");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                mlx.join("adapters.safetensors"),
                mlx.join("link.safetensors"),
            )
            .expect("link");
            assert!(check_artifact_content(&mlx, "mlx").is_err());
        }
    }

    /// A packaged adapter of `dataset` in `jobs/<job>/output`.
    fn packaged(home: &Path, jobs: &Path, job: char, dataset: char) -> AdapterManifest {
        let output = jobs
            .join(format!("job_{}", job.to_string().repeat(32)))
            .join(crate::jobs::store::OUTPUT_DIR);
        let artifact = output.join("adapter.safetensors");
        write(&artifact, &safetensors_bytes(&job.to_string()));
        let mut input = input(home, artifact);
        input.job_id = format!("job_{}", job.to_string().repeat(32));
        input.dataset_version = format!("ds_{}", dataset.to_string().repeat(32));
        package_adapter(&input).expect("package").0
    }

    #[test]
    fn revoked_adapter_manifest_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let jobs = dir.path().join("jobs");
        let manifest = packaged(dir.path(), &jobs, 'a', 'b');
        let output = jobs
            .join(&manifest.job_id)
            .join(crate::jobs::store::OUTPUT_DIR);
        assert_eq!(read_adapter_manifest(&output).expect("read"), manifest);
        assert!(!is_adapter_revoked(&output));

        let revocation = AdapterRevocation {
            adapter_id: manifest.adapter_id.clone(),
            reason: RevocationReason::DatasetRevoked,
            dataset_version: manifest.dataset.dataset_version.clone(),
            revoked_at_ms: 1_700_000_000_000,
        };
        assert!(write_revocation(&output, &revocation).expect("mark"));
        let error = read_adapter_manifest(&output).expect_err("revoked");
        assert_eq!(error.code(), "revoked", "{error}");
        assert_eq!(error.surface_code(), "prohibited");
        // Written once; the manifest is untouched and the marker parses.
        assert!(!write_revocation(&output, &revocation).expect("again"));
        let marker: AdapterRevocation =
            serde_json::from_slice(&std::fs::read(output.join(REVOCATION_FILE)).expect("marker"))
                .expect("marker JSON");
        assert_eq!(marker, revocation);
        let text: Value = serde_json::from_slice(
            &std::fs::read(output.join(ADAPTER_MANIFEST_FILE)).expect("manifest"),
        )
        .expect("manifest JSON");
        assert_eq!(text["state"], json!("draft"));
        assert_eq!(
            serde_json::to_value(&marker).expect("value")["reason"],
            json!("dataset_revoked")
        );

        // A damaged marker still revokes (fail closed), and so does the
        // recovery sweep's marker.
        std::fs::write(output.join(REVOCATION_FILE), b"").expect("damage");
        assert_eq!(
            read_adapter_manifest(&output).expect_err("damaged").code(),
            "revoked"
        );
        std::fs::remove_file(output.join(REVOCATION_FILE)).expect("remove");
        assert!(read_adapter_manifest(&output).is_ok());
        std::fs::write(
            output.join(crate::runner::recover::ARTIFACT_REVOKED_FILE),
            b"{}",
        )
        .expect("sweep marker");
        assert_eq!(
            read_adapter_manifest(&output).expect_err("swept").code(),
            "revoked"
        );

        // Not an adapter id: no marker.
        let mut bad = revocation;
        bad.adapter_id = "adp_x".into();
        assert!(write_revocation(dir.path(), &bad).is_err());
    }

    #[test]
    fn revoke_adapters_for_marks_only_matching_datasets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let jobs = dir.path().join("jobs");
        let revoked_one = packaged(dir.path(), &jobs, 'a', 'b');
        let revoked_two = packaged(dir.path(), &jobs, 'c', 'b');
        let kept = packaged(dir.path(), &jobs, 'd', 'e');
        // A job without an adapter, a damaged manifest and a directory that
        // is not a job are skipped.
        std::fs::create_dir_all(jobs.join(format!("job_{}", "f".repeat(32))).join("output"))
            .expect("no adapter");
        write(
            &jobs
                .join(format!("job_{}", "9".repeat(32)))
                .join("output")
                .join(ADAPTER_MANIFEST_FILE),
            b"{ damaged",
        );
        write(
            &jobs
                .join("not-a-job")
                .join("output")
                .join(ADAPTER_MANIFEST_FILE),
            b"{}",
        );
        let output = |manifest: &AdapterManifest| {
            jobs.join(&manifest.job_id)
                .join(crate::jobs::store::OUTPUT_DIR)
        };
        let datasets = BTreeSet::from([format!("ds_{}", "b".repeat(32))]);
        let mut expected = vec![
            revoked_one.adapter_id.clone(),
            revoked_two.adapter_id.clone(),
        ];
        expected.sort();

        // A dry run writes nothing.
        let dry = revoke_adapters_for(&jobs, &datasets, 5, true).expect("dry run");
        assert!(dry.dry_run);
        assert_eq!(dry.revoked, expected);
        assert_eq!(dry.unreadable, 1);
        for manifest in [&revoked_one, &revoked_two, &kept] {
            assert!(read_adapter_manifest(&output(manifest)).is_ok());
        }

        let report = revoke_adapters_for(&jobs, &datasets, 5, false).expect("revoke");
        assert_eq!(report.revoked, expected);
        assert_eq!((report.already_revoked, report.unreadable), (0, 1));
        for manifest in [&revoked_one, &revoked_two] {
            assert_eq!(
                read_adapter_manifest(&output(manifest))
                    .expect_err("revoked")
                    .code(),
                "revoked"
            );
        }
        assert_eq!(read_adapter_manifest(&output(&kept)).expect("kept"), kept);
        assert!(!output(&kept).join(REVOCATION_FILE).exists());

        // Again: nothing new.
        let again = revoke_adapters_for(&jobs, &datasets, 6, false).expect("again");
        assert!(again.revoked.is_empty());
        assert_eq!(again.already_revoked, 2);

        // No datasets, or no jobs directory: nothing.
        assert_eq!(
            revoke_adapters_for(&jobs, &BTreeSet::new(), 7, false).expect("none"),
            AdapterRevocationReport::default()
        );
        let missing =
            revoke_adapters_for(&dir.path().join("absent"), &datasets, 7, false).expect("absent");
        assert!(missing.revoked.is_empty() && missing.unreadable == 0);
    }
}
