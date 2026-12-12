//! Semantic memory search with a small local embedding model.
//!
//! One code path for the CLI (`ax model ...`), the MCP tool `ax_neural_model` and AX Admin:
//! the catalogue of models ax knows, where they live on disk (`<home>/.ax/models/<id>/`), the
//! SHA-256 check, the import from a folder, the download (see [`download`]), the active model
//! (`active.json`) and the memory vectors (see [`memory`]).
//!
//! The embedder itself is pure Rust (tract + tokenizers) and builds with the `neural-tract`
//! feature. Without it the catalogue, downloads and status still work; search stays lexical.

pub mod answer_model;
pub mod cli_backend;
pub mod code;
pub mod download;
#[cfg(feature = "neural-tract")]
mod embed;
pub mod grounded;
pub mod memory;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Where Gary's GitHub pre-release keeps the model files.
pub const GITHUB_RELEASE_BASE: &str =
    "https://github.com/GaryWenneker/ax/releases/download/models-1";

/// Overrides the models folder (tests, a shared disk). Otherwise `<home>/.ax/models`.
pub const MODELS_DIR_ENV: &str = "AX_MODELS_DIR";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileRole {
    Model,
    /// The weights of an answer model (GGUF).
    Weights,
    Tokenizer,
    License,
}

/// What a model can do: find by meaning (embedding) or write text (generative).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelKind {
    /// Turns text into vectors for search by meaning. Cannot write text.
    Embedding,
    /// Writes short answers from what ax found.
    Generative,
}

impl ModelKind {
    pub fn capabilities(self) -> &'static [&'static str] {
        match self {
            ModelKind::Embedding => &["search"],
            ModelKind::Generative => &["answers"],
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ModelKind::Embedding => "Search by meaning",
            ModelKind::Generative => "Writes answers",
        }
    }
}

/// Shown wherever answer models are listed.
pub const AGENT_NOTE: &str = "An answer model never replaces the agent in your IDE (Copilot, Claude, Cursor and others). It only helps ax find and present information faster.";

