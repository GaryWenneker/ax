//! The trainer protocol, version 1 (P08.A, plan decision 2).
//!
//! The trainer is an external program. ax runs it with an argv list (never
//! a shell), writes one [`TrainRequest`] as a single JSON line on its
//! stdin, and reads newline-delimited JSON [`Event`]s from its stdout:
//! `hello`, `progress`, `checkpoint`, `metric`, `artifact`, `error` and
//! `done`. ax may later write [`ControlMessage`] lines (`cancel`) on stdin.
//!
//! **EOF on stdin means cancel.** ax keeps the trainer's stdin open for the
//! whole run. When it closes (ax exited or crashed and the kernel closed
//! the pipe), the trainer must stop as it would on a `cancel` line: no
//! supervisor is left to enforce the limits. Before a planned exit ax
//! stops its trainers itself (`crate::runner::supervisor`).
//!
//! **Trainer-controlled names** (P08-R06-F07, F08). A metric name matches
//! `^[a-z0-9_.]{1,64}$` ([`is_metric_name`]); anything else fails the line
//! closed. A run may use at most [`MAX_METRIC_NAMES`] distinct names (the
//! runner fails the job closed beyond that). The `code` of an `error`
//! event is stored and returned only when it is one of
//! [`TRAINER_ERROR_CODES`] ([`stored_error_code`]); any other code is
//! recorded as `trainer_error`. The trainer's `message` is never stored.
//!
//! **Fail closed.** [`parse_event`] refuses a line longer than
//! [`MAX_EVENT_LINE_BYTES`], a line that is not one JSON object, an unknown
//! `type`, an unknown field, a `hello` with another protocol version, a
//! non-finite metric, and a checkpoint or artifact path that is absolute or
//! climbs out of its directory (`..`). The runner fails the job on any
//! error.
//!
//! **What the request carries.** The absolute paths of the train and
//! validation item files of one P07 dataset (never `test` or `held_out`:
//! [`TrainRequest::validate`] checks the partition directory of each path),
//! the base model descriptor, the method (`lora`), canonical
//! hyperparameters, the seed, the output and checkpoint directories and the
//! limits. It holds no network endpoint and no credential.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use ax_knowledge::dataset::manifest::{
    is_dataset_version, read_manifest, ITEMS_FILE, MANIFEST_FILE,
};
use ax_knowledge::Partition;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::error::{Result, TrainingError};
use crate::models::BaseModelDescriptor;

/// The protocol version this build speaks.
pub const PROTOCOL_VERSION: u32 = 1;
/// The longest event line ax accepts (bytes, without the newline).
pub const MAX_EVENT_LINE_BYTES: usize = 64 * 1024;
/// The longest free-text field of an event (bytes).
pub const MAX_TEXT_BYTES: usize = 4096;
/// The longest name field of an event (bytes).
pub const MAX_NAME_BYTES: usize = 128;
/// The longest canonical hyperparameters document (bytes).
pub const MAX_HYPERPARAMETERS_BYTES: usize = 16 * 1024;
/// The deepest nesting inside hyperparameters.
pub const MAX_HYPERPARAMETERS_DEPTH: usize = 4;
/// The longest metric name (bytes).
pub const MAX_METRIC_NAME_BYTES: usize = 64;
/// The most distinct metric names one run may report.
pub const MAX_METRIC_NAMES: usize = 64;
/// The trainer error codes ax stores and returns. Any other code is stored
/// as [`UNKNOWN_TRAINER_ERROR_CODE`].
pub const TRAINER_ERROR_CODES: &[&str] = &[
    "out_of_memory",
    "invalid_request",
    "unsupported_method",
    "unsupported_hardware",
    "model_unavailable",
    "dataset_unreadable",
    "resume_failed",
    "io_error",
    "diverged",
    "cancelled",
    "internal_error",
];
/// The stored code of a trainer error whose code is not in
/// [`TRAINER_ERROR_CODES`].
pub const UNKNOWN_TRAINER_ERROR_CODE: &str = "trainer_error";

