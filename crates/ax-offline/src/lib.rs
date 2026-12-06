//! AX Resilient Memory: the transport-independent offline event protocol.
//!
//! When neither MCP nor the CLI can persist an agent's memory, the agent
//! writes immutable JSON events into `<project>/.ax/offline/pending/`. This
//! crate defines that protocol (envelope, receipt, snapshot), validates
//! events as untrusted input, and manages the spool's lifecycle directories.
//! It opens no database: importing an event is done by the recovery engine
//! through the existing ax domain operations.
//!
//! Specification: `docs/specs/resilient-memory/SPEC.md`.

pub mod authority;
pub mod clients;
pub mod config;
pub mod engine;
pub mod ids;
pub mod limits;
pub mod metrics;
pub mod model;
pub mod ops;
pub mod reconstruct;
pub mod resolve;
pub mod spool;
pub mod transport;
pub mod validate;
pub mod writer;

pub use authority::{RemoteGrants, Submitter};
pub use config::{LoadedConfig, LoadedTransports, OfflineConfig, TransportConfig, Trigger};
pub use engine::{
    run, AppliedRecord, Decision, ImportError, Importer, RunOptions, RunReport, ONLINE_CONTENT_HASH,
};
pub use limits::Limits;
pub use model::{
    Event, EventType, Manifest, Publication, ReadyMarker, Receipt, ReceiptStatus, References,
    Snapshot, Source,
};
pub use reconstruct::{reconstruct, Reconstruction};
pub use resolve::{resolve, Excluded, Exclusion, Probe, Resolution, ResolveError, StaticProbe};
pub use spool::{
    ClaimedEvent, Discovered, InitReport, PublishOutcome, Spool, SpoolDir, SpoolError, SpoolStatus,
};
pub use transport::{
    after_reconcile, disposition_of, persist_in, AfterReconcile, Availability, Disposition,
    Failure, Mode, Outcome, Permissions, RetryPolicy, Transport,
};
pub use validate::{validate_event, Rejection, RejectionCode, Validated};
pub use writer::{Identity, Writer, UNRESOLVED_PROJECT};

/// `protocol` value of an event envelope.
pub const EVENT_PROTOCOL: &str = "ax.offline";
/// `protocol` value of a receipt.
pub const RECEIPT_PROTOCOL: &str = "ax.offline.receipt";
/// `protocol` value of a context snapshot.
pub const SNAPSHOT_PROTOCOL: &str = "ax.offline.snapshot";
/// `protocol` value of a ready marker.
pub const READY_PROTOCOL: &str = "ax.offline.ready";
/// `protocol` value of the spool manifest.
pub const MANIFEST_PROTOCOL: &str = "ax.offline.manifest";
/// The only schema version this build reads and writes.
pub const SCHEMA_VERSION: u32 = 1;
