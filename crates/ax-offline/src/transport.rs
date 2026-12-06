//! Transport selection, failure classification and operating modes (SPEC.md
//! section 3.1 of the request, Phase C steps C.1, C.2, C.6, C.7; spec
//! AX-SPEC-INTELLIGENCE-001 P04.B and P04.C).
//!
//! The default order is MCP, the CLI, REST, then the offline spool. A
//! transport is skipped only when it is *unavailable*; a refusal (policy,
//! authentication, authorization, validation, conflict, wrong project) stops
//! the chain, because falling back would bypass the refusal (threat T7). A
//! write whose outcome is unknown is never retried on another transport
//! under a new identity: it is reconciled.
//!
//! [`Failure`] maps both ways onto the stable error taxonomy
//! ([`ax_capability::ErrorCode`], ADR-002), so a code that arrives as MCP
//! error data, a CLI exit code or an HTTP status gets the same disposition.

use std::time::{Duration, Instant};

use ax_capability::ErrorCode;

/// The persistence mechanisms, in default priority order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Transport {
    Mcp,
    Cli,
    /// The remote REST API. A transport only with a configured remote host
    /// and token (ADR-003), and only for capabilities with a REST mapping.
    Rest,
    /// The offline event spool (`"offline"` in configuration and logs).
    Spool,
}

impl Transport {
    /// The default order (spec P04.B): MCP, CLI, REST, offline.
    pub const PRIORITY: [Transport; 4] = [Self::Mcp, Self::Cli, Self::Rest, Self::Spool];

    /// The local chain without REST: MCP, CLI, offline. This was the whole
    /// chain before REST existed; [`crate::writer::Writer::persist`] keeps
    /// using it.
    pub const LOCAL: [Transport; 3] = [Self::Mcp, Self::Cli, Self::Spool];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mcp => "mcp",
            Self::Cli => "cli",
            Self::Rest => "rest",
            Self::Spool => "offline",
        }
    }

    /// The transport a configuration name stands for (`mcp`, `cli`, `rest`,
    /// `offline`). Matching is exact.
    pub fn parse(name: &str) -> Option<Transport> {
        Self::PRIORITY.into_iter().find(|t| t.as_str() == name)
    }

    /// The operating mode reached when this transport acknowledged a write.
    pub fn acknowledged_mode(self) -> Mode {
        match self {
            Self::Mcp => Mode::Connected,
            Self::Cli | Self::Rest => Mode::Degraded,
            Self::Spool => Mode::Offline,
        }
    }

    /// The persistence line for a write this transport acknowledged. The
    /// lines of [`Mode::Degraded`] name the CLI; a REST acknowledgement uses
    /// this line instead.
    pub fn acknowledgement_line(self) -> &'static str {
        match self {
            Self::Mcp => "Memory persistence: acknowledged via MCP.",
            Self::Cli => "Memory persistence: acknowledged via CLI.",
            Self::Rest => "Memory persistence: acknowledged via REST.",
            Self::Spool => "Memory persistence: local event published. Synchronization: pending.",
        }
    }
}

/// Why one attempt on one transport did not persist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// Not installed, not running, connection refused, socket missing.
    Unavailable(String),
    /// The `ax` executable is not on the path or cannot be started.
    MissingExecutable,
    /// The transport answered but has no such operation (older ax).
    UnsupportedOperation(String),
    /// The protocol version is not one this side speaks.
    IncompatibleVersion(String),
    /// The database is locked or busy; the same transport may work shortly.
    Busy,
    /// The write was sent but no answer came back: it may have committed.
    Ambiguous(String),
    /// Organizational or project policy forbids this operation.
    PolicyDenied(String),
    /// Authorization failed: a valid credential without the grant or scope.
    Unauthorized(String),
    /// Authentication failed: no valid credential.
    Unauthenticated(String),
    /// The request itself is invalid.
    Invalid(String),
    /// The call conflicts with the current state.
    Conflict(String),
    /// The feature exists but is switched off.
    Disabled(String),
    /// A fault in ax itself. It is not known to be safe to repeat a write
    /// elsewhere, so the chain stops.
    Internal(String),
    /// The transport is bound to another project.
    WrongProject,
}

/// What the caller does after a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    /// Try the next transport in priority order.
    FallBack,
    /// Try the same transport again after a pause, within the retry budget.
    RetrySame,
    /// Keep the operation id and reconcile; never write it elsewhere under a
    /// different identity.
    Reconcile,
    /// Stop: falling back would bypass the refusal.
    Stop,
}

impl Failure {
    pub fn disposition(&self) -> Disposition {
        match self {
            Self::Unavailable(_)
            | Self::MissingExecutable
            | Self::UnsupportedOperation(_)
            | Self::IncompatibleVersion(_) => Disposition::FallBack,
            Self::Busy => Disposition::RetrySame,
            Self::Ambiguous(_) => Disposition::Reconcile,
            Self::PolicyDenied(_)
            | Self::Unauthorized(_)
            | Self::Unauthenticated(_)
            | Self::Invalid(_)
            | Self::Conflict(_)
            | Self::Disabled(_)
            | Self::Internal(_)
            | Self::WrongProject => Disposition::Stop,
        }
    }

