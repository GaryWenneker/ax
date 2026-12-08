//! Per-action metadata of the multi-action tools in the parity set
//! (AX-SPEC-INTELLIGENCE-001 P12.A, plan decision 1), and of the tools AX
//! Admin drives (P13 plan decisions 2 and 5: `ax_seeding`, `ax_admin`).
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

/// `ax_learned_memory` (P06–P08, P13, P14): the 18 actions of the MCP
/// schema. Reads need any project grant remotely
/// (`LEARNED_MEMORY_READ_ACTIONS`), except `affected`; the others need the
/// admin grant (`learned_memory_admin`). `list` (P13 plan decision 4) is
/// the paged record list of AX Admin's knowledge inspection. `affected` and
/// `sweep` (P14 plan decision 4, owner decision OD-37 answer 13) are the
/// deletion contract's lineage read and run. New actions are appended, so
/// the order of the older actions is kept.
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
    read("list", Read, Some("learned-memory list")),
    // P14 decision 4: the ids (never the text) of the records, reflections,
    // datasets and draft adapters that depend on one source. A read, but
    // the admin grant: the ids of owner-only records would disclose that
    // they exist.
    read("affected", Admin, Some("learned-memory affected")),
    // P14 decision 4: consolidate, dataset and adapter revocation, the
    // retention purge and `VACUUM` in one run lock; `dryRun` /
    // `--dry-run` writes nothing. Not idempotent, as `consolidate` is not.
    write("sweep", Admin, false, Some("learned-memory sweep")),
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

/// `ax_seeding` (P13 plan decision 2): the 9 actions of the MCP schema. An
/// admin tool (`AdminMutating`): every action needs the admin grant
/// remotely; the client scope is `share:read`, or `share:write` where
/// `seeding_writes` says the call writes (apply, and a repair, import or
/// remove_internal that is not a dry run; a dry-run repair answers as
/// `instructions`). `instructions` reports whether the managed instruction
/// blocks and files of each surface are in place (`verify_ide_bootstrap`); `repair` restores what is missing and never
/// forces (`sync_ide_bootstrap` with `fix`): an edited block or file is
/// reported, not replaced. The other actions have no CLI command of their
/// own; `ax tool ax_seeding` reaches them.
pub const SEEDING_ACTIONS: &[ActionSpec] = &[
    read("list", Admin, None),
    read("plan", Admin, None),
    // A file the user changed is moved aside, so a repeat after a new edit
    // does something else.
    write("apply", Admin, false, None),
    read("export", Admin, None),
    write("import", Admin, false, None),
    // Removes only unchanged copies; a repeat finds nothing left.
    write("remove_internal", Admin, true, None),
    read("integrations", Admin, None),
    read("instructions", Admin, Some("policy sync")),
    // Never forces, so a repeat changes nothing more.
    write("repair", Admin, true, Some("policy sync --fix")),
];

/// Why `ax_admin` is not on the local stdio MCP server (P13 plan decision 5,
/// owner decision OD-35 answer 3).
pub const ADMIN_LOCAL_MCP_EXCEPTION: &str = "not on the local stdio MCP server: AX Admin reads it over remote MCP with the admin grant, and on the machine `ax admin` reads it; REST reaches it through the generic tool route";

