//! P14 artifact boundary scenarios (AX-SPEC-INTELLIGENCE-001 P14.C, G, H;
//! plan decision 9, findings F07 and F08; round P14-R09).
//!
//! The artifacts are exactly what the stub trainer
//! (`tests/support/stub_trainer.rs`) writes into a job's output directory:
//! `adapter.bin`, a `safetensors` file whose header is a JSON document, or a
//! protocol-4 pickle in the `pickle_as_safetensors` mode. They are packaged
//! with `package_adapter`, the runner's only packaging entry, under a job
//! directory laid out as the runner lays it out
//! (`<learned-memory>/<project>/jobs/<job id>/output/`). No trainer process
//! runs here; `p08_scenarios.rs` runs the stub end to end
//! (`a_pickle_labelled_safetensors_fails_packaging`).
//!
//! - P14-AC03 (model-free analogue): a mislabelled or truncated artifact is
//!   never packaged; an artifact tampered with or truncated after packaging
//!   is refused on read; a revoked adapter is refused on read.
//! - P14-AC01: a project's adapter is never marked, found or validated
//!   through another project's dataset.
//!
//! Loading an adapter, inference and model rollback are NOT_APPLICABLE: no
//! loader and no model exist (OD-26).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ax_knowledge::{KeySource, Locations, ProjectKey};
use ax_training::jobs::store::{JOBS_DIR, OUTPUT_DIR};
use ax_training::models::{BaseModelDescriptor, ModelFormat};
use ax_training::package::{
    check_artifact_content, is_adapter_revoked, package_adapter, read_adapter_manifest,
    AdapterInput, AdapterManifest, ADAPTER_MANIFEST_FILE, REVOCATION_FILE,
};
use ax_training::protocol::{Hyperparameters, TrainingMethod};
use ax_training::service::revoke_adapters_in;
use serde_json::{json, Value};
use tempfile::TempDir;

const ARTIFACT: &str = "adapter.bin";
/// What the stub's `pickle_as_safetensors` mode writes.
const PICKLE: &[u8] = b"\x80\x04\x95\x10\x00\x00\x00\x00\x00\x00\x00}\x94.";
const ZIP: &[u8] = b"PK\x03\x04\x14\x00\x00\x00\x08\x00";
const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";

/// The stub's `ok` artifact: the header length, then a JSON document.
fn stub_safetensors(marker: &str) -> Vec<u8> {
    let header =
        json!({ "request": { "marker": marker }, "env_names": [], "tmpdir": null }).to_string();
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    bytes
}

fn dataset(c: char) -> String {
    format!("ds_{}", c.to_string().repeat(32))
}

fn job(c: char) -> String {
    format!("job_{}", c.to_string().repeat(32))
}

/// Two projects' learned-memory folders under one temporary home.
struct Home {
    dir: TempDir,
    locations: Locations,
}

fn home() -> Home {
    let dir = tempfile::tempdir().expect("tempdir");
    let locations = Locations {
        machine_config: None,
        learned_memory_root: Some(dir.path().join("home").join("learned-memory")),
    };
    std::fs::create_dir_all(dir.path().join("models").join("base")).expect("model dir");
    Home { dir, locations }
}

fn key(name: &str) -> ProjectKey {
    ProjectKey::new(name, KeySource::Replication, None).expect("key")
}

impl Home {
    fn descriptor(&self) -> BaseModelDescriptor {
        BaseModelDescriptor {
            id: "stub/base".into(),
            revision: REVISION.into(),
            licence: "apache-2.0".into(),
            path: self.dir.path().join("models").join("base"),
            parameters: 1_000,
            format: ModelFormat::Safetensors,
        }
    }

    /// The output directory of `job_id` of `project`, created.
    fn output(&self, project: &ProjectKey, job_id: &str) -> PathBuf {
        let output = self
            .locations
            .learned_memory_root
            .as_ref()
            .expect("root")
            .join(project.directory_name())
            .join(JOBS_DIR)
            .join(job_id)
            .join(OUTPUT_DIR);
        std::fs::create_dir_all(&output).expect("output dir");
        output
    }