    /// [`Failure::disposition`] for a call that does (`writes`) or does not
    /// change state. Only an ambiguous answer differs: a read has no effect
    /// to reconcile, so it falls back like an unavailable transport. A write
    /// is always reconciled, never retried directly (P04 decision 2).
    pub fn disposition_for(&self, writes: bool) -> Disposition {
        match self {
            Self::Ambiguous(_) if !writes => Disposition::FallBack,
            _ => self.disposition(),
        }
    }

    /// The mode a stop leaves the agent in.
    pub fn stop_mode(&self) -> Mode {
        match self {
            Self::PolicyDenied(_)
            | Self::Unauthorized(_)
            | Self::Unauthenticated(_)
            | Self::Disabled(_)
            | Self::WrongProject => Mode::Blocked,
            _ => Mode::Unpersisted,
        }
    }

    /// The taxonomy code (ADR-002) of this failure.
    ///
    /// Lossy in three places, each within one disposition: `MissingExecutable`
    /// and `Busy` become `unavailable`, `IncompatibleVersion` becomes
    /// `unsupported`, and `WrongProject` becomes `invalid` (the transport's
    /// configuration does not fit this project).
    pub fn error_code(&self) -> ErrorCode {
        match self {
            Self::Unavailable(_) | Self::MissingExecutable | Self::Busy => ErrorCode::Unavailable,
            Self::UnsupportedOperation(_) | Self::IncompatibleVersion(_) => ErrorCode::Unsupported,
            Self::Ambiguous(_) => ErrorCode::TimeoutUncertain,
            Self::PolicyDenied(_) => ErrorCode::Prohibited,
            Self::Unauthorized(_) => ErrorCode::Unauthorised,
            Self::Unauthenticated(_) => ErrorCode::Unauthenticated,
            Self::Invalid(_) | Self::WrongProject => ErrorCode::Invalid,
            Self::Conflict(_) => ErrorCode::Conflict,
            Self::Disabled(_) => ErrorCode::Disabled,
            Self::Internal(_) => ErrorCode::Internal,
        }
    }

    /// The failure a taxonomy code reports. `detail` is a short reason for
    /// logs; it must not carry payload or credentials. For every code,
    /// `Failure::from_error_code(c, ..).error_code() == c`.
    ///
    /// Dispositions that follow (P04 decision 2):
    /// - `prohibited`, `unauthorised`, `unauthenticated`, `invalid`,
    ///   `conflict`: stop; never retried over another transport.
    /// - `disabled`, `internal`: stop as well (conservative: another transport
    ///   that reaches the same project meets the same state).
    /// - `unavailable`: falls through to the next transport.
    /// - `unsupported`: falls through. The resolver routes a capability only
    ///   to transports that map it, so `unsupported` from one transport means
    ///   an older version there, not a refusal.
    /// - `timeout_uncertain`: reconcile on a write; fall back on a read
    ///   ([`Failure::disposition_for`]).
    pub fn from_error_code(code: ErrorCode, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        match code {
            ErrorCode::Unsupported => Self::UnsupportedOperation(detail),
            ErrorCode::Disabled => Self::Disabled(detail),
            ErrorCode::Unavailable => Self::Unavailable(detail),
            ErrorCode::Unauthenticated => Self::Unauthenticated(detail),
            ErrorCode::Unauthorised => Self::Unauthorized(detail),
            ErrorCode::Prohibited => Self::PolicyDenied(detail),
            ErrorCode::Invalid => Self::Invalid(detail),
            ErrorCode::Conflict => Self::Conflict(detail),
            ErrorCode::TimeoutUncertain => Self::Ambiguous(detail),
            ErrorCode::Internal => Self::Internal(detail),
        }
    }

    /// Classify a finished CLI call by its exit code first: the taxonomy exit
    /// codes (3 to 11, [`ErrorCode::cli_exit_code`]) are exact. A shell's
    /// 127 ("command not found") means no executable. Any other code (1
    /// generic, 2 usage) is classified by the stderr text
    /// ([`Failure::from_cli`]), which fails closed: a text it does not know
    /// stops the chain.
    pub fn from_cli_exit(exit_code: i32, stderr: &str) -> Self {
        if exit_code == SHELL_COMMAND_NOT_FOUND {
            return Self::MissingExecutable;
        }
        match error_code_from_cli_exit(exit_code) {
            Some(code) => Self::from_error_code(code, "cli exit code"),
            None => Self::from_cli(None, stderr),
        }
    }