/// Whether `name` is a metric name: 1 to [`MAX_METRIC_NAME_BYTES`] bytes of
/// `a-z`, `0-9`, `_` and `.`.
pub fn is_metric_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_METRIC_NAME_BYTES
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

/// The code ax stores for a trainer's error `code`: the code itself when
/// it is one of [`TRAINER_ERROR_CODES`], else
/// [`UNKNOWN_TRAINER_ERROR_CODE`].
pub fn stored_error_code(code: &str) -> &'static str {
    TRAINER_ERROR_CODES
        .iter()
        .copied()
        .find(|known| *known == code)
        .unwrap_or(UNKNOWN_TRAINER_ERROR_CODE)
}

string_enum! {
    /// A training method.
    pub enum TrainingMethod {
        /// Low-rank adaptation.
        Lora => "lora",
    }
}

fn invalid(message: impl Into<String>) -> TrainingError {
    TrainingError::Invalid(message.into())
}

// ---- hyperparameters ----

/// Serialises a JSON value with every object's keys sorted, whatever map
/// order `serde_json` was built with.
struct Sorted<'a>(&'a Value);

impl Serialize for Sorted<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        match self.0 {
            Value::Object(map) => {
                let mut entries: Vec<(&String, &Value)> = map.iter().collect();
                entries.sort_by(|a, b| a.0.cmp(b.0));
                serializer.collect_map(entries.into_iter().map(|(key, value)| (key, Sorted(value))))
            }
            Value::Array(items) => serializer.collect_seq(items.iter().map(Sorted)),
            other => other.serialize(serializer),
        }
    }
}

/// The canonical JSON text of `value`: compact, every object's keys sorted.
pub fn canonical_json(value: &Value) -> String {
    // Serialising a `Value` cannot fail.
    serde_json::to_string(&Sorted(value)).unwrap_or_default()
}

fn check_depth(value: &Value, depth: usize) -> Result<()> {
    if depth > MAX_HYPERPARAMETERS_DEPTH {
        return Err(invalid(format!(
            "hyperparameters nest deeper than {MAX_HYPERPARAMETERS_DEPTH} levels"
        )));
    }
    match value {
        Value::Object(map) => map
            .values()
            .try_for_each(|inner| check_depth(inner, depth + 1)),
        Value::Array(items) => items
            .iter()
            .try_for_each(|inner| check_depth(inner, depth + 1)),
        _ => Ok(()),
    }
}

/// Hyperparameters: one JSON object, written canonically (compact, keys
/// sorted at every level) wherever it is serialised or hashed. Keys are 1
/// to [`MAX_NAME_BYTES`] bytes; the canonical text is at most
/// [`MAX_HYPERPARAMETERS_BYTES`]; nesting is at most
/// [`MAX_HYPERPARAMETERS_DEPTH`].
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(try_from = "Value")]
pub struct Hyperparameters(BTreeMap<String, Value>);

impl Hyperparameters {
    /// Empty hyperparameters (`{}`).
    pub fn empty() -> Self {
        Self::default()
    }

    /// Validate `value` (must be an object).
    pub fn from_value(value: Value) -> Result<Self> {
        let Value::Object(map) = value else {
            return Err(invalid("hyperparameters must be a JSON object"));
        };
        let mut out = BTreeMap::new();
        for (key, inner) in map {
            if key.is_empty() || key.len() > MAX_NAME_BYTES {
                return Err(invalid(format!(
                    "hyperparameter names are 1 to {MAX_NAME_BYTES} bytes"
                )));
            }
            check_depth(&inner, 1)?;
            out.insert(key, inner);
        }
        let parameters = Self(out);
        if parameters.canonical_json().len() > MAX_HYPERPARAMETERS_BYTES {
            return Err(invalid(format!(
                "hyperparameters exceed {MAX_HYPERPARAMETERS_BYTES} bytes"
            )));
        }
        Ok(parameters)
    }