    /// The runner's packaging input for an artifact the stub wrote.
    fn input(
        &self,
        project: &ProjectKey,
        job_id: &str,
        dataset_version: &str,
        bytes: &[u8],
        format: &str,
    ) -> AdapterInput {
        let artifact = self.output(project, job_id).join(ARTIFACT);
        std::fs::write(&artifact, bytes).expect("artifact");
        AdapterInput {
            project_key: project.key.clone(),
            job_id: job_id.to_string(),
            attempt: 1,
            base_model: self.descriptor(),
            method: TrainingMethod::Lora,
            runtime_name: "ax-training-stub".into(),
            runtime_version: "0.1.0".into(),
            dataset_version: dataset_version.to_string(),
            dataset_manifest_hash: format!("blake3:{}", "c".repeat(64)),
            hyperparameters: Hyperparameters::from_value(json!({ "rank": 8 })).expect("hp"),
            seed: 7,
            metrics: BTreeMap::from([("loss".to_string(), 0.25)]),
            artifact_path: artifact,
            artifact_format: format.to_string(),
            created_at_ms: 1_800_000_000_000,
            nondeterminism: Vec::new(),
        }
    }

    /// A packaged draft adapter of `project` on `dataset_version`.
    fn adapter(&self, project: &ProjectKey, job_id: &str, dataset_version: &str) -> PathBuf {
        let input = self.input(
            project,
            job_id,
            dataset_version,
            &stub_safetensors(job_id),
            "safetensors",
        );
        let (_, path) = package_adapter(&input).expect("package");
        path.parent().expect("output dir").to_path_buf()
    }
}

fn manifest_written(output: &Path) -> bool {
    output.join(ADAPTER_MANIFEST_FILE).exists()
}

fn read_code(output: &Path) -> &'static str {
    read_adapter_manifest(output)
        .map(|_: AdapterManifest| "ok")
        .unwrap_or_else(|error| error.code())
}

/// A mislabelled or truncated stub artifact is refused before the manifest
/// is written, so the job fails as `packaging_failed` and no adapter exists.
#[test]
fn mislabelled_or_truncated_stub_output_is_never_packaged() {
    let home = home();
    let project = key("proj-a");
    let valid = stub_safetensors("valid");
    let mut truncated = valid.clone();
    truncated.truncate(valid.len() - 5);
    let cases: [(char, &[u8], &str); 6] = [
        ('1', PICKLE, "safetensors"),
        ('2', ZIP, "safetensors"),
        ('3', PICKLE, "gguf"),
        ('4', &truncated, "safetensors"),
        ('5', &valid[..6], "safetensors"),
        ('6', b"", "safetensors"),
    ];
    for (n, bytes, format) in cases {
        let job_id = job(n);
        let input = home.input(&project, &job_id, &dataset('a'), bytes, format);
        let error = package_adapter(&input).expect_err("refused");
        assert_eq!(error.code(), "invalid", "case {n}: {error:?}");
        assert!(
            check_artifact_content(&input.artifact_path, format).is_err(),
            "case {n}"
        );
        let output = home.output(&project, &job_id);
        assert!(!manifest_written(&output), "case {n}: no manifest");
        assert_eq!(read_code(&output), "not_found", "case {n}");
    }
    // The executable payloads are named as such, never by their content.
    let input = home.input(&project, &job('7'), &dataset('a'), PICKLE, "safetensors");
    let text = format!("{:?}", package_adapter(&input).expect_err("pickle"));
    assert!(text.contains("executable payload"), "{text}");

    // The control: the stub's valid artifact packages and reads back.
    let output = home.adapter(&project, &job('8'), &dataset('a'));
    assert_eq!(read_code(&output), "ok");
}

/// After packaging, any change to the artifact (truncation, a flipped
/// byte, a replacement by a pickle) or to the manifest is refused on read.
#[test]
fn tampered_or_truncated_after_packaging_is_refused_on_read() {
    let home = home();
    let project = key("proj-a");
    let output = home.adapter(&project, &job('a'), &dataset('a'));
    let artifact = output.join(ARTIFACT);
    let original = std::fs::read(&artifact).expect("artifact");
    assert_eq!(read_code(&output), "ok");

    let mut truncated = original.clone();
    truncated.truncate(original.len() - 1);
    let mut flipped = original.clone();
    let last = flipped.len() - 2;
    flipped[last] ^= 0x01;
    for (name, bytes) in [
        ("truncated", truncated),
        ("flipped", flipped),
        ("pickle", PICKLE.to_vec()),
        ("empty", Vec::new()),
    ] {
        std::fs::write(&artifact, &bytes).expect("tamper");
        assert_eq!(read_code(&output), "invalid", "{name}");
    }
    std::fs::write(&artifact, &original).expect("restore");
    assert_eq!(read_code(&output), "ok");

    // The manifest names its project, dataset and artifact; changing any
    // of them no longer matches the adapter id.
    let path = output.join(ADAPTER_MANIFEST_FILE);
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(&path).expect("manifest")).expect("json");
    let edits: [(&str, Value); 4] = [
        ("project_key", json!("proj-b")),
        (
            "dataset",
            json!({ "dataset_version": dataset('b'), "manifest_hash": format!("blake3:{}", "c".repeat(64)) }),
        ),
        ("may_transfer", json!(true)),
        ("state", json!("active")),
    ];
    for (field, value) in edits {
        let mut edited = manifest.clone();
        edited[field] = value;
        std::fs::write(&path, serde_json::to_vec(&edited).expect("json")).expect("edit");
        assert_eq!(read_code(&output), "invalid", "{field}");
    }
    std::fs::write(&path, serde_json::to_vec(&manifest).expect("json")).expect("restore");
    assert_eq!(read_code(&output), "ok");
}