    /// Classify a CLI exit: no process (spawn error `NotFound`), a known exit
    /// text, or anything else. Stderr text is matched case-insensitively and
    /// never stored.
    ///
    /// Fails closed (T7): only a spawn error, "command not found" and the
    /// known availability texts (busy, not initialized) let the chain try
    /// another transport. An `ax policy guard` refusal (`<rule>: <message>`
    /// lines, exit 1) is `prohibited`. A text this function does not
    /// recognise is [`Failure::Internal`]: the call may have been refused or
    /// may have done part of its work, so it is never repeated elsewhere.
    pub fn from_cli(spawn_error: Option<std::io::ErrorKind>, stderr: &str) -> Self {
        if let Some(kind) = spawn_error {
            return match kind {
                std::io::ErrorKind::NotFound => Self::MissingExecutable,
                std::io::ErrorKind::PermissionDenied => {
                    Self::PolicyDenied("cli not executable".into())
                }
                _ => Self::Unavailable("cli could not start".into()),
            };
        }
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("command not found") {
            Self::MissingExecutable
        } else if is_guard_refusal(&lower) {
            // Before the scope texts: guard messages say "forbidden".
            Self::PolicyDenied("cli policy guard".into())
        } else if lower.contains("database is locked") || lower.contains("index is busy") {
            Self::Busy
        } else if lower.contains("unrecognized subcommand") || lower.contains("unexpected argument")
        {
            Self::UnsupportedOperation("cli has no such command".into())
        } else if lower.contains("unauthenticated") || lower.contains("not authenticated") {
            Self::Unauthenticated("cli refused".into())
        } else if lower.contains("not authorized")
            || lower.contains("unauthorized")
            || lower.contains("forbidden")
        {
            Self::Unauthorized("cli refused".into())
        } else if lower.contains("policy")
            && (lower.contains("denied") || lower.contains("blocked"))
        {
            Self::PolicyDenied("cli policy".into())
        } else if lower.contains("not initialized") || lower.contains("no .ax") {
            Self::Unavailable("project not initialized".into())
        } else {
            Self::Internal("cli failed".into())
        }
    }

    /// A short label for logs; never contains payload or error text.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unavailable(_) => "unavailable",
            Self::MissingExecutable => "missing_executable",
            Self::UnsupportedOperation(_) => "unsupported_operation",
            Self::IncompatibleVersion(_) => "incompatible_version",
            Self::Busy => "busy",
            Self::Ambiguous(_) => "ambiguous_outcome",
            Self::PolicyDenied(_) => "policy_denied",
            Self::Unauthorized(_) => "unauthorized",
            Self::Unauthenticated(_) => "unauthenticated",
            Self::Invalid(_) => "invalid",
            Self::Conflict(_) => "conflict",
            Self::Disabled(_) => "disabled",
            Self::Internal(_) => "internal",
            Self::WrongProject => "wrong_project",
        }
    }
}

/// The exit code of a POSIX shell that could not find the command.
pub const SHELL_COMMAND_NOT_FOUND: i32 = 127;

/// Texts of the violations `ax policy guard` prints, one `<rule>: <message>`
/// line each on stderr with exit 1 (`ax_policy::guard`), lower-cased. Any of
/// them means a CRITICAL rule refused the operation.
const GUARD_REFUSAL_MARKERS: &[&str] = &[
    "blocked by rule ",
    "forbidden by rule ",
    "required by rule ",
    "matches forbidden pattern",
    "violates utf-8 policy",
    "has an invalid guard",
    "ax_guard only allows paths inside",
    "(rule ",
];

/// Whether lower-cased stderr text is an `ax policy guard` refusal.
fn is_guard_refusal(lower: &str) -> bool {
    GUARD_REFUSAL_MARKERS.iter().any(|m| lower.contains(m))
}

/// The taxonomy code of a CLI exit code. `None` for 0, 1 and 2, which keep
/// their meaning (success, generic failure, usage error) and say nothing
/// about the taxonomy, and for any code outside the table.
pub fn error_code_from_cli_exit(exit_code: i32) -> Option<ErrorCode> {
    if matches!(exit_code, 0..=2) {
        return None;
    }
    ErrorCode::ALL
        .into_iter()
        .find(|c| c.cli_exit_code() == exit_code)
}

/// What the chain does after a transport answered with `code`, for a call
/// that does (`writes`) or does not change state.
pub fn disposition_of(code: ErrorCode, writes: bool) -> Disposition {
    Failure::from_error_code(code, code.as_str()).disposition_for(writes)
}

/// What a writer does once it has looked up an uncertain write
/// ([`Outcome::reconcile`]) by its operation id. The status is the one the
/// lookup answers (`ax_remember action=status`, `ax offline status
/// --operation`): `committed`, `pending`, `unknown`, or a status of a write
/// set aside (`conflict`, `rejected`, a receipt status).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterReconcile {
    /// It took effect: never write it again.
    Done,
    /// It waits in the offline spool under the same id; the next sync
    /// imports it. Do not write it again.
    Wait,
    /// Nothing was written under this id: the same operation (same id) may
    /// be sent again over the transport that answered uncertainly.
    RetrySameOperation,
    /// It was set aside without being applied: a person decides.
    Review,
}

/// The step after reconciling an uncertain write whose lookup answered
/// `status`. Only `unknown` allows a retry, and only of the same operation
/// id (P04 decision 2): an uncertain write is never repeated blindly or
/// under a new identity. An unrecognised status is treated as set aside.
pub fn after_reconcile(status: &str) -> AfterReconcile {
    match status {
        "committed" => AfterReconcile::Done,
        "pending" => AfterReconcile::Wait,
        "unknown" => AfterReconcile::RetrySameOperation,
        _ => AfterReconcile::Review,
    }
}