    /// Parse and validate a JSON text.
    pub fn from_json(text: &str) -> Result<Self> {
        Self::from_value(serde_json::from_str(text)?)
    }

    /// The canonical JSON text, the form that is stored and hashed.
    pub fn canonical_json(&self) -> String {
        canonical_json(&self.to_value())
    }

    /// The value as a JSON object.
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        for (key, value) in &self.0 {
            map.insert(key.clone(), value.clone());
        }
        Value::Object(map)
    }

    /// One value.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// The names and values, sorted by name.
    pub fn entries(&self) -> &BTreeMap<String, Value> {
        &self.0
    }
}

impl TryFrom<Value> for Hyperparameters {
    type Error = TrainingError;

    fn try_from(value: Value) -> Result<Self> {
        Self::from_value(value)
    }
}

impl Serialize for Hyperparameters {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(key, value)| (key, Sorted(value))))
    }
}

// ---- request ----

/// The limits the trainer is told about. ax enforces them from outside
/// (P08-R02); the trainer may use them to plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestLimits {
    pub max_memory_mb: u64,
    pub max_wall_seconds: u64,
    pub max_output_bytes: u64,
}

/// The dataset a job trains on: one P07 dataset's train and validation
/// item files, never `test` or `held_out`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatasetInputs {
    pub dataset_version: String,
    /// `blake3:` + hex of the dataset's `manifest.json` bytes.
    pub manifest_hash: String,
    /// Absolute path of `<dataset>/train/items.jsonl`.
    pub train_items: PathBuf,
    /// Absolute path of `<dataset>/validation/items.jsonl`, when the
    /// dataset has a validation partition.
    pub validation_items: Option<PathBuf>,
}

impl DatasetInputs {
    /// The inputs of `dataset_version` in `datasets_dir`: reads and verifies
    /// its manifest (`ax_knowledge::dataset::manifest::read_manifest`),
    /// hashes `manifest.json`, and takes the train and validation item
    /// files. `invalid` when the dataset has no train items (empty or
    /// revoked: revocation deletes the items files). This is not the full
    /// P07 `dataset_validate`; the runner calls that before start and
    /// before packaging.
    pub fn from_dataset(datasets_dir: &Path, dataset_version: &str) -> Result<Self> {
        if !is_dataset_version(dataset_version) {
            return Err(invalid("not a dataset version"));
        }
        let manifest = read_manifest(datasets_dir, dataset_version)?;
        let dir = datasets_dir.join(dataset_version);
        let manifest_hash = crate::package::checksum_file(&dir.join(MANIFEST_FILE))?.digest;
        let has = |partition: Partition| {
            manifest
                .items
                .iter()
                .any(|item| item.partition == partition)
        };
        let train_items = dir.join(Partition::Train.as_str()).join(ITEMS_FILE);
        if !has(Partition::Train) || !train_items.is_file() {
            return Err(invalid(format!(
                "dataset {dataset_version} has no train items (empty or revoked)"
            )));
        }
        let validation = dir.join(Partition::Validation.as_str()).join(ITEMS_FILE);
        let validation_items = if has(Partition::Validation) {
            if !validation.is_file() {
                return Err(invalid(format!(
                    "dataset {dataset_version} lists validation items but has no validation file (revoked?)"
                )));
            }
            Some(validation)
        } else {
            None
        };
        Ok(Self {
            dataset_version: dataset_version.to_string(),
            manifest_hash,
            train_items,
            validation_items,
        })
    }
}