impl FileRole {
    /// The name the file has in `<models>/<id>/`.
    pub fn local_name(self) -> &'static str {
        match self {
            FileRole::Model => "model.onnx",
            FileRole::Weights => "model.gguf",
            FileRole::Tokenizer => "tokenizer.json",
            FileRole::License => "LICENSE.txt",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ModelFile {
    pub role: FileRole,
    /// The asset name on the GitHub release.
    pub asset: &'static str,
    /// Names the file has upstream (Hugging Face), accepted by a folder import.
    pub upstream: &'static [&'static str],
    pub sha256: &'static str,
    /// Size in bytes, when fixed.
    pub size: u64,
    /// The Hugging Face fallback, pinned to a revision. `None` when Hugging Face has no
    /// file with this checksum (the license text, which we wrote out from the model card).
    pub fallback_url: Option<&'static str>,
}

impl ModelFile {
    pub fn github_url(&self) -> String {
        format!("{GITHUB_RELEASE_BASE}/{}", self.asset)
    }
    /// A license that cannot be fetched does not stop a download or import.
    pub fn required(&self) -> bool {
        self.role != FileRole::License
    }
}

#[derive(Debug, Clone)]
pub struct ModelSpec {
    pub id: &'static str,
    pub kind: ModelKind,
    /// Short plain words on how fast it is.
    pub speed: &'static str,
    pub name: &'static str,
    pub languages: &'static str,
    pub license: &'static str,
    pub recommended: bool,
    pub max_tokens: usize,
    pub dims: usize,
    /// Text put before a query and before a stored text (E5 needs them).
    pub query_prefix: &'static str,
    pub passage_prefix: &'static str,
    /// Cosine below which a hit is not shown.
    pub min_score: f32,
    pub files: [ModelFile; 3],
}

impl ModelSpec {
    pub fn size_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
    /// The large file: the ONNX graph or the GGUF weights.
    pub fn main_file(&self) -> &ModelFile {
        self.files
            .iter()
            .find(|f| matches!(f.role, FileRole::Model | FileRole::Weights))
            .expect("every model has a main file")
    }
    pub fn file(&self, role: FileRole) -> &ModelFile {
        self.files
            .iter()
            .find(|f| f.role == role)
            .expect("every model has all roles")
    }
}

static CATALOG: [ModelSpec; 4] = [
    ModelSpec {
        id: "multilingual-e5-small",
        kind: ModelKind::Embedding,
        speed: "Fast",
        name: "Multilingual E5 small (int8)",
        languages: "About 100 languages, Dutch and English among them",
        license: "MIT",
        recommended: true,
        max_tokens: 512,
        dims: 384,
        query_prefix: "query: ",
        passage_prefix: "passage: ",
        min_score: 0.76,
        files: [
            ModelFile {
                role: FileRole::Model,
                asset: "multilingual-e5-small-int8.onnx",
                upstream: &["model_qint8_avx512_vnni.onnx"],
                sha256: "dd476dd0c2514e9b9be83aeb3853fac0763e0bdf4a71645407587d77c48a2d88",
                size: 118_346_824,
                fallback_url: Some("https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/onnx/model_qint8_avx512_vnni.onnx"),
            },
            ModelFile {
                role: FileRole::Tokenizer,
                asset: "multilingual-e5-small-tokenizer.json",
                upstream: &["tokenizer.json"],
                sha256: "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
                size: 17_082_730,
                fallback_url: Some("https://huggingface.co/intfloat/multilingual-e5-small/resolve/614241f622f53c4eeff9890bdc4f31cfecc418b3/onnx/tokenizer.json"),
            },
            ModelFile {
                role: FileRole::License,
                asset: "multilingual-e5-small-LICENSE.txt",
                upstream: &["LICENSE", "LICENSE.txt"],
                sha256: "22723ecdc5bccf7154b3d610d4ce0f5983bee257981d0c34755c9db1465f769f",
                size: 1_443,
                fallback_url: None,
            },
        ],
    },
    ModelSpec {
        id: "paraphrase-multilingual-minilm-l12-v2",
        kind: ModelKind::Embedding,
        speed: "Fastest",
        name: "Paraphrase multilingual MiniLM L12 v2 (int8)",
        languages: "About 50 languages, Dutch and English among them",
        license: "Apache-2.0",
        recommended: false,
        max_tokens: 128,
        dims: 384,
        query_prefix: "",
        passage_prefix: "",
        min_score: 0.35,
        files: [
            ModelFile {
                role: FileRole::Model,
                asset: "paraphrase-multilingual-minilm-l12-v2-int8.onnx",
                upstream: &["model_qint8_arm64.onnx"],
                sha256: "783fea82d71a58179b830a4dbd2d58447e640609e98eedf9ffa12622d375a672",
                size: 118_412_398,
                fallback_url: Some("https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/e8f8c211226b894fcb81acc59f3b34ba3efd5f42/onnx/model_qint8_arm64.onnx"),
            },
            ModelFile {
                role: FileRole::Tokenizer,
                asset: "paraphrase-multilingual-minilm-l12-v2-tokenizer.json",
                upstream: &["tokenizer.json"],
                sha256: "2c3387be76557bd40970cec13153b3bbf80407865484b209e655e5e4729076b8",
                size: 9_081_518,
                fallback_url: Some("https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/e8f8c211226b894fcb81acc59f3b34ba3efd5f42/tokenizer.json"),
            },
            ModelFile {
                role: FileRole::License,
                asset: "paraphrase-multilingual-minilm-l12-v2-LICENSE.txt",
                upstream: &["LICENSE", "LICENSE.txt"],
                sha256: "f6acde5f082c4665afa15219dcd2860643803586c63fb15771928861e8313514",
                size: 11_839,
                fallback_url: None,
            },
        ],
    },
    ModelSpec {
        id: "qwen2.5-1.5b-instruct",
        kind: ModelKind::Generative,
        speed: "Fast: about 40 tokens a second on a laptop CPU",
        name: "Qwen2.5 1.5B Instruct (Q4_K_M)",
        languages: "About 30 languages, Dutch and English among them",
        license: "Apache-2.0",
        recommended: true,
        max_tokens: 32_768,
        dims: 0,
        query_prefix: "",
        passage_prefix: "",
        min_score: 0.0,
        files: [
            ModelFile {
                role: FileRole::Weights,
                asset: "qwen2.5-1.5b-instruct-q4_k_m.gguf",
                upstream: &["qwen2.5-1.5b-instruct-q4_k_m.gguf"],
                sha256: "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e",
                size: 1_117_320_736,
                fallback_url: Some("https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/91cad51170dc346986eccefdc2dd33a9da36ead9/qwen2.5-1.5b-instruct-q4_k_m.gguf"),
            },
            ModelFile {
                role: FileRole::Tokenizer,
                asset: "qwen2.5-1.5b-instruct-tokenizer.json",
                upstream: &["tokenizer.json"],
                sha256: "c0382117ea329cdf097041132f6d735924b697924d6f6fc3945713e96ce87539",
                size: 7_031_645,
                fallback_url: Some("https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct/resolve/989aa7980e4cf806f80c7fef2b1adb7bc71aa306/tokenizer.json"),
            },
            ModelFile {
                role: FileRole::License,
                asset: "qwen2.5-1.5b-instruct-LICENSE.txt",
                upstream: &["LICENSE", "LICENSE.txt"],
                sha256: "832dd9e00a68dd83b3c3fb9f5588dad7dcf337a0db50f7d9483f310cd292e92e",
                size: 11_343,
                fallback_url: Some("https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/91cad51170dc346986eccefdc2dd33a9da36ead9/LICENSE"),
            },
        ],
    },
    ModelSpec {
        id: "qwen2.5-0.5b-instruct",
        kind: ModelKind::Generative,
        speed: "Fastest: about 85 tokens a second on a laptop CPU",
        name: "Qwen2.5 0.5B Instruct (Q4_K_M)",
        languages: "About 30 languages, Dutch and English among them",
        license: "Apache-2.0",
        recommended: false,
        max_tokens: 32_768,
        dims: 0,
        query_prefix: "",
        passage_prefix: "",
        min_score: 0.0,
        files: [
            ModelFile {
                role: FileRole::Weights,
                asset: "qwen2.5-0.5b-instruct-q4_k_m.gguf",
                upstream: &["qwen2.5-0.5b-instruct-q4_k_m.gguf"],
                sha256: "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db",
                size: 491_400_032,
                fallback_url: Some("https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/9217f5db79a29953eb74d5343926648285ec7e67/qwen2.5-0.5b-instruct-q4_k_m.gguf"),
            },
            ModelFile {
                role: FileRole::Tokenizer,
                asset: "qwen2.5-0.5b-instruct-tokenizer.json",
                upstream: &["tokenizer.json"],
                sha256: "c0382117ea329cdf097041132f6d735924b697924d6f6fc3945713e96ce87539",
                size: 7_031_645,
                fallback_url: Some("https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct/resolve/7ae557604adf67be50417f59c2c2f167def9a775/tokenizer.json"),
            },
            ModelFile {
                role: FileRole::License,
                asset: "qwen2.5-0.5b-instruct-LICENSE.txt",
                upstream: &["LICENSE", "LICENSE.txt"],
                sha256: "832dd9e00a68dd83b3c3fb9f5588dad7dcf337a0db50f7d9483f310cd292e92e",
                size: 11_343,
                fallback_url: Some("https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/9217f5db79a29953eb74d5343926648285ec7e67/LICENSE"),
            },
        ],
    },
];

pub fn catalog() -> &'static [ModelSpec] {
    &CATALOG
}

