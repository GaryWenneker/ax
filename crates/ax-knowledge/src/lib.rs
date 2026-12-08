//! Learned-memory knowledge consolidation (spec AX-SPEC-INTELLIGENCE-001,
//! phase P06).
//!
//! This crate turns authoritative project facts (confirmed memories,
//! approved spec and plan revisions, current code-graph edges, and, as
//! unverified agent claims, session outcomes) into **derived** knowledge
//! records with exact lineage.
//!
//! What it is and is not (ADR-004, ADR-005):
//!
//! - **Derived, not authoritative.** A knowledge record is a consolidated
//!   view of its sources. The sources stay the authority: deleting,
//!   disabling, rejecting or superseding a source invalidates every record
//!   derived from it. Learned memory is advisory; nothing here confirms a
//!   memory, approves a spec, or writes policy. New durable memories still
//!   go through `candidate` → `confirm_memory`, and
//!   `ax_memory::brain::consolidate` stays a no-op.
//! - **A separate store.** Records live in their own SQLite file under
//!   `<home>/.ax/learned-memory/<project>/knowledge/knowledge.db`
//!   ([`store`]), with their own versioned schema ([`schema`]). The project
//!   `ax.db`, its schema fingerprint and replication are untouched.
//! - **Off by default.** Nothing runs unless the machine enables
//!   `memoryProviders` and `memoryProviders.providers.learned`; a project may
//!   only switch it off ([`config`], ADR-007).
//! - **Traceable.** Every record lists the exact `blake3:` revision of every
//!   source ([`model::LineageEntry`]); every transition is appended to an
//!   event log.
//! - **Never merged silently.** Contradictions become conflicts and
//!   near-duplicates become links; neither is merged automatically.
//! - **Fail closed.** Agent claims are never verified, instruction-like text
//!   is never training-eligible (T3), secrets put a record in quarantine
//!   without its text, reads check the caller's scope (T1), and no record may
//!   leave the machine ([`transfer`], T2).
//! - **Replica-origin data is never verified (P14).** Memories replicated
//!   from another node are at most unverified, peer code graphs are not
//!   sources, and once this checkout's replica lease ends (expired, the
//!   primary refused this node, or replica data without a binding) what
//!   replicated memories supported is hidden at read time and invalidated
//!   with `source_revoked` at the next run ([`project::ReplicaLease`],
//!   [`config::ReplicationLimits`]). Ordinary replication is not changed.
//!
//! Layout:
//! - [`model`]: the §5.1 record and its vocabulary.
//! - [`canonical`]: normalisation, ids, hashes and similarity.
//! - [`sources`]: the read-only source contract (adapters in P06-R02).
//! - [`store`] and [`schema`]: persistence, runs and checked reads.
//! - [`project`]: the project key (ADR-008).
//! - [`config`]: the run-time gate and the store limits.
//! - [`transfer`]: the external transfer rule.
//! - [`service`]: the actions the surfaces call (status, consolidate, show,
//!   conflicts, resolve), with the config gate and checked reads.
//!
//! The consolidation engine (P06-R03) lives in `engine`, the surfaces
//! (`ax learned-memory`, `ax_learned_memory`) in ax-cli and ax-mcp (P06-R04).

pub mod canonical;
pub mod config;
pub mod dataset;
pub mod engine;
pub mod error;
pub mod model;
pub mod project;
pub mod reflection;
pub mod schema;
pub mod service;
pub mod sources;
pub mod store;
pub mod transfer;

pub use config::{
    enabled, gate, load_replication_limits, DatasetLimits, Gate, ReplicationLimits, StoreLimits,
};
pub use dataset::{
    build_dataset, BuildOptions, BuildOutcome, BuildStatus, DatasetConfiguration, DatasetManifest,
    ManifestHeader, ManifestItem, QualityReport, RegenerationReport,
};
pub use engine::{consolidate, KindCounts, RunOptions, RunReport};
pub use error::{KnowledgeError, Result};
pub use model::{
    AccessScope, Classification, Conflict, ConflictState, InvalidationReason, KnowledgeEvent,
    KnowledgeEventKind, KnowledgeRecord, KnowledgeStatus, KnowledgeType, LineageEntry,
    NearDuplicate, QualityFlag, QuarantineReason, RunState, SourceKind, SourceRef,
    VerificationStatus, KNOWLEDGE_SCHEMA_VERSION,
};
pub use project::{
    read_replica_binding, resolve_project_key, KeySource, ProjectKey, ReplicaBinding, ReplicaLease,
};
pub use reflection::model::{
    AnswerKind, DatasetState, Partition, Reflection, ReflectionCategory,
    ReflectionInvalidationReason, ReflectionStatus, RevocationReason, REFLECTION_SCHEMA_VERSION,
};
pub use reflection::store::{
    BuildHandle, BuildInfo, DatasetStateRow, ReflectionBatch, ReflectionFilter, ReflectionStore,
};
pub use reflection::{generator_revision, Generator, GeneratorKind, KnowledgeView};
pub use service::{
    ConflictsResult, ConsolidateResult, DatasetBuildResult, DatasetEntry, DatasetListResult,
    DatasetShowResult, DatasetValidateResult, LimitsView, Locations, ResolveResult, ServiceCaller,
    ShowResult, StatusReport,
};
pub use sources::adapters::{all as all_sources, SourceOptions};
pub use sources::{Authority, Cursor, Page, Source, SourceRecord, SourceScope};
pub use store::{
    Batch, Checkpoint, KnowledgeCaller, KnowledgeStore, Manifest, RecordFilter, RunHandle, RunInfo,
    StoreSummary, UpsertOutcome,
};
pub use transfer::{may_transfer, Decision, TransferPurpose};