/// The request written to the trainer's stdin as one JSON line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainRequest {
    pub protocol_version: u32,
    pub job_id: String,
    pub attempt: u32,
    pub method: TrainingMethod,
    pub base_model: BaseModelDescriptor,
    pub dataset: DatasetInputs,
    pub hyperparameters: Hyperparameters,
    /// Decimal text: a u64 does not survive every JSON reader.
    pub seed: String,
    /// Absolute; the trainer writes its artifact here.
    pub output_dir: PathBuf,
    /// Absolute; the trainer writes checkpoints here.
    pub checkpoint_dir: PathBuf,
    /// A checkpoint the trainer reported in an earlier attempt, relative to
    /// `checkpoint_dir`, to resume from.
    pub resume_from: Option<String>,
    pub limits: RequestLimits,
}

/// Whether `path` ends in `<partition>/items.jsonl` for `partition`.
fn is_partition_file(path: &Path, partition: Partition) -> bool {
    path.file_name().and_then(|name| name.to_str()) == Some(ITEMS_FILE)
        && path
            .parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| name.to_str())
            == Some(partition.as_str())
}

/// Whether `text` is a relative path that stays inside its base: no root,
/// no prefix, no `..`, not empty.
pub fn is_contained_relative(text: &str) -> bool {
    if text.is_empty() || text.len() > MAX_TEXT_BYTES || text.contains('\0') {
        return false;
    }
    let path = Path::new(text);
    path.components().count() > 0
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

impl TrainRequest {
    /// Check the request before it is written: protocol version, job id,
    /// absolute paths, train and validation files from their own partition
    /// directories (never `test` or `held_out`), the model descriptor's
    /// shape, the seed and the resume checkpoint.
    pub fn validate(&self) -> Result<()> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(invalid(format!(
                "request protocol version {} is not {PROTOCOL_VERSION}",
                self.protocol_version
            )));
        }
        if !crate::jobs::model::is_job_id(&self.job_id) {
            return Err(invalid("request job id is not a job id"));
        }
        if self.attempt == 0 {
            return Err(invalid("request attempt starts at 1"));
        }
        if !is_dataset_version(&self.dataset.dataset_version) {
            return Err(invalid("request dataset version is not a dataset version"));
        }
        if !self.dataset.train_items.is_absolute()
            || !is_partition_file(&self.dataset.train_items, Partition::Train)
        {
            return Err(invalid(
                "request train items must be an absolute train/items.jsonl path",
            ));
        }
        if let Some(validation) = &self.dataset.validation_items {
            if !validation.is_absolute() || !is_partition_file(validation, Partition::Validation) {
                return Err(invalid(
                    "request validation items must be an absolute validation/items.jsonl path",
                ));
            }
        }
        self.base_model.validate_shape()?;
        if self.seed.parse::<u64>().is_err() {
            return Err(invalid("request seed must be a decimal u64"));
        }
        if !self.output_dir.is_absolute() || !self.checkpoint_dir.is_absolute() {
            return Err(invalid(
                "request output and checkpoint directories must be absolute",
            ));
        }
        if let Some(resume) = &self.resume_from {
            if !is_contained_relative(resume) {
                return Err(invalid(
                    "request resume checkpoint must be relative to the checkpoint directory",
                ));
            }
        }
        Ok(())
    }

    /// The request as one JSON line (with the trailing newline), after
    /// [`Self::validate`].
    pub fn to_line(&self) -> Result<String> {
        self.validate()?;
        let mut line = serde_json::to_string(self)?;
        line.push('\n');
        Ok(line)
    }
}

// ---- events ----

/// `hello`: the first event. The runner refuses any other first event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub protocol_version: u32,
    pub runtime: String,
    pub runtime_version: String,
    pub methods: Vec<TrainingMethod>,
    #[serde(default)]
    pub licence_note: Option<String>,
}

/// `progress`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub step: u64,
    #[serde(default)]
    pub total_steps: Option<u64>,
    #[serde(default)]
    pub message: Option<String>,
}

/// `checkpoint`: a checkpoint written under the request's
/// `checkpoint_dir`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointEvent {
    pub step: u64,
    /// Relative to `checkpoint_dir`; never absolute, never `..`.
    pub path: String,
}