/// The recommended embedding model.
pub fn recommended() -> &'static ModelSpec {
    recommended_of(ModelKind::Embedding)
}

/// The recommended model of a kind.
pub fn recommended_of(kind: ModelKind) -> &'static ModelSpec {
    CATALOG
        .iter()
        .find(|m| m.kind == kind && m.recommended)
        .or_else(|| CATALOG.iter().find(|m| m.kind == kind))
        .unwrap_or(&CATALOG[0])
}

/// The model with this id, or an error naming the ids ax knows.
pub fn spec(id: &str) -> Result<&'static ModelSpec, String> {
    let id = id.trim();
    CATALOG.iter().find(|m| m.id == id).ok_or_else(|| {
        let known: Vec<&str> = CATALOG.iter().map(|m| m.id).collect();
        format!("unknown model '{id}'; known: {}", known.join(", "))
    })
}

/// Whether the embedder is built into this program.
pub fn embedder_built() -> bool {
    cfg!(feature = "neural-tract")
}

/// `AX_MODELS_DIR`, else `<home>/.ax/models`.
pub fn models_dir() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os(MODELS_DIR_ENV).filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    ax_utils::paths::home_dir()
        .map(|h| h.join(".ax").join("models"))
        .ok_or_else(|| "no home directory known; set HOME (or AX_HOME_DIR)".to_string())
}