/// Revocation follows the project and the dataset: another project's
/// dataset version marks nothing, a dry run writes nothing, a revoked
/// adapter is refused on read with `revoked`, and the marker is written
/// once. Another project's adapter on its own dataset is untouched.
#[test]
fn revocation_stays_inside_the_project_and_its_dataset() {
    let home = home();
    let (a, b) = (key("proj-a"), key("proj-b"));
    let adapter_a = home.adapter(&a, &job('a'), &dataset('a'));
    let adapter_b = home.adapter(&b, &job('b'), &dataset('b'));
    // Both projects even trained on a dataset of the same version name:
    // each project's revocation reaches only its own adapter.
    let shared_a = home.adapter(&a, &job('c'), &dataset('e'));
    let shared_b = home.adapter(&b, &job('d'), &dataset('e'));
    let id_of = |output: &Path| read_adapter_manifest(output).expect("manifest").adapter_id;
    let (id_a, id_shared_a) = (id_of(&adapter_a), id_of(&shared_a));

    // Project B revoking project A's dataset reaches nothing.
    let report = revoke_adapters_in(&home.locations, &b, &BTreeSet::from([dataset('a')]), false)
        .expect("revoke");
    assert!(report.revoked.is_empty(), "{report:?}");
    assert_eq!(read_code(&adapter_a), "ok");

    // A dry run names A's adapter and writes nothing.
    let dry = revoke_adapters_in(&home.locations, &a, &BTreeSet::from([dataset('a')]), true)
        .expect("dry run");
    assert_eq!(dry.revoked, vec![id_a.clone()]);
    assert!(dry.dry_run);
    assert!(!is_adapter_revoked(&adapter_a));
    assert_eq!(read_code(&adapter_a), "ok");

    // The real run marks exactly that adapter.
    let report = revoke_adapters_in(&home.locations, &a, &BTreeSet::from([dataset('a')]), false)
        .expect("revoke");
    assert_eq!(report.revoked, vec![id_a.clone()]);
    assert!(adapter_a.join(REVOCATION_FILE).is_file());
    assert_eq!(read_code(&adapter_a), "revoked");
    let marker: Value =
        serde_json::from_slice(&std::fs::read(adapter_a.join(REVOCATION_FILE)).expect("marker"))
            .expect("json");
    assert_eq!(marker["adapter_id"], id_a.as_str());
    assert_eq!(marker["reason"], "dataset_revoked");
    assert_eq!(marker["dataset_version"], dataset('a').as_str());
    for untouched in [&adapter_b, &shared_a, &shared_b] {
        assert_eq!(read_code(untouched), "ok");
    }

    // Written once: a second run counts it as already revoked.
    let again = revoke_adapters_in(&home.locations, &a, &BTreeSet::from([dataset('a')]), false)
        .expect("again");
    assert!(again.revoked.is_empty());
    assert_eq!(again.already_revoked, 1);

    // A shared version name: A's revocation marks A's adapter only.
    let shared = revoke_adapters_in(&home.locations, &a, &BTreeSet::from([dataset('e')]), false)
        .expect("shared");
    assert_eq!(shared.revoked, vec![id_shared_a]);
    assert_eq!(read_code(&shared_a), "revoked");
    assert_eq!(read_code(&shared_b), "ok");
    assert_eq!(read_code(&adapter_b), "ok");

    // A marker cannot be undone by deleting the artifact or rewriting it:
    // the read refuses before it looks at the artifact.
    std::fs::remove_file(adapter_a.join(ARTIFACT)).expect("remove artifact");
    assert_eq!(read_code(&adapter_a), "revoked");
}