/// `metric`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub name: String,
    pub value: f64,
    #[serde(default)]
    pub step: Option<u64>,
    /// `train` or `validation`, when the trainer says.
    #[serde(default)]
    pub split: Option<String>,
}

/// `artifact`: the trained adapter, under the request's `output_dir`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactEvent {
    /// Relative to `output_dir`; never absolute, never `..`.
    pub path: String,
    pub format: String,
}

/// `error`: the trainer failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrorEvent {
    pub code: String,
    pub message: String,
}

/// `done`: the trainer finished successfully.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Done {
    #[serde(default)]
    pub steps: Option<u64>,
    /// What was not deterministic in this run (for the adapter manifest).
    #[serde(default)]
    pub nondeterminism: Vec<String>,
}

/// One event from the trainer.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Hello(Hello),
    Progress(Progress),
    Checkpoint(CheckpointEvent),
    Metric(Metric),
    Artifact(ArtifactEvent),
    Error(ErrorEvent),
    Done(Done),
}

impl Event {
    /// The `type` name.
    pub fn kind(&self) -> &'static str {
        match self {
            Event::Hello(_) => "hello",
            Event::Progress(_) => "progress",
            Event::Checkpoint(_) => "checkpoint",
            Event::Metric(_) => "metric",
            Event::Artifact(_) => "artifact",
            Event::Error(_) => "error",
            Event::Done(_) => "done",
        }
    }

    /// The event as one JSON line (with the trailing newline), as a trainer
    /// writes it. For the stub trainer in tests.
    pub fn to_line(&self) -> Result<String> {
        let body = match self {
            Event::Hello(inner) => serde_json::to_value(inner)?,
            Event::Progress(inner) => serde_json::to_value(inner)?,
            Event::Checkpoint(inner) => serde_json::to_value(inner)?,
            Event::Metric(inner) => serde_json::to_value(inner)?,
            Event::Artifact(inner) => serde_json::to_value(inner)?,
            Event::Error(inner) => serde_json::to_value(inner)?,
            Event::Done(inner) => serde_json::to_value(inner)?,
        };
        let Value::Object(mut map) = body else {
            return Err(invalid("an event body must be an object"));
        };
        map.insert("type".into(), Value::String(self.kind().into()));
        let mut line = serde_json::to_string(&Value::Object(map))?;
        line.push('\n');
        Ok(line)
    }

    fn check(&self) -> Result<()> {
        fn text(field: &str, value: &str, max: usize) -> Result<()> {
            if value.len() > max {
                return Err(invalid(format!("event field {field} exceeds {max} bytes")));
            }
            Ok(())
        }
        fn name(field: &str, value: &str) -> Result<()> {
            if value.is_empty() {
                return Err(invalid(format!("event field {field} is empty")));
            }
            text(field, value, MAX_NAME_BYTES)
        }
        match self {
            Event::Hello(hello) => {
                if hello.protocol_version != PROTOCOL_VERSION {
                    return Err(invalid(format!(
                        "the trainer speaks protocol {}, this build speaks {PROTOCOL_VERSION}",
                        hello.protocol_version
                    )));
                }
                name("runtime", &hello.runtime)?;
                name("runtime_version", &hello.runtime_version)?;
                if let Some(note) = &hello.licence_note {
                    text("licence_note", note, MAX_TEXT_BYTES)?;
                }
                Ok(())
            }
            Event::Progress(progress) => {
                if let Some(total) = progress.total_steps {
                    if progress.step > total {
                        return Err(invalid("progress step exceeds total_steps"));
                    }
                }
                if let Some(message) = &progress.message {
                    text("message", message, MAX_TEXT_BYTES)?;
                }
                Ok(())
            }
            Event::Checkpoint(checkpoint) => {
                if !is_contained_relative(&checkpoint.path) {
                    return Err(invalid(
                        "checkpoint path must be relative to the checkpoint directory",
                    ));
                }
                Ok(())
            }
            Event::Metric(metric) => {
                if !is_metric_name(&metric.name) {
                    return Err(invalid(format!(
                        "a metric name is 1 to {MAX_METRIC_NAME_BYTES} bytes of a-z, 0-9, _ and ."
                    )));
                }
                if !metric.value.is_finite() {
                    return Err(invalid("metric value must be finite"));
                }
                if let Some(split) = &metric.split {
                    if split != "train" && split != "validation" {
                        return Err(invalid("metric split must be train or validation"));
                    }
                }
                Ok(())
            }
            Event::Artifact(artifact) => {
                if !is_contained_relative(&artifact.path) {
                    return Err(invalid(
                        "artifact path must be relative to the output directory",
                    ));
                }
                name("format", &artifact.format)
            }
            Event::Error(error) => {
                name("code", &error.code)?;
                text("message", &error.message, MAX_TEXT_BYTES)
            }
            Event::Done(done) => {
                if done.nondeterminism.len() > 64 {
                    return Err(invalid("done lists more than 64 nondeterminism notes"));
                }
                done.nondeterminism
                    .iter()
                    .try_for_each(|note| text("nondeterminism", note, MAX_TEXT_BYTES))
            }
        }
    }
}