pub fn model_dir(id: &str) -> Result<PathBuf, String> {
    Ok(models_dir()?.join(spec(id)?.id))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub id: String,
    /// `github`, `huggingface` or `folder:<path>`.
    pub source: String,
    /// File name in the model folder to its SHA-256.
    pub sha256: std::collections::BTreeMap<String, String>,
    pub installed_at: i64,
}

fn manifest_path(dir: &Path) -> PathBuf {
    dir.join("manifest.json")
}

/// The manifest of an installed model, when its required files are on disk.
pub fn installed(id: &str) -> Option<Manifest> {
    let spec = spec(id).ok()?;
    let dir = model_dir(spec.id).ok()?;
    let manifest: Manifest =
        serde_json::from_slice(&std::fs::read(manifest_path(&dir)).ok()?).ok()?;
    let complete = spec
        .files
        .iter()
        .filter(|f| f.required())
        .all(|f| dir.join(f.role.local_name()).is_file());
    complete.then_some(manifest)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Active {
    model: String,
    since: i64,
}

fn active_path() -> Result<PathBuf, String> {
    Ok(models_dir()?.join("active.json"))
}

/// The model semantic search uses, when one is turned on and still installed.
pub fn active_model() -> Option<&'static ModelSpec> {
    let raw = std::fs::read(active_path().ok()?).ok()?;
    let active: Active = serde_json::from_slice(&raw).ok()?;
    let spec = spec(&active.model).ok()?;
    if spec.kind != ModelKind::Embedding {
        return None;
    }
    installed(spec.id).map(|_| spec)
}

/// Whether semantic search runs in this program: a model is on and the embedder is built in.
pub fn search_active() -> Option<&'static ModelSpec> {
    if embedder_built() {
        active_model()
    } else {
        None
    }
}

/// Turns semantic search on with an installed model.
pub fn use_model(id: &str) -> Result<&'static ModelSpec, String> {
    let spec = spec(id)?;
    if spec.kind == ModelKind::Generative {
        return answer_model::use_answer_model(spec.id);
    }
    if installed(spec.id).is_none() {
        return Err(format!(
            "model '{}' is not installed; run `ax model pull {}` first",
            spec.id, spec.id
        ));
    }
    let path = active_path()?;
    write_atomic(
        &path,
        &serde_json::to_vec_pretty(&Active {
            model: spec.id.to_string(),
            since: now_ms(),
        })
        .map_err(|e| e.to_string())?,
    )?;
    Ok(spec)
}

/// Turns semantic search off; models stay on disk.
pub fn turn_off() -> Result<bool, String> {
    let path = active_path()?;
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot remove {}: {e}", path.display())),
    }
}

/// Deletes an installed model. Turns semantic search off when it was the active one.
pub fn remove(id: &str) -> Result<bool, String> {
    let spec = spec(id)?;
    if active_model().is_some_and(|m| m.id == spec.id) {
        turn_off()?;
    }
    if answer_model::selected().is_some_and(|m| m.id == spec.id) {
        answer_model::turn_off()?;
    }
    let dir = model_dir(spec.id)?;
    if !dir.exists() {
        return Ok(false);
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("cannot remove {}: {e}", dir.display()))?;
    Ok(true)
}