/// The operating modes the agent reports (SPEC.md section 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Connected,
    Degraded,
    Offline,
    Recovering,
    Unpersisted,
    Blocked,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "CONNECTED",
            Self::Degraded => "DEGRADED",
            Self::Offline => "OFFLINE",
            Self::Recovering => "RECOVERING",
            Self::Unpersisted => "UNPERSISTED",
            Self::Blocked => "BLOCKED",
        }
    }

    /// The status lines shown to the user, once per change of mode.
    pub fn status_lines(self) -> [&'static str; 2] {
        match self {
            Self::Connected => ["AX: CONNECTED", "Memory persistence: acknowledged via MCP."],
            Self::Degraded => ["AX: DEGRADED", "Memory persistence: acknowledged via CLI."],
            Self::Offline => [
                "AX: OFFLINE",
                "Memory persistence: local event published. Synchronization: pending.",
            ],
            Self::Recovering => ["AX: RECOVERING", "Offline events are being reconciled."],
            Self::Unpersisted => ["AX: UNPERSISTED", "Memory could not be persisted."],
            Self::Blocked => [
                "AX: BLOCKED",
                "Persistence prevented by authorization or policy.",
            ],
        }
    }
}

/// Which transports a project permits. Policy wins over agent preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    pub mcp: bool,
    pub cli: bool,
    pub rest: bool,
    pub spool: bool,
}

impl Default for Permissions {
    fn default() -> Self {
        Self {
            mcp: true,
            cli: true,
            rest: true,
            spool: true,
        }
    }
}

impl Permissions {
    /// No transport permitted.
    pub const NONE: Permissions = Permissions {
        mcp: false,
        cli: false,
        rest: false,
        spool: false,
    };

    pub fn allows(self, t: Transport) -> bool {
        match t {
            Transport::Mcp => self.mcp,
            Transport::Cli => self.cli,
            Transport::Rest => self.rest,
            Transport::Spool => self.spool,
        }
    }

    pub fn set(&mut self, t: Transport, allowed: bool) {
        match t {
            Transport::Mcp => self.mcp = allowed,
            Transport::Cli => self.cli = allowed,
            Transport::Rest => self.rest = allowed,
            Transport::Spool => self.spool = allowed,
        }
    }
}

/// Retry and availability budget for one turn (C.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Attempts on a busy transport before it counts as unavailable.
    pub busy_attempts: u32,
    /// First pause after a busy answer; doubles each time.
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    /// How long an unavailable transport is skipped before it is probed again.
    pub unavailable_for: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            busy_attempts: 3,
            initial_backoff: Duration::from_millis(100),
            max_backoff: Duration::from_secs(2),
            unavailable_for: Duration::from_secs(60),
        }
    }
}

impl RetryPolicy {
    /// Pause before busy attempt `n` (1-based).
    pub fn backoff(&self, attempt: u32) -> Duration {
        let factor = 1u32 << attempt.saturating_sub(1).min(16);
        self.initial_backoff
            .saturating_mul(factor)
            .min(self.max_backoff)
    }
}

/// Remembers, for one agent turn or process, which transports failed so a
/// dead transport is not probed again on every write, and which mode was last
/// reported so the status lines appear only when the mode changes.
#[derive(Debug, Clone)]
pub struct Availability {
    policy: RetryPolicy,
    down_since: [Option<Instant>; 4],
    reported: Option<Mode>,
}

impl Availability {
    pub fn new(policy: RetryPolicy) -> Self {
        Self {
            policy,
            down_since: [None; 4],
            reported: None,
        }
    }

    pub fn policy(&self) -> &RetryPolicy {
        &self.policy
    }

    fn slot(t: Transport) -> usize {
        match t {
            Transport::Mcp => 0,
            Transport::Cli => 1,
            Transport::Rest => 2,
            Transport::Spool => 3,
        }
    }

    /// False while `t` is inside its skip window after a failure.
    pub fn should_try(&self, t: Transport, now: Instant) -> bool {
        match self.down_since[Self::slot(t)] {
            None => true,
            Some(since) => now.duration_since(since) >= self.policy.unavailable_for,
        }
    }

    pub fn mark_down(&mut self, t: Transport, now: Instant) {
        self.down_since[Self::slot(t)] = Some(now);
    }

    /// A transport answered again (C.6.3 recovery detection). Returns true
    /// when it had been down.
    pub fn mark_up(&mut self, t: Transport) -> bool {
        self.down_since[Self::slot(t)].take().is_some()
    }

    /// The status lines to show for `mode`, or `None` when that mode was
    /// already reported (no repeated transport errors, request section 7.3).
    pub fn report(&mut self, mode: Mode) -> Option<[&'static str; 2]> {
        if self.reported == Some(mode) {
            return None;
        }
        self.reported = Some(mode);
        Some(mode.status_lines())
    }
}

impl Default for Availability {
    fn default() -> Self {
        Self::new(RetryPolicy::default())
    }
}

/// One attempt's record, for diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub transport: Transport,
    pub failure: Option<&'static str>,
}