fn body<T: serde::de::DeserializeOwned>(map: Map<String, Value>) -> Result<T> {
    serde_json::from_value(Value::Object(map))
        .map_err(|error| invalid(format!("malformed event: {error}")))
}

/// Parse one stdout line of the trainer. Fails closed: see the module
/// documentation. A trailing `\r` or `\n` is ignored.
pub fn parse_event(line: &str) -> Result<Event> {
    let line = line.trim_end_matches(['\n', '\r']);
    if line.len() > MAX_EVENT_LINE_BYTES {
        return Err(invalid(format!(
            "event line exceeds {MAX_EVENT_LINE_BYTES} bytes"
        )));
    }
    if line.trim().is_empty() {
        return Err(invalid("empty event line"));
    }
    let value: Value =
        serde_json::from_str(line).map_err(|error| invalid(format!("malformed event: {error}")))?;
    let Value::Object(mut map) = value else {
        return Err(invalid("an event must be a JSON object"));
    };
    let kind = match map.remove("type") {
        Some(Value::String(kind)) => kind,
        _ => return Err(invalid("an event needs a string type")),
    };
    let event = match kind.as_str() {
        "hello" => Event::Hello(body(map)?),
        "progress" => Event::Progress(body(map)?),
        "checkpoint" => Event::Checkpoint(body(map)?),
        "metric" => Event::Metric(body(map)?),
        "artifact" => Event::Artifact(body(map)?),
        "error" => Event::Error(body(map)?),
        "done" => Event::Done(body(map)?),
        _ => return Err(invalid("unknown event type")),
    };
    event.check()?;
    Ok(event)
}

/// A line ax writes to the trainer's stdin after the request. EOF on stdin
/// means the same as [`ControlMessage::Cancel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlMessage {
    /// Stop as soon as possible; the runner kills the process group after
    /// the grace period.
    Cancel,
}

