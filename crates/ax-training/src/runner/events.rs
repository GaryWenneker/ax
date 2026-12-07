//! Event sequencing and path containment (plan decision 2, P08.E).
//!
//! [`Sequencer`] enforces the order of the trainer's events on top of the
//! per-line checks of [`crate::protocol::parse_event`]:
//!
//! - the first event is `hello` (protocol major version checked by the
//!   parser), and its `methods` include the requested method;
//! - there is exactly one `hello` and at most one `artifact`;
//! - `done` needs an earlier `artifact`;
//! - nothing may follow `done` or `error`;
//! - at most [`crate::protocol::MAX_METRIC_NAMES`] distinct metric names
//!   (P08-R06-F08).
//!
//! Every violation is a protocol error, and the runner fails the job
//! closed (`protocol_error`). [`resolve_contained`] checks that a
//! checkpoint or artifact path the trainer reported is relative, exists,
//! is not a symbolic link and resolves inside its directory.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::protocol::{
    is_contained_relative, ArtifactEvent, CheckpointEvent, Done, ErrorEvent, Event, Hello, Metric,
    Progress, TrainingMethod,
};

/// What an accepted event asks the runner to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Hello(Hello),
    Progress(Progress),
    Checkpoint(CheckpointEvent),
    Metric(Metric),
    /// The artifact is recorded; it is checked and packaged after `done`.
    Artifact(ArtifactEvent),
    Done(Done),
    Error(ErrorEvent),
}

/// The order rules of one trainer run. Pure: no I/O.
#[derive(Debug, Clone)]
pub struct Sequencer {
    method: TrainingMethod,
    hello: Option<Hello>,
    artifact: Option<ArtifactEvent>,
    done: Option<Done>,
    error: Option<ErrorEvent>,
    events: u64,
    metric_names: BTreeSet<String>,
}

impl Sequencer {
    /// The rules for a run of `method`.
    pub fn new(method: TrainingMethod) -> Self {
        Self {
            method,
            hello: None,
            artifact: None,
            done: None,
            error: None,
            events: 0,
            metric_names: BTreeSet::new(),
        }
    }

    /// Accept `event`, or say which rule it breaks (a fixed text: no
    /// trainer output is echoed).
    pub fn accept(&mut self, event: Event) -> Result<Step, String> {
        if self.done.is_some() {
            return Err(format!("the trainer sent {} after done", event.kind()));
        }
        if self.error.is_some() {
            return Err(format!("the trainer sent {} after error", event.kind()));
        }
        if self.hello.is_none() && !matches!(event, Event::Hello(_)) {
            return Err(format!(
                "the first event must be hello, not {}",
                event.kind()
            ));
        }
        self.events = self.events.saturating_add(1);
        match event {
            Event::Hello(hello) => {
                if self.hello.is_some() {
                    return Err("the trainer sent a second hello".into());
                }
                if hello.protocol_version != crate::protocol::PROTOCOL_VERSION {
                    return Err("the trainer speaks another protocol version".into());
                }
                if !hello.methods.contains(&self.method) {
                    return Err(format!(
                        "the trainer does not support the method {}",
                        self.method
                    ));
                }
                self.hello = Some(hello.clone());
                Ok(Step::Hello(hello))
            }
            Event::Progress(progress) => Ok(Step::Progress(progress)),
            Event::Checkpoint(checkpoint) => Ok(Step::Checkpoint(checkpoint)),
            Event::Metric(metric) => {
                if !self.metric_names.contains(&metric.name) {
                    if self.metric_names.len() >= crate::protocol::MAX_METRIC_NAMES {
                        return Err(format!(
                            "the trainer reported more than {} distinct metric names",
                            crate::protocol::MAX_METRIC_NAMES
                        ));
                    }
                    self.metric_names.insert(metric.name.clone());
                }
                Ok(Step::Metric(metric))
            }
            Event::Artifact(artifact) => {
                if self.artifact.is_some() {
                    return Err("the trainer sent a second artifact".into());
                }
                self.artifact = Some(artifact.clone());
                Ok(Step::Artifact(artifact))
            }
            Event::Done(done) => {
                if self.artifact.is_none() {
                    return Err("the trainer sent done without an artifact".into());
                }
                self.done = Some(done.clone());
                Ok(Step::Done(done))
            }
            Event::Error(error) => {
                self.error = Some(error.clone());
                Ok(Step::Error(error))
            }
        }
    }

    pub fn hello(&self) -> Option<&Hello> {
        self.hello.as_ref()
    }

    pub fn artifact(&self) -> Option<&ArtifactEvent> {
        self.artifact.as_ref()
    }

    pub fn done(&self) -> Option<&Done> {
        self.done.as_ref()
    }

    pub fn error(&self) -> Option<&ErrorEvent> {
        self.error.as_ref()
    }

    /// Events accepted so far.
    pub fn accepted(&self) -> u64 {
        self.events
    }
}