/// SHA-256 of a file, read in chunks.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::Digest;
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An error unless `path` has the checksum `expected`.
pub fn verify_file(path: &Path, expected: &str) -> Result<(), String> {
    let actual = sha256_file(path)?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "checksum mismatch for {}: expected {expected}, got {actual}",
            path.display()
        ))
    }
}

/// Copies a model from a folder the user picked (a USB stick, a share, a download made
/// elsewhere). Accepts our asset names and the upstream names, also in an `onnx/` subfolder,
/// and only files with the catalogue checksum.
pub fn import_from_folder(id: &str, folder: &Path) -> Result<Manifest, String> {
    let spec = spec(id)?;
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let dir = model_dir(spec.id)?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let mut sums = std::collections::BTreeMap::new();
    for file in &spec.files {
        let mut names: Vec<&str> = vec![file.asset, file.role.local_name()];
        names.extend(file.upstream.iter().copied());
        let mut candidates = Vec::new();
        for name in names {
            candidates.push(folder.join(name));
            candidates.push(folder.join("onnx").join(name));
            candidates.push(folder.join("gguf").join(name));
        }
        let mut found = None;
        let mut mismatches = Vec::new();
        for candidate in candidates.iter().filter(|c| c.is_file()) {
            match verify_file(candidate, file.sha256) {
                Ok(()) => {
                    found = Some(candidate.clone());
                    break;
                }
                Err(e) => mismatches.push(e),
            }
        }
        let Some(source) = found else {
            if !file.required() {
                continue;
            }
            return Err(if mismatches.is_empty() {
                format!(
                    "no {} file for {} in {} (looked for {}{})",
                    file.role.local_name(),
                    spec.id,
                    folder.display(),
                    file.asset,
                    file.upstream
                        .iter()
                        .map(|n| format!(", {n}"))
                        .collect::<String>()
                )
            } else {
                mismatches.join("; ")
            });
        };
        let target = dir.join(file.role.local_name());
        let part = dir.join(format!(".{}.part", file.role.local_name()));
        std::fs::copy(&source, &part)
            .map_err(|e| format!("cannot copy {}: {e}", source.display()))?;
        if let Err(e) = verify_file(&part, file.sha256) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        replace_file(&part, &target)?;
        sums.insert(file.role.local_name().to_string(), file.sha256.to_string());
    }
    let manifest = Manifest {
        id: spec.id.to_string(),
        source: format!("folder:{}", folder.display()),
        sha256: sums,
        installed_at: now_ms(),
    };
    write_manifest(&dir, &manifest)?;
    Ok(manifest)
}

pub(crate) fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<(), String> {
    write_atomic(
        &manifest_path(dir),
        &serde_json::to_vec_pretty(manifest).map_err(|e| e.to_string())?,
    )
}