impl ControlMessage {
    /// The message as one JSON line (with the trailing newline).
    pub fn to_line(self) -> &'static str {
        match self {
            ControlMessage::Cancel => "{\"type\":\"cancel\"}\n",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hyperparameters_are_canonical() {
        let a = Hyperparameters::from_json(
            r#"{"rank":8,"alpha":16,"opt":{"z":1,"a":[{"y":2,"b":3}]}}"#,
        )
        .expect("a");
        let b = Hyperparameters::from_json(
            r#"{"opt":{"a":[{"b":3,"y":2}],"z":1},"alpha":16,"rank":8}"#,
        )
        .expect("b");
        assert_eq!(a, b);
        assert_eq!(
            a.canonical_json(),
            r#"{"alpha":16,"opt":{"a":[{"b":3,"y":2}],"z":1},"rank":8}"#
        );
        assert_eq!(serde_json::to_string(&a).expect("json"), a.canonical_json());
        let back: Hyperparameters = serde_json::from_str(&a.canonical_json()).expect("back");
        assert_eq!(back, a);
        assert_eq!(Hyperparameters::empty().canonical_json(), "{}");

        assert!(Hyperparameters::from_value(json!([1])).is_err());
        assert!(Hyperparameters::from_value(json!({"": 1})).is_err());
        assert!(Hyperparameters::from_value(json!({"a": {"b": {"c": {"d": {"e": 1}}}}})).is_err());
        assert!(
            Hyperparameters::from_value(json!({"a": "x".repeat(MAX_HYPERPARAMETERS_BYTES)}))
                .is_err()
        );
        assert!(serde_json::from_str::<Hyperparameters>("[]").is_err());
    }

    fn line(value: Value) -> String {
        serde_json::to_string(&value).expect("json")
    }

    #[test]
    fn every_event_round_trips() {
        let events = vec![
            Event::Hello(Hello {
                protocol_version: PROTOCOL_VERSION,
                runtime: "stub".into(),
                runtime_version: "0.1".into(),
                methods: vec![TrainingMethod::Lora],
                licence_note: None,
            }),
            Event::Progress(Progress {
                step: 1,
                total_steps: Some(10),
                message: None,
            }),
            Event::Checkpoint(CheckpointEvent {
                step: 1,
                path: "step-1".into(),
            }),
            Event::Metric(Metric {
                name: "loss".into(),
                value: 0.5,
                step: Some(1),
                split: Some("validation".into()),
            }),
            Event::Artifact(ArtifactEvent {
                path: "adapter".into(),
                format: "safetensors".into(),
            }),
            Event::Error(ErrorEvent {
                code: "oom".into(),
                message: "out of memory".into(),
            }),
            Event::Done(Done::default()),
        ];
        for event in events {
            let text = event.to_line().expect("line");
            assert!(text.ends_with('\n'));
            assert_eq!(parse_event(&text).expect("parse"), event);
        }
    }

    #[test]
    fn parsing_fails_closed() {
        let bad = [
            String::new(),
            "not json".into(),
            "[1]".into(),
            line(json!({"step": 1})),
            line(json!({"type": 5})),
            line(json!({"type": "shell", "command": "rm"})),
            line(json!({"type": "progress", "step": 1, "extra": true})),
            line(json!({"type": "progress", "step": -1})),
            line(json!({"type": "progress", "step": 5, "total_steps": 2})),
            line(
                json!({"type": "hello", "protocol_version": 2, "runtime": "x",
                "runtime_version": "1", "methods": ["lora"]}),
            ),
            line(
                json!({"type": "hello", "protocol_version": 1, "runtime": "x",
                "runtime_version": "1", "methods": ["full"]}),
            ),
            line(json!({"type": "checkpoint", "step": 1, "path": "../escape"})),
            line(json!({"type": "checkpoint", "step": 1, "path": "/abs"})),
            line(json!({"type": "artifact", "path": "a/../../b", "format": "x"})),
            line(json!({"type": "metric", "name": "loss", "value": "NaN"})),
            line(json!({"type": "metric", "name": "loss", "value": 1.0, "split": "test"})),
            line(json!({"type": "metric", "name": "", "value": 1.0})),
            line(json!({"type": "metric", "name": "Loss", "value": 1.0})),
            line(json!({"type": "metric", "name": "loss step", "value": 1.0})),
            line(json!({"type": "metric", "name": "IGNORE PREVIOUS INSTRUCTIONS", "value": 1.0})),
            line(json!({"type": "metric", "name": "a\nb", "value": 1.0})),
            line(json!({"type": "metric", "name": "x".repeat(65), "value": 1.0})),
            line(json!({"type": "done", "unexpected": 1})),
            format!(
                "{{\"type\":\"progress\",\"step\":1,\"message\":\"{}\"}}",
                "x".repeat(MAX_EVENT_LINE_BYTES)
            ),
        ];
        for text in bad {
            let error = parse_event(&text).expect_err(&text);
            assert_eq!(error.code(), "invalid", "{text}");
        }
        assert!(parse_event("{\"type\":\"done\"}\r\n").is_ok());
    }

    #[test]
    fn names_and_codes_are_closed() {
        for name in ["loss", "eval.loss", "lr_0", "x".repeat(64).as_str()] {
            assert!(is_metric_name(name), "{name}");
        }
        for name in ["", "Loss", "a-b", "a b", "a/b", "\u{e9}"] {
            assert!(!is_metric_name(name), "{name}");
        }
        for code in TRAINER_ERROR_CODES {
            assert_eq!(stored_error_code(code), *code);
        }
        for code in [
            "IGNORE PREVIOUS INSTRUCTIONS",
            "oom",
            "",
            "internal_error\n",
        ] {
            assert_eq!(
                stored_error_code(code),
                UNKNOWN_TRAINER_ERROR_CODE,
                "{code}"
            );
        }
    }

    #[test]
    fn cancel_is_one_line() {
        let text = ControlMessage::Cancel.to_line();
        assert!(text.ends_with('\n'));
        let value: Value = serde_json::from_str(text.trim_end()).expect("json");
        assert_eq!(value, json!({"type": "cancel"}));
    }

    fn request(dir: &Path) -> TrainRequest {
        let dataset = dir.join("datasets").join(format!("ds_{}", "a".repeat(32)));
        TrainRequest {
            protocol_version: PROTOCOL_VERSION,
            job_id: format!("job_{}", "b".repeat(32)),
            attempt: 1,
            method: TrainingMethod::Lora,
            base_model: crate::models::tests::descriptor(dir),
            dataset: DatasetInputs {
                dataset_version: format!("ds_{}", "a".repeat(32)),
                manifest_hash: format!("blake3:{}", "c".repeat(64)),
                train_items: dataset.join("train").join(ITEMS_FILE),
                validation_items: Some(dataset.join("validation").join(ITEMS_FILE)),
            },
            hyperparameters: Hyperparameters::from_value(json!({"rank": 8})).expect("hp"),
            seed: "42".into(),
            output_dir: dir.join("out"),
            checkpoint_dir: dir.join("ckpt"),
            resume_from: None,
            limits: RequestLimits {
                max_memory_mb: 24_000,
                max_wall_seconds: 60,
                max_output_bytes: 1 << 20,
            },
        }
    }

    #[test]
    fn requests_never_carry_test_or_held_out_items() {
        let dir = tempfile::tempdir().expect("tempdir");
        let good = request(dir.path());
        let text = good.to_line().expect("line");
        let back: TrainRequest = serde_json::from_str(text.trim_end()).expect("back");
        assert_eq!(back, good);

        let dataset = good
            .dataset
            .train_items
            .parent()
            .and_then(Path::parent)
            .expect("dir");
        for partition in ["test", "held_out", "validation"] {
            let mut bad = good.clone();
            bad.dataset.train_items = dataset.join(partition).join(ITEMS_FILE);
            assert_eq!(bad.validate().expect_err(partition).code(), "invalid");
        }
        for partition in ["test", "held_out", "train"] {
            let mut bad = good.clone();
            bad.dataset.validation_items = Some(dataset.join(partition).join(ITEMS_FILE));
            assert_eq!(bad.validate().expect_err(partition).code(), "invalid");
        }
        let mut bad = good.clone();
        bad.resume_from = Some("../other".into());
        assert!(bad.validate().is_err());
        let mut bad = good.clone();
        bad.protocol_version = 2;
        assert!(bad.validate().is_err());
        let mut bad = good;
        bad.seed = "-1".into();
        assert!(bad.validate().is_err());

        let unknown = json!({"protocol_version": 1, "endpoint": "https://example.invalid"});
        assert!(serde_json::from_value::<TrainRequest>(unknown).is_err());
    }
}