/// The result of persisting one operation through the chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub mode: Mode,
    /// The transport that acknowledged, if any.
    pub acknowledged_by: Option<Transport>,
    pub attempts: Vec<Attempt>,
    /// Set when the outcome is ambiguous: the operation id to reconcile.
    pub reconcile: bool,
}

/// Run `attempt` against each permitted transport in [`Transport::PRIORITY`]
/// order and apply the failure rules. `attempt` receives the transport and
/// must reuse the same operation id on every call; `sleep` is injected for
/// tests.
pub fn persist<F, S>(
    permissions: Permissions,
    availability: &mut Availability,
    attempt: F,
    sleep: S,
) -> Outcome
where
    F: FnMut(Transport) -> Result<(), Failure>,
    S: FnMut(Duration),
{
    persist_in(
        &Transport::PRIORITY,
        permissions,
        availability,
        attempt,
        sleep,
    )
}

/// [`persist`] over an explicit `order`: a configured order
/// ([`crate::config::TransportConfig::order`]) or the transports a
/// [`crate::resolve::Resolution`] returned. A transport that `permissions`
/// forbids is never tried, whatever `order` says; a repeated transport is
/// tried once.
pub fn persist_in<F, S>(
    order: &[Transport],
    permissions: Permissions,
    availability: &mut Availability,
    mut attempt: F,
    mut sleep: S,
) -> Outcome
where
    F: FnMut(Transport) -> Result<(), Failure>,
    S: FnMut(Duration),
{
    let mut attempts = Vec::new();
    let mut seen: Vec<Transport> = Vec::new();
    for &transport in order {
        if seen.contains(&transport) {
            continue;
        }
        seen.push(transport);
        if !permissions.allows(transport) {
            continue;
        }
        if !availability.should_try(transport, Instant::now()) {
            attempts.push(Attempt {
                transport,
                failure: Some("skipped_recently_unavailable"),
            });
            continue;
        }
        let mut busy = 0;
        loop {
            match attempt(transport) {
                Ok(()) => {
                    availability.mark_up(transport);
                    attempts.push(Attempt {
                        transport,
                        failure: None,
                    });
                    return Outcome {
                        mode: transport.acknowledged_mode(),
                        acknowledged_by: Some(transport),
                        attempts,
                        reconcile: false,
                    };
                }
                Err(failure) => {
                    attempts.push(Attempt {
                        transport,
                        failure: Some(failure.code()),
                    });
                    match failure.disposition() {
                        Disposition::RetrySame
                            if busy + 1 < availability.policy().busy_attempts =>
                        {
                            busy += 1;
                            sleep(availability.policy().backoff(busy));
                        }
                        Disposition::RetrySame | Disposition::FallBack => {
                            availability.mark_down(transport, Instant::now());
                            break;
                        }
                        Disposition::Reconcile => {
                            // The write may have landed. Do not repeat it
                            // anywhere under a new identity; the caller keeps
                            // the operation id and reconciles.
                            return Outcome {
                                mode: Mode::Unpersisted,
                                acknowledged_by: None,
                                attempts,
                                reconcile: true,
                            };
                        }
                        Disposition::Stop => {
                            return Outcome {
                                mode: failure.stop_mode(),
                                acknowledged_by: None,
                                attempts,
                                reconcile: false,
                            };
                        }
                    }
                }
            }
        }
    }
    let mode = if order.iter().all(|t| !permissions.allows(*t)) {
        Mode::Blocked
    } else {
        Mode::Unpersisted
    };
    Outcome {
        mode,
        acknowledged_by: None,
        attempts,
        reconcile: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn run(
        permissions: Permissions,
        answers: &[(Transport, Result<(), Failure>)],
    ) -> (Outcome, Vec<Transport>, Vec<Duration>) {
        let calls = RefCell::new(Vec::new());
        let mut queue: Vec<(Transport, Result<(), Failure>)> = answers.to_vec();
        let mut sleeps = Vec::new();
        let mut availability = Availability::default();
        let outcome = persist(
            permissions,
            &mut availability,
            |t| {
                calls.borrow_mut().push(t);
                let i = queue
                    .iter()
                    .position(|(qt, _)| *qt == t)
                    .expect("unexpected transport call");
                queue.remove(i).1
            },
            |d| sleeps.push(d),
        );
        (outcome, calls.into_inner(), sleeps)
    }

    #[test]
    fn mcp_first_when_it_works() {
        let (o, calls, _) = run(Permissions::default(), &[(Transport::Mcp, Ok(()))]);
        assert_eq!(o.mode, Mode::Connected);
        assert_eq!(calls, vec![Transport::Mcp]);
    }

    #[test]
    fn cli_when_mcp_is_unavailable() {
        let (o, calls, _) = run(
            Permissions::default(),
            &[
                (Transport::Mcp, Err(Failure::Unavailable("down".into()))),
                (Transport::Cli, Ok(())),
            ],
        );
        assert_eq!(o.mode, Mode::Degraded);
        assert_eq!(calls, vec![Transport::Mcp, Transport::Cli]);
    }

    // P04-R01: REST joined `Transport::PRIORITY` between the CLI and the
    // spool, so the chain now asks REST before it spools. These tests answer
    // REST as unavailable (no remote host, ADR-003) to keep pinning the spool
    // fallback, and count four attempts instead of three.
    #[test]
    fn spool_when_both_are_unavailable() {
        let (o, calls, _) = run(
            Permissions::default(),
            &[
                (Transport::Mcp, Err(Failure::Unavailable("down".into()))),
                (Transport::Cli, Err(Failure::MissingExecutable)),
                (
                    Transport::Rest,
                    Err(Failure::Unavailable("no remote host".into())),
                ),
                (Transport::Spool, Ok(())),
            ],
        );
        assert_eq!(o.mode, Mode::Offline);
        assert_eq!(o.acknowledged_by, Some(Transport::Spool));
        assert_eq!(calls, Transport::PRIORITY.to_vec());
    }

    #[test]
    fn nothing_works_is_unpersisted_not_silence() {
        let (o, _, _) = run(
            Permissions::default(),
            &[
                (Transport::Mcp, Err(Failure::Unavailable("down".into()))),
                (Transport::Cli, Err(Failure::MissingExecutable)),
                (
                    Transport::Rest,
                    Err(Failure::Unavailable("no remote host".into())),
                ),
                (
                    Transport::Spool,
                    Err(Failure::Unavailable("read-only".into())),
                ),
            ],
        );
        assert_eq!(o.mode, Mode::Unpersisted);
        assert_eq!(o.attempts.len(), 4);
    }

    #[test]
    fn the_default_order_is_mcp_cli_rest_offline() {
        assert_eq!(
            Transport::PRIORITY.map(Transport::as_str),
            ["mcp", "cli", "rest", "offline"]
        );
        for t in Transport::PRIORITY {
            assert_eq!(Transport::parse(t.as_str()), Some(t));
        }
        assert_eq!(Transport::parse("spool"), None);
        assert_eq!(Transport::parse("MCP"), None);
    }

    #[test]
    fn rest_acknowledges_when_mcp_and_cli_are_unavailable() {
        let (o, calls, _) = run(
            Permissions::default(),
            &[
                (Transport::Mcp, Err(Failure::Unavailable("down".into()))),
                (Transport::Cli, Err(Failure::MissingExecutable)),
                (Transport::Rest, Ok(())),
            ],
        );
        assert_eq!(o.acknowledged_by, Some(Transport::Rest));
        assert_eq!(o.mode, Mode::Degraded);
        assert_eq!(calls, vec![Transport::Mcp, Transport::Cli, Transport::Rest]);
        assert_eq!(
            Transport::Rest.acknowledgement_line(),
            "Memory persistence: acknowledged via REST."
        );
    }

    #[test]
    fn an_explicit_order_is_followed_and_forbidden_transports_skipped() {
        let mut availability = Availability::default();
        let mut calls = Vec::new();
        let perms = Permissions {
            cli: false,
            ..Permissions::default()
        };
        let o = persist_in(
            &[
                Transport::Rest,
                Transport::Cli,
                Transport::Mcp,
                Transport::Rest,
            ],
            perms,
            &mut availability,
            |t| {
                calls.push(t);
                match t {
                    Transport::Mcp => Ok(()),
                    _ => Err(Failure::Unavailable("down".into())),
                }
            },
            |_| {},
        );
        assert_eq!(calls, vec![Transport::Rest, Transport::Mcp]);
        assert_eq!(o.acknowledged_by, Some(Transport::Mcp));
        let o = persist_in(
            &[Transport::Cli],
            perms,
            &mut availability,
            |_| panic!("a forbidden transport was tried"),
            |_| {},
        );
        assert_eq!(o.mode, Mode::Blocked);
    }

    #[test]
    fn a_refusal_never_falls_back() {
        for (failure, mode) in [
            (Failure::PolicyDenied("org".into()), Mode::Blocked),
            (Failure::Unauthorized("token".into()), Mode::Blocked),
            (Failure::WrongProject, Mode::Blocked),
            (Failure::Invalid("bad".into()), Mode::Unpersisted),
        ] {
            let (o, calls, _) = run(Permissions::default(), &[(Transport::Mcp, Err(failure))]);
            assert_eq!(o.mode, mode);
            assert_eq!(calls, vec![Transport::Mcp], "fell back after a refusal");
        }
    }

    #[test]
    fn an_ambiguous_write_is_reconciled_not_repeated() {
        let (o, calls, _) = run(
            Permissions::default(),
            &[(
                Transport::Mcp,
                Err(Failure::Ambiguous("timeout after send".into())),
            )],
        );
        assert!(o.reconcile);
        assert_eq!(calls, vec![Transport::Mcp]);
    }

    #[test]
    fn busy_retries_with_backoff_then_falls_back() {
        let (o, calls, sleeps) = run(
            Permissions::default(),
            &[
                (Transport::Mcp, Err(Failure::Busy)),
                (Transport::Mcp, Err(Failure::Busy)),
                (Transport::Mcp, Err(Failure::Busy)),
                (Transport::Cli, Ok(())),
            ],
        );
        assert_eq!(o.mode, Mode::Degraded);
        assert_eq!(calls.iter().filter(|t| **t == Transport::Mcp).count(), 3);
        assert_eq!(
            sleeps,
            vec![Duration::from_millis(100), Duration::from_millis(200)]
        );
    }

    #[test]
    fn a_forbidden_transport_is_not_tried() {
        // P04-R01: `Permissions` gained `rest`; it is forbidden here too, so
        // the test keeps pinning the CLI being skipped between MCP and spool.
        let perms = Permissions {
            mcp: true,
            cli: false,
            rest: false,
            spool: true,
        };
        let (o, calls, _) = run(
            perms,
            &[
                (Transport::Mcp, Err(Failure::Unavailable("down".into()))),
                (Transport::Spool, Ok(())),
            ],
        );
        assert_eq!(calls, vec![Transport::Mcp, Transport::Spool]);
        assert_eq!(o.mode, Mode::Offline);
        let (o, calls, _) = run(Permissions::NONE, &[]);
        assert!(calls.is_empty());
        assert_eq!(o.mode, Mode::Blocked);
    }

    #[test]
    fn failure_and_error_code_map_both_ways() {
        for code in ErrorCode::ALL {
            let failure = Failure::from_error_code(code, "detail");
            assert_eq!(failure.error_code(), code, "{code:?}");
            // Exit code 1 is the generic failure, classified by its text; a
            // text that says nothing is `internal` (fail closed, P04-R05-F03).
            assert_eq!(
                Failure::from_cli_exit(code.cli_exit_code(), "").error_code(),
                code
            );
        }
        assert_eq!(
            Failure::MissingExecutable.error_code(),
            ErrorCode::Unavailable
        );
        assert_eq!(Failure::Busy.error_code(), ErrorCode::Unavailable);
        assert_eq!(Failure::WrongProject.error_code(), ErrorCode::Invalid);
        assert_eq!(
            Failure::IncompatibleVersion("v0".into()).error_code(),
            ErrorCode::Unsupported
        );
        for exit in [0, 1, 2, 12, -1] {
            assert_eq!(error_code_from_cli_exit(exit), None, "{exit}");
        }
        assert_eq!(error_code_from_cli_exit(8), Some(ErrorCode::Prohibited));
    }

    #[test]
    fn refusal_codes_stop_the_chain() {
        for code in [
            ErrorCode::Prohibited,
            ErrorCode::Unauthorised,
            ErrorCode::Unauthenticated,
            ErrorCode::Invalid,
            ErrorCode::Conflict,
        ] {
            for writes in [true, false] {
                assert_eq!(disposition_of(code, writes), Disposition::Stop, "{code:?}");
            }
            let (o, calls, _) = run(
                Permissions::default(),
                &[(Transport::Mcp, Err(Failure::from_error_code(code, "no")))],
            );
            assert_eq!(calls, vec![Transport::Mcp], "{code:?} fell through");
            assert!(o.acknowledged_by.is_none());
            assert!(!o.reconcile);
        }
        for code in [
            ErrorCode::Prohibited,
            ErrorCode::Unauthorised,
            ErrorCode::Unauthenticated,
        ] {
            assert_eq!(
                Failure::from_error_code(code, "no").stop_mode(),
                Mode::Blocked
            );
        }
    }

    #[test]
    fn only_unavailable_falls_through() {
        assert_eq!(
            disposition_of(ErrorCode::Unavailable, true),
            Disposition::FallBack
        );
        let (o, calls, _) = run(
            Permissions::default(),
            &[
                (
                    Transport::Mcp,
                    Err(Failure::from_error_code(ErrorCode::Unavailable, "down")),
                ),
                (Transport::Cli, Ok(())),
            ],
        );
        assert_eq!(calls, vec![Transport::Mcp, Transport::Cli]);
        assert_eq!(o.acknowledged_by, Some(Transport::Cli));
    }

    #[test]
    fn an_uncertain_write_goes_to_reconcile_never_to_a_retry() {
        assert_eq!(
            disposition_of(ErrorCode::TimeoutUncertain, true),
            Disposition::Reconcile
        );
        // A read has no effect to reconcile.
        assert_eq!(
            disposition_of(ErrorCode::TimeoutUncertain, false),
            Disposition::FallBack
        );
        let (o, calls, sleeps) = run(
            Permissions::default(),
            &[(
                Transport::Mcp,
                Err(Failure::from_error_code(ErrorCode::TimeoutUncertain, "t")),
            )],
        );
        assert!(o.reconcile);
        assert_eq!(calls, vec![Transport::Mcp]);
        assert!(sleeps.is_empty(), "an uncertain write was retried");
    }

    #[test]
    fn a_dead_transport_is_skipped_for_the_rest_of_the_window() {
        let mut availability = Availability::default();
        let mut mcp_calls = 0;
        for _ in 0..5 {
            persist(
                Permissions::default(),
                &mut availability,
                |t| match t {
                    Transport::Mcp => {
                        mcp_calls += 1;
                        Err(Failure::Unavailable("down".into()))
                    }
                    _ => Ok(()),
                },
                |_| {},
            );
        }
        assert_eq!(mcp_calls, 1, "MCP probed again inside its skip window");
        assert!(availability.should_try(Transport::Mcp, Instant::now() + Duration::from_secs(61)));
        assert!(availability.mark_up(Transport::Mcp));
        assert!(!availability.mark_up(Transport::Mcp));
    }

    #[test]
    fn status_lines_appear_once_per_mode_change() {
        let mut availability = Availability::default();
        assert_eq!(
            availability.report(Mode::Offline),
            Some([
                "AX: OFFLINE",
                "Memory persistence: local event published. Synchronization: pending."
            ])
        );
        assert_eq!(availability.report(Mode::Offline), None);
        assert!(availability.report(Mode::Recovering).is_some());
        for m in [
            Mode::Connected,
            Mode::Degraded,
            Mode::Offline,
            Mode::Recovering,
            Mode::Unpersisted,
            Mode::Blocked,
        ] {
            assert_eq!(m.status_lines()[0], format!("AX: {}", m.as_str()));
        }
    }

    #[test]
    fn cli_failures_are_classified() {
        use std::io::ErrorKind;
        assert_eq!(
            Failure::from_cli(Some(ErrorKind::NotFound), ""),
            Failure::MissingExecutable
        );
        assert_eq!(
            Failure::from_cli(None, "Error: database is locked"),
            Failure::Busy
        );
        assert!(matches!(
            Failure::from_cli(None, "error: unrecognized subcommand 'offline'"),
            Failure::UnsupportedOperation(_)
        ));
        assert!(matches!(
            Failure::from_cli(None, "403 Forbidden"),
            Failure::Unauthorized(_)
        ));
        assert!(matches!(
            Failure::from_cli(None, "write denied by policy"),
            Failure::PolicyDenied(_)
        ));
        // P04-R05-F03: an exit text nobody knows stops the chain, for a
        // write and for a read; it never passes for "unavailable".
        assert_eq!(
            Failure::from_cli(None, "boom"),
            Failure::Internal("cli failed".into())
        );
        for writes in [true, false] {
            assert_eq!(
                Failure::from_cli_exit(1, "boom").disposition_for(writes),
                Disposition::Stop
            );
        }
        // Only availability texts and a missing executable fall through.
        assert_eq!(
            Failure::from_cli(None, "Error: project not initialized - run ax init").disposition(),
            Disposition::FallBack
        );
        assert_eq!(
            Failure::from_cli_exit(127, "sh: ax: command not found"),
            Failure::MissingExecutable
        );
        assert_eq!(
            Failure::from_cli(None, "bash: ax: command not found"),
            Failure::MissingExecutable
        );
    }

    /// P04-R05-F03: every refusal `ax policy guard` prints (exit 1,
    /// `<rule>: <message>` on stderr, texts of `ax_policy::guard`) is
    /// `prohibited` and stops the chain in BLOCKED; a guard refusal never
    /// falls through to another transport, recognised or not.
    #[test]
    fn a_guard_refusal_never_falls_through() {
        let refusals = [
            "no-secrets: Writing sensitive path blocked by rule no-secrets",
            "no-secrets: Deleting sensitive path blocked by rule no-secrets",
            "no-pem: Path matches forbidden pattern '**/*.pem' (rule no-pem)",
            "no-eval: Content matches pattern forbidden by rule no-eval",
            "auth: Missing content required by rule auth for this path",
            "utf8: File encoding violates UTF-8 policy (UTF-8 BOM detected)",
            "skills: Required skill 'old-coder' is missing, disabled, not approved, or not alwaysApply (rule skills)",
            "broken: CRITICAL rule broken has an invalid guard: rule glob '[' is invalid; fix the rule before writing",
            "outside-project: /etc/x is outside the project /p; ax_guard only allows paths inside it",
        ];
        for text in refusals {
            let failure = Failure::from_cli_exit(1, text);
            assert_eq!(
                failure,
                Failure::PolicyDenied("cli policy guard".into()),
                "{text}"
            );
            assert_eq!(failure.error_code(), ErrorCode::Prohibited, "{text}");
            assert_eq!(failure.stop_mode(), Mode::Blocked, "{text}");
            for writes in [true, false] {
                assert_eq!(failure.disposition_for(writes), Disposition::Stop, "{text}");
            }
        }
        // A guard message of a shape not listed here still stops.
        let unknown = Failure::from_cli_exit(1, "house-rule: a message this build has never seen");
        assert_eq!(unknown.disposition_for(true), Disposition::Stop);
        // The chain never reaches the spool after a guard refusal on the CLI.
        let mut tried = Vec::new();
        let outcome = persist_in(
            &[Transport::Cli, Transport::Spool],
            Permissions::default(),
            &mut Availability::default(),
            |t| {
                tried.push(t);
                match t {
                    Transport::Cli => Err(Failure::from_cli_exit(1, refusals[0])),
                    _ => Ok(()),
                }
            },
            |_| {},
        );
        assert_eq!(tried, vec![Transport::Cli]);
        assert_eq!(outcome.mode, Mode::Blocked);
        assert_eq!(outcome.acknowledged_by, None);
    }
}