/// Moves `from` over `to`. On Windows a rename onto an existing file fails, so the old one
/// goes first.
pub(crate) fn replace_file(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(to);
    std::fs::rename(from, to).map_err(|e| format!("cannot move into {}: {e}", to.display()))
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    replace_file(&tmp, path)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// One catalogue row as JSON, with its state on this computer.
pub fn model_json(spec: &ModelSpec) -> Value {
    let manifest = installed(spec.id);
    let active = match spec.kind {
        ModelKind::Embedding => active_model().is_some_and(|m| m.id == spec.id),
        ModelKind::Generative => answer_model::selected().is_some_and(|m| m.id == spec.id),
    };
    json!({
        "id": spec.id,
        "kind": spec.kind,
        "capabilities": spec.kind.capabilities(),
        "capabilityLabel": spec.kind.label(),
        "speed": spec.speed,
        "name": spec.name,
        "sizeBytes": spec.size_bytes(),
        "languages": spec.languages,
        "license": spec.license,
        "recommended": spec.recommended,
        "maxTokens": spec.max_tokens,
        "dims": spec.dims,
        "installed": manifest.is_some(),
        "active": active,
        "source": manifest.as_ref().map(|m| m.source.clone()),
        "installedAt": manifest.as_ref().map(|m| m.installed_at),
        "githubUrl": spec.main_file().github_url(),
    })
}

pub fn list_json() -> Value {
    json!({
        "models": catalog().iter().map(model_json).collect::<Vec<_>>(),
        "modelsDir": models_dir().ok().map(|d| d.display().to_string()),
        "embedderBuilt": embedder_built(),
        "answerBuilt": answer_model::built(),
        "answerModel": answer_model::selected().map(|m| m.id),
        "agentNote": AGENT_NOTE,
    })
}

/// What semantic search does now: off, downloading, or on with a model.
pub fn status_json() -> Value {
    let active = active_model();
    let downloads = download::all_progress();
    let state = if active.is_some() && embedder_built() {
        "on"
    } else if downloads.iter().any(|p| {
        matches!(
            p.phase,
            download::Phase::Downloading | download::Phase::Verifying
        )
    }) {
        "downloading"
    } else {
        "off"
    };
    json!({
        "state": state,
        "model": active.map(|m| m.id),
        "modelName": active.map(|m| m.name),
        "embedderBuilt": embedder_built(),
        "installed": catalog().iter().filter(|m| installed(m.id).is_some()).map(|m| m.id).collect::<Vec<_>>(),
        "downloads": downloads,
        "modelsDir": models_dir().ok().map(|d| d.display().to_string()),
        "answer": answer_model::status_json(),
        "note": if embedder_built() { Value::Null } else { json!("this ax is built without the semantic feature; search stays lexical") },
    })
}

/// Embeds texts with a model. Errors when the embedder is not built in.
pub fn embed_passages(spec: &'static ModelSpec, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
    #[cfg(feature = "neural-tract")]
    {
        let prefixed: Vec<String> = texts
            .iter()
            .map(|t| format!("{}{t}", spec.passage_prefix))
            .collect();
        embed::embed(spec, &prefixed)
    }
    #[cfg(not(feature = "neural-tract"))]
    {
        let _ = (spec, texts);
        Err("this ax is built without the semantic feature".into())
    }
}

pub fn embed_query(spec: &'static ModelSpec, query: &str) -> Result<Vec<f32>, String> {
    #[cfg(feature = "neural-tract")]
    {
        embed::embed(spec, &[format!("{}{query}", spec.query_prefix)])?
            .pop()
            .ok_or_else(|| "no vector".to_string())
    }
    #[cfg(not(feature = "neural-tract"))]
    {
        let _ = (spec, query);
        Err("this ax is built without the semantic feature".into())
    }
}

/// Serialises the tests that set `AX_MODELS_DIR`.
#[cfg(test)]
pub(crate) static MODELS_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn with_models_dir<T>(f: impl FnOnce(&Path) -> T) -> T {
        let _guard = MODELS_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var(MODELS_DIR_ENV, dir.path());
        let out = f(dir.path());
        std::env::remove_var(MODELS_DIR_ENV);
        out
    }

    #[test]
    fn catalogue_has_one_recommended_model_with_all_files() {
        for kind in [ModelKind::Embedding, ModelKind::Generative] {
            assert_eq!(
                catalog()
                    .iter()
                    .filter(|m| m.kind == kind && m.recommended)
                    .count(),
                1
            );
        }
        assert_eq!(recommended().id, "multilingual-e5-small");
        assert_eq!(
            recommended_of(ModelKind::Generative).id,
            "qwen2.5-1.5b-instruct"
        );
        for m in catalog() {
            match m.kind {
                ModelKind::Embedding => {
                    assert_eq!(m.dims, 384);
                    assert_eq!(m.main_file().role, FileRole::Model);
                }
                ModelKind::Generative => {
                    assert_eq!(m.main_file().role, FileRole::Weights);
                    assert!(m.main_file().asset.ends_with(".gguf"));
                    assert_eq!(m.license, "Apache-2.0");
                }
            }
            for f in &m.files {
                assert_eq!(f.sha256.len(), 64, "{}", f.asset);
                assert!(f.github_url().starts_with(GITHUB_RELEASE_BASE));
            }
            assert!(m.size_bytes() > 100_000_000);
        }
        assert!(spec("nope").unwrap_err().contains("multilingual-e5-small"));
        assert_eq!(recommended().query_prefix, "query: ");
    }

    /// Every file of every model (search and answer, tokenizers and licences included)
    /// downloads from Gary's GitHub release first; Hugging Face is only the fallback.
    #[test]
    fn every_catalogue_file_downloads_from_the_github_release_first() {
        const PREFIX: &str = "https://github.com/GaryWenneker/ax/releases/download/models-1/";
        assert_eq!(format!("{GITHUB_RELEASE_BASE}/"), PREFIX);
        let mut assets = std::collections::BTreeSet::new();
        for m in catalog() {
            for f in &m.files {
                let url = f.github_url();
                assert!(url.starts_with(PREFIX), "{} -> {url}", m.id);
                assert!(!url.contains("huggingface"), "{url}");
                assert!(
                    f.asset.starts_with(m.id),
                    "asset {} belongs to {}",
                    f.asset,
                    m.id
                );
                assert!(assets.insert(f.asset), "asset {} listed twice", f.asset);
                if let Some(fallback) = f.fallback_url {
                    assert!(
                        fallback.starts_with("https://huggingface.co/"),
                        "{fallback}"
                    );
                }
            }
        }
        assert_eq!(assets.len(), 12);
    }

    #[test]
    fn checksum_verify_accepts_only_the_right_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        std::fs::write(&path, b"abc").unwrap();
        // SHA-256 of "abc".
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_file(&path).unwrap(), good);
        verify_file(&path, good).unwrap();
        assert!(verify_file(&path, &"0".repeat(64))
            .unwrap_err()
            .contains("checksum mismatch"));
    }

    #[test]
    fn folder_import_refuses_wrong_files_and_keeps_nothing_active() {
        with_models_dir(|_| {
            let src = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(src.path().join("onnx")).unwrap();
            // Upstream names, wrong contents.
            std::fs::write(src.path().join("onnx/model_qint8_avx512_vnni.onnx"), b"x").unwrap();
            std::fs::write(src.path().join("onnx/tokenizer.json"), b"{}").unwrap();
            let err = import_from_folder("multilingual-e5-small", src.path()).unwrap_err();
            assert!(err.contains("checksum mismatch"), "{err}");
            assert!(installed("multilingual-e5-small").is_none());
            assert!(use_model("multilingual-e5-small").is_err());
            assert!(active_model().is_none());
            let err =
                import_from_folder("multilingual-e5-small", &src.path().join("none")).unwrap_err();
            assert!(err.contains("not a folder"));
        });
    }

    /// The real files, when this computer has them (CI does not).
    pub(crate) const LOCAL_MODELS: &str = "/Users/gary/io/ax-wt/models/up";

    #[test]
    fn folder_import_with_upstream_names_installs_and_turns_on() {
        let local = Path::new(LOCAL_MODELS);
        if !local.join("multilingual-e5-small-tokenizer.json").is_file() {
            eprintln!("skipped: {LOCAL_MODELS} not present");
            return;
        }
        with_models_dir(|models| {
            // Upstream layout: onnx/model_qint8_avx512_vnni.onnx + onnx/tokenizer.json, no license.
            let src = tempfile::tempdir().unwrap();
            let onnx = src.path().join("onnx");
            std::fs::create_dir_all(&onnx).unwrap();
            std::fs::copy(
                local.join("multilingual-e5-small-int8.onnx"),
                onnx.join("model_qint8_avx512_vnni.onnx"),
            )
            .unwrap();
            std::fs::copy(
                local.join("multilingual-e5-small-tokenizer.json"),
                onnx.join("tokenizer.json"),
            )
            .unwrap();
            let manifest = import_from_folder("multilingual-e5-small", src.path()).unwrap();
            assert_eq!(manifest.sha256.len(), 2);
            assert!(models.join("multilingual-e5-small/model.onnx").is_file());
            use_model("multilingual-e5-small").unwrap();
            assert_eq!(active_model().unwrap().id, "multilingual-e5-small");
            assert_eq!(status_json()["model"], "multilingual-e5-small");
            assert!(remove("multilingual-e5-small").unwrap());
            assert!(active_model().is_none());
        });
    }
}