/// `base/relative`, when `relative` is a contained relative path
/// ([`is_contained_relative`]), the entry exists, is not a symbolic link,
/// and its canonical path lies inside the canonical `base` (so a symlinked
/// directory on the way cannot lead out). The error is a fixed text
/// without the path.
pub fn resolve_contained(base: &Path, relative: &str) -> Result<PathBuf, String> {
    if !is_contained_relative(relative) {
        return Err("path is not relative to its directory".into());
    }
    let path = base.join(relative);
    let meta = std::fs::symlink_metadata(&path).map_err(|_| "path does not exist".to_string())?;
    if meta.file_type().is_symlink() {
        return Err("path is a symbolic link".into());
    }
    let canonical_base =
        std::fs::canonicalize(base).map_err(|_| "directory cannot be resolved".to_string())?;
    let canonical =
        std::fs::canonicalize(&path).map_err(|_| "path cannot be resolved".to_string())?;
    if canonical == canonical_base || !canonical.starts_with(&canonical_base) {
        return Err("path leaves its directory".into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::PROTOCOL_VERSION;

    fn hello(methods: Vec<TrainingMethod>) -> Event {
        Event::Hello(Hello {
            protocol_version: PROTOCOL_VERSION,
            runtime: "stub".into(),
            runtime_version: "1".into(),
            methods,
            licence_note: None,
        })
    }

    fn artifact() -> Event {
        Event::Artifact(ArtifactEvent {
            path: "adapter".into(),
            format: "safetensors".into(),
        })
    }

    fn progress() -> Event {
        Event::Progress(Progress {
            step: 1,
            total_steps: Some(2),
            message: None,
        })
    }

    #[test]
    fn a_full_run_is_accepted() {
        let mut seq = Sequencer::new(TrainingMethod::Lora);
        assert!(matches!(
            seq.accept(hello(vec![TrainingMethod::Lora])),
            Ok(Step::Hello(_))
        ));
        assert!(matches!(seq.accept(progress()), Ok(Step::Progress(_))));
        assert!(matches!(
            seq.accept(Event::Checkpoint(CheckpointEvent {
                step: 1,
                path: "step-1".into()
            })),
            Ok(Step::Checkpoint(_))
        ));
        assert!(matches!(seq.accept(artifact()), Ok(Step::Artifact(_))));
        assert!(matches!(
            seq.accept(Event::Done(Done::default())),
            Ok(Step::Done(_))
        ));
        assert!(seq.done().is_some());
        assert_eq!(seq.accepted(), 5);
        // Nothing after done.
        assert!(seq.accept(progress()).is_err());
    }

    #[test]
    fn the_first_event_must_be_a_matching_hello() {
        let mut seq = Sequencer::new(TrainingMethod::Lora);
        assert!(seq.accept(progress()).is_err());
        let mut seq = Sequencer::new(TrainingMethod::Lora);
        assert!(seq.accept(hello(vec![])).is_err());
        let mut seq = Sequencer::new(TrainingMethod::Lora);
        seq.accept(hello(vec![TrainingMethod::Lora]))
            .expect("hello");
        assert!(seq.accept(hello(vec![TrainingMethod::Lora])).is_err());
    }

    #[test]
    fn done_needs_one_artifact_and_error_ends_the_run() {
        let mut seq = Sequencer::new(TrainingMethod::Lora);
        seq.accept(hello(vec![TrainingMethod::Lora]))
            .expect("hello");
        assert!(seq.accept(Event::Done(Done::default())).is_err());

        let mut seq = Sequencer::new(TrainingMethod::Lora);
        seq.accept(hello(vec![TrainingMethod::Lora]))
            .expect("hello");
        seq.accept(artifact()).expect("artifact");
        assert!(seq.accept(artifact()).is_err());

        let mut seq = Sequencer::new(TrainingMethod::Lora);
        seq.accept(hello(vec![TrainingMethod::Lora]))
            .expect("hello");
        let step = seq
            .accept(Event::Error(ErrorEvent {
                code: "oom".into(),
                message: "x".into(),
            }))
            .expect("error");
        assert!(matches!(step, Step::Error(_)));
        assert!(seq.accept(progress()).is_err());
    }

    #[test]
    fn distinct_metric_names_are_capped() {
        let metric = |name: String| {
            Event::Metric(Metric {
                name,
                value: 1.0,
                step: None,
                split: None,
            })
        };
        let mut seq = Sequencer::new(TrainingMethod::Lora);
        seq.accept(hello(vec![TrainingMethod::Lora]))
            .expect("hello");
        for n in 0..crate::protocol::MAX_METRIC_NAMES {
            seq.accept(metric(format!("m{n}"))).expect("within the cap");
        }
        // A known name may be reported again; a new one is refused.
        seq.accept(metric("m0".into())).expect("a known name");
        assert!(seq.accept(metric("one_more".into())).is_err());
    }

    #[test]
    fn contained_paths_stay_inside() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = dir.path().join("checkpoints");
        std::fs::create_dir_all(base.join("step-1")).expect("dir");
        std::fs::write(base.join("step-1").join("weights"), b"w").expect("file");
        assert!(resolve_contained(&base, "step-1").is_ok());
        assert!(resolve_contained(&base, "step-1/weights").is_ok());
        assert!(resolve_contained(&base, "missing").is_err());
        assert!(resolve_contained(&base, "../checkpoints/step-1").is_err());
        assert!(resolve_contained(&base, "/etc/passwd").is_err());
        assert!(resolve_contained(&base, "").is_err());
        assert!(resolve_contained(&base, ".").is_err());

        #[cfg(unix)]
        {
            let outside = dir.path().join("outside");
            std::fs::create_dir_all(&outside).expect("outside");
            std::fs::write(outside.join("secret"), b"s").expect("secret");
            std::os::unix::fs::symlink(&outside, base.join("link")).expect("symlink");
            assert!(resolve_contained(&base, "link").is_err());
            assert!(resolve_contained(&base, "link/secret").is_err());
        }
    }
}
