//! Per-action metadata of the multi-action tools in the parity set
//! (AX-SPEC-INTELLIGENCE-001 P12.A, plan decision 1).
//!
//! A tool's [`crate::ActionWrites`] and [`crate::RemoteTier`] describe the
//! tool as a whole. For a tool whose actions differ in what they change,
//! which remote grant they need or which CLI command reaches them, the
//! [`ActionSpec`] table of that tool says it per action. The tables are
//! taken from the MCP schemas (`ax_mcp::tool_schemas`), the remote gates
//! (`tool_permitted`, `admin_tool_permitted`, `client_tool_permitted` and
//! the action classifiers in `ax_mcp::remote::server` and `ax_mcp::tools`)
//! and the clap tree of `ax-cli`.
//!
//! Pure data: no I/O, no dependency.

use crate::ActionWrites::{self, Always, ChatState, Never};

/// The project grant a remote call of one action needs (the gates of
/// `ax_mcp::remote::server`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteGrant {
    /// Any project grant (`tool_permitted`, the context path).
    Read,
    /// The project write grant (the admin grant also has it).
    Write,
    /// The project admin grant (`admin_tool_permitted`).
    Admin,
    /// Not served by a remote host.
    NotRemote,
}

impl RemoteGrant {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Admin => "admin",
            Self::NotRemote => "not_remote",
        }
    }
}

/// One action of a multi-action tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionSpec {
    /// The value of the tool's `action` argument.
    pub name: &'static str,
    /// Whether a call of this action may change state: [`ActionWrites::Never`],
    /// [`ActionWrites::Always`] (project state; a dry run of the action may
    /// still write nothing) or [`ActionWrites::ChatState`] (the calling
    /// chat's working state only, threat T15). Never
    /// [`ActionWrites::PerAction`].
    pub writes: ActionWrites,
    /// The project grant a remote call needs.
    pub remote: RemoteGrant,
    /// A repeat call with the same arguments has the same effect.
    pub idempotent: bool,
    /// The native CLI command, as words after `ax` (for example
    /// `learned-memory train status`), checked against the clap tree. `None`:
    /// only `ax tool <id> --args '{"action": ...}'` reaches it.
    pub cli: Option<&'static str>,
    /// The MCP schema of the tool lists the action.
    pub mcp: bool,
    /// A transport-specific exception: what one transport offers that the
    /// others do not, and why. Shown by discovery and the seeded
    /// instructions.
    pub exception: Option<&'static str>,
}

const fn spec(
    name: &'static str,
    writes: ActionWrites,
    remote: RemoteGrant,
    idempotent: bool,
    cli: Option<&'static str>,
) -> ActionSpec {
    ActionSpec {
        name,
        writes,
        remote,
        idempotent,
        cli,
        mcp: true,
        exception: None,
    }
}

/// A read: idempotent, never writes.
const fn read(name: &'static str, remote: RemoteGrant, cli: Option<&'static str>) -> ActionSpec {
    spec(name, Never, remote, true, cli)
}

/// A write of project state.
const fn write(
    name: &'static str,
    remote: RemoteGrant,
    idempotent: bool,
    cli: Option<&'static str>,
) -> ActionSpec {
    spec(name, Always, remote, idempotent, cli)
}

/// A write of the calling chat's own state.
const fn chat(
    name: &'static str,
    remote: RemoteGrant,
    idempotent: bool,
    cli: Option<&'static str>,
) -> ActionSpec {
    spec(name, ChatState, remote, idempotent, cli)
}

impl ActionSpec {
    const fn except(self, reason: &'static str) -> Self {
        ActionSpec {
            exception: Some(reason),
            ..self
        }
    }

    /// Whether a call of this action may change any state.
    pub const fn writes_state(&self) -> bool {
        !matches!(self.writes, Never)
    }
}

use RemoteGrant::{Admin, Read, Write};

/// Why `train` has a CLI-only flag (P12 decision 6).
pub const ALLOW_UNSUPPORTED_HARDWARE_EXCEPTION: &str = "`--allow-unsupported-hardware` is CLI-only by design: an operator override of the hardware report, given on the machine that runs the trainer; MCP and REST callers cannot pass it, and a dry run (`dryRun`, `--dry-run`) checks a job on every transport";