/// `ax_admin` (P13 plan decisions 5 and 6): read-only, the admin grant for
/// every action. `log`: this project's AX administrative actions (the
/// `security_audit_log` rows whose project is the served one, newest
/// first), not the operational call log of `ax_logs`. `governance`: the
/// opted-in project state file (`ax.json` `governance.stateFile`) with
/// Pink Gate reported PAUSED from code. Both carry
/// [`ADMIN_LOCAL_MCP_EXCEPTION`].
pub const ADMIN_ACTIONS: &[ActionSpec] = &[
    read("log", Admin, Some("admin log")).except(ADMIN_LOCAL_MCP_EXCEPTION),
    read("governance", Admin, Some("admin governance")).except(ADMIN_LOCAL_MCP_EXCEPTION),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// P13 plan decision 4: `list` is a read with any project grant, on MCP
    /// and as `ax learned-memory list`, and no deferred or unsupported
    /// operation.
    #[test]
    fn learned_memory_list_is_a_read_action_with_cli_mapping() {
        let c = crate::get("ax_learned_memory").expect("registered");
        let list = c.action("list").expect("list");
        assert_eq!(list.writes, Never);
        assert!(!list.writes_state());
        assert!(list.idempotent);
        assert_eq!(list.remote, RemoteGrant::Read);
        assert!(list.mcp);
        assert_eq!(list.cli, Some("learned-memory list"));
        assert_eq!(list.exception, None);
        assert!(!crate::is_refused_learned_memory_action("list"));
        assert_eq!(crate::refused_by_cli("learned-memory list"), None);
        // The older actions keep their order; `list` was appended in P13,
        // `affected` and `sweep` after it in P14.
        assert_eq!(LEARNED_MEMORY_ACTIONS.len(), 18);
        assert_eq!(LEARNED_MEMORY_ACTIONS[15].name, "list");
        assert_eq!(c.actions, LEARNED_MEMORY_ACTIONS);
    }

    /// P14 plan decision 4 (OD-37 answer 13): `affected` is a read and
    /// `sweep` a write, both with the admin grant on every remote transport
    /// (MCP and REST by the generic route), both on the MCP schema and with
    /// their own `ax learned-memory` words, appended after `list`. Neither
    /// is a deferred or unsupported operation, and neither has a transport
    /// exception.
    #[test]
    fn affected_and_sweep_are_admin_actions_with_cli_words() {
        let c = crate::get("ax_learned_memory").expect("registered");
        let names: Vec<&str> = LEARNED_MEMORY_ACTIONS[15..]
            .iter()
            .map(|a| a.name)
            .collect();
        assert_eq!(names, ["list", "affected", "sweep"]);

        let affected = c.action("affected").expect("affected");
        assert_eq!(affected.writes, Never);
        assert!(!affected.writes_state());
        assert!(affected.idempotent);
        assert_eq!(affected.remote, RemoteGrant::Admin);
        assert_eq!(affected.cli, Some("learned-memory affected"));

        let sweep = c.action("sweep").expect("sweep");
        assert_eq!(sweep.writes, Always);
        assert!(sweep.writes_state());
        assert!(!sweep.idempotent);
        assert_eq!(sweep.remote, RemoteGrant::Admin);
        assert_eq!(sweep.cli, Some("learned-memory sweep"));

        for a in [affected, sweep] {
            assert!(a.mcp, "{}", a.name);
            assert_eq!(a.exception, None, "{}", a.name);
            assert!(
                !crate::is_refused_learned_memory_action(a.name),
                "{}",
                a.name
            );
            let words = a.cli.expect("CLI words");
            assert_eq!(crate::refused_by_cli(words), None, "{}", a.name);
            // The CLI words are under the native command and are no other
            // action's words.
            assert!(words.starts_with("learned-memory "), "{words}");
            assert_eq!(
                LEARNED_MEMORY_ACTIONS
                    .iter()
                    .filter(|other| other.cli == Some(words))
                    .count(),
                1,
                "{words}"
            );
        }
        // Remotely served on the admin tier, over REST by the generic route.
        assert!(c.remote.is_admin());
        assert_eq!(
            crate::rest_route(c).as_deref(),
            Some("/v1/projects/{project}/tools/ax_learned_memory")
        );
        // The client scope follows the write: `memory:read` for `affected`,
        // `memory:write` for `sweep`.
        assert_eq!(
            c.client_scope_for(affected.writes_state()),
            Some("memory:read")
        );
        assert_eq!(
            c.client_scope_for(sweep.writes_state()),
            Some("memory:write")
        );
    }

    /// P13 plan decision 2: the action table of `ax_seeding` is the schema's
    /// enum (`ax_mcp::tool_schemas`: the seven actions it has, plus
    /// `instructions` and `repair` from P13-R03 on), every action needs the
    /// admin grant, and the writes are those `seeding_writes` counts:
    /// apply, import, remove_internal and repair.
    #[test]
    fn seeding_actions_cover_the_schema_enum_and_repair_writes() {
        let c = crate::get("ax_seeding").expect("registered");
        assert_eq!(c.actions, SEEDING_ACTIONS);
        let names: Vec<&str> = SEEDING_ACTIONS.iter().map(|a| a.name).collect();
        assert_eq!(
            names,
            [
                "list",
                "plan",
                "apply",
                "export",
                "import",
                "remove_internal",
                "integrations",
                "instructions",
                "repair",
            ]
        );
        let writes = ["apply", "import", "remove_internal", "repair"];
        for a in SEEDING_ACTIONS {
            assert_eq!(a.writes_state(), writes.contains(&a.name), "{}", a.name);
            assert_ne!(a.writes, ChatState, "{}", a.name);
            assert_eq!(a.remote, RemoteGrant::Admin, "{}", a.name);
            assert!(a.mcp, "{}", a.name);
            assert_eq!(a.exception, None, "{}", a.name);
        }
        let instructions = c.action("instructions").expect("instructions");
        assert_eq!(instructions.writes, Never);
        assert_eq!(instructions.cli, Some("policy sync"));
        let repair = c.action("repair").expect("repair");
        assert_eq!(repair.writes, Always);
        // It never forces, so a repeat changes nothing more.
        assert!(repair.idempotent);
        assert_eq!(repair.cli, Some("policy sync --fix"));
        // The other actions have no command of their own: `ax tool`.
        assert!(c.cli.tool);
        assert_eq!(c.cli.native, None);
        for a in SEEDING_ACTIONS
            .iter()
            .filter(|a| !matches!(a.name, "instructions" | "repair"))
        {
            assert_eq!(a.cli, None, "{}", a.name);
        }
    }

    #[test]
    fn admin_actions_read_and_state_the_local_mcp_exception() {
        for a in ADMIN_ACTIONS {
            assert_eq!(a.writes, Never, "{}", a.name);
            assert_eq!(a.remote, RemoteGrant::Admin, "{}", a.name);
            assert_eq!(a.exception, Some(ADMIN_LOCAL_MCP_EXCEPTION), "{}", a.name);
            let expected = format!("admin {}", a.name);
            assert_eq!(a.cli, Some(expected.as_str()), "{}", a.name);
        }
        assert!(ADMIN_LOCAL_MCP_EXCEPTION.contains("`ax admin`"));
    }
}