/// `ax_learned_memory` (P06–P08): the 15 actions of the MCP schema. Reads
/// need any project grant remotely (`LEARNED_MEMORY_READ_ACTIONS`); the
/// others need the admin grant (`learned_memory_admin`).
pub const LEARNED_MEMORY_ACTIONS: &[ActionSpec] = &[
    read("status", Read, Some("learned-memory status")),
    write(
        "consolidate",
        Admin,
        false,
        Some("learned-memory consolidate"),
    ),
    read("show", Read, Some("learned-memory show")),
    read("conflicts", Read, Some("learned-memory conflicts")),
    write(
        "resolve",
        Admin,
        false,
        Some("learned-memory conflicts resolve"),
    ),
    read("dataset_list", Read, Some("learned-memory dataset list")),
    read("dataset_show", Read, Some("learned-memory dataset show")),
    read(
        "dataset_validate",
        Read,
        Some("learned-memory dataset validate"),
    ),
    write(
        "dataset_build",
        Admin,
        false,
        Some("learned-memory dataset build"),
    ),
    read("hardware", Read, Some("learned-memory hardware")),
    // MCP `train` takes `dryRun` from P12-R03 on (plan decision 6).
    write("train", Admin, false, Some("learned-memory train"))
        .except(ALLOW_UNSUPPORTED_HARDWARE_EXCEPTION),
    read("train_status", Read, Some("learned-memory train status")),
    write(
        "train_cancel",
        Admin,
        false,
        Some("learned-memory train cancel"),
    ),
    write("evaluate", Admin, false, Some("learned-memory evaluate")),
    read("feasibility", Read, Some("learned-memory feasibility")),
];

/// Why `ax_offline` `import` has no CLI command.
pub const OFFLINE_IMPORT_EXCEPTION: &str = "the receiving side of an upload, served by a remote host: a client uploads its pending events with `ax offline sync --remote <url>`; no CLI command receives them";

/// Why applying a destructive offline event is CLI-only (the schema of
/// `ax_offline`).
pub const OFFLINE_APPLY_EXCEPTION: &str = "applying a destructive event (`ax offline resolve <event_id> --apply --yes`) is CLI-only: a person on the machine authorises it; MCP and REST resolve with retry or dismiss only";

/// `ax_offline`: the 14 actions of the MCP schema. Remotely, a caller with
/// the write grant may call `status` and `import` (`tool_permitted`); every
/// other action needs the admin grant. `offline_writes` decides what
/// writes.
pub const OFFLINE_ACTIONS: &[ActionSpec] = &[
    read("status", Write, Some("offline status")),
    read("list", Admin, Some("offline list")),
    read("inspect", Admin, Some("offline inspect")),
    read("validate", Admin, Some("offline validate")),
    read("conflicts", Admin, Some("offline conflicts")),
    read("doctor", Admin, Some("offline doctor")),
    read("clients", Admin, Some("offline clients")),
    read("settings", Admin, Some("offline config")),
    // Each event is imported once.
    write("sync", Admin, true, Some("offline sync")),
    write("import", Write, true, None).except(OFFLINE_IMPORT_EXCEPTION),
    write("retry", Admin, false, Some("offline retry")),
    write("resolve", Admin, false, Some("offline resolve")).except(OFFLINE_APPLY_EXCEPTION),
    write("prune", Admin, true, Some("offline prune")),
    write("configure", Admin, true, Some("offline config")),
];

/// `ax_specs`: the 6 actions of the MCP schema. An admin tool: every
/// action needs the admin grant remotely; `specs_writes` (save, approve,
/// import) decides what writes.
pub const SPECS_ACTIONS: &[ActionSpec] = &[
    read("list", Admin, Some("specs list")),
    read("get", Admin, Some("specs get")),
    read("plan", Admin, Some("specs plan")),
    write("save", Admin, false, Some("specs save")),
    write("approve", Admin, false, Some("specs approve")),
    write("import", Admin, false, Some("specs import")),
];

/// `ax_session`: the 9 actions of the MCP schema. The remote context tier:
/// any project grant; every action but `get` changes the chat's own working
/// context (T15). `ax session start` is CLI-only and no action: a chat
/// starts at preflight on MCP and REST.
pub const SESSION_ACTIONS: &[ActionSpec] = &[
    read("get", Read, Some("session get")),
    chat("add", Read, false, Some("session add")),
    chat("update", Read, true, Some("session update")),
    chat("compact", Read, true, Some("session compact")),
    chat("clear", Read, true, None),
    chat("fork", Read, false, Some("session fork")),
    chat("handoff", Read, false, Some("session handoff")),
    chat("end", Read, true, Some("session end")),
    chat("resume", Read, true, Some("session resume")),
];

/// `ax_sessions`: the 7 actions of the MCP schema. An admin tool: every
/// action needs the admin grant remotely; end, resume and repair write
/// (`sessions_end_resume_repair`). `ax sessions` has no `context`, `end` or
/// `resume` subcommand.
pub const SESSIONS_ACTIONS: &[ActionSpec] = &[
    read("list", Admin, Some("sessions list")),
    read("get", Admin, Some("sessions get")),
    read("context", Admin, None),
    write("end", Admin, true, None),
    write("resume", Admin, true, None),
    read("doctor", Admin, Some("sessions doctor")),
    // "Running it twice changes nothing" (the MCP schema).
    write("repair", Admin, true, Some("sessions repair")),
];
