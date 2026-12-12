//! Per-connection record of which policy bodies preflight already delivered.
//!
//! The daemon shares one engine across connections, so state is keyed by
//! connection id (stdio uses 0). A new chat or a long pause starts over,
//! because the agent's context no longer holds the earlier bodies.

use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const DEFAULT_TTL: Duration = Duration::from_secs(1800);

#[derive(Debug, Default, Clone)]
struct Entry {
    client_name: String,
    chat_id: Option<String>,
    delivered: HashMap<String, u64>,
    last_seen: Option<Instant>,
    chat_session: Option<String>,
    context_epoch: Option<String>,
    context_namespace: Option<String>,
    contexts: Vec<AgentContext>,
    shown_once: std::collections::BTreeSet<String>,
    /// Unix ms of the last delivery recorded on this connection.
    recorded_ms: Option<i64>,
}

/// What one agent context window received: the bodies sent under its
/// `<ax_ctx id=…>` marker. Only a caller that passes the marker back gets
/// references instead of bodies; a subagent, a new process or an agent after
/// a compaction passes none (or an old one) and gets the bodies again.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentContext {
    pub id: String,
    #[serde(default)]
    pub delivered: HashMap<String, u64>,
    /// Unix ms of the last preflight under this marker.
    #[serde(default)]
    pub touched_ms: i64,
}

/// Contexts kept per connection; the oldest goes first.
pub const MAX_CONTEXTS: usize = 16;
/// A marker not used for this long is forgotten.
pub const CONTEXT_MAX_AGE_MS: i64 = 24 * 3_600_000;

/// What preflight gets for the caller's context marker.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContextView {
    pub client_name: String,
    /// Bodies this context already holds; empty without a known marker.
    pub delivered: HashMap<String, u64>,
    /// The marker to return: the caller's when known, else a new one.
    pub ctx_id: String,
    /// True when the caller's marker was known and still valid.
    pub known: bool,
    /// Notices already shown once in this session (`audits`, `budget`).
    pub shown_once: Vec<String>,
    /// For a caller without a known marker: the bodies this connection sent
    /// within the TTL and after the last compaction. Always-apply rules among
    /// them go out as a one-line reminder ([`ax_policy::format::InjectOptions::reminded`]).
    pub connection_delivered: HashMap<String, u64>,
}

/// A new context marker.
pub fn mint_context_id() -> String {
    format!("c_{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

/// One connection's state, serializable (see [`PolicySessions::snapshot`]).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConnectionState {
    #[serde(default)]
    pub client_name: String,
    #[serde(default)]
    pub chat_id: Option<String>,
    #[serde(default)]
    pub delivered: HashMap<String, u64>,
    /// Unix milliseconds of the connection's last preflight view.
    #[serde(default)]
    pub last_seen_ms: Option<i64>,
    #[serde(default)]
    pub chat_session: Option<String>,
    #[serde(default)]
    pub context_epoch: Option<String>,
    #[serde(default)]
    pub context_namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contexts: Vec<AgentContext>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub shown_once: std::collections::BTreeSet<String>,
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Default)]
pub struct PolicySessions {
    entries: HashMap<u64, Entry>,
    active: u64,
}

/// What preflight needs to know about the current connection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionView {
    pub client_name: String,
    pub delivered: HashMap<String, u64>,
}

impl PolicySessions {
    pub fn set_active(&mut self, connection: u64) {
        self.active = connection;
    }

    /// `initialize` starts a fresh agent context.
    pub fn begin(&mut self, client_name: &str) {
        self.entries.insert(
            self.active,
            Entry {
                client_name: client_name.to_string(),
                ..Entry::default()
            },
        );
    }

    /// A modern request names its client on every call. Unlike `begin`, this
    /// keeps what the connection's agent already received.
    pub fn set_client_name(&mut self, client_name: &str) {
        let entry = self.entries.entry(self.active).or_default();
        if entry.client_name != client_name {
            entry.client_name = client_name.to_string();
        }
    }

    /// The client name the active connection sent in `initialize`; empty when unknown.
    pub fn client_name(&self) -> &str {
        self.entries
            .get(&self.active)
            .map_or("", |entry| entry.client_name.as_str())
    }

    pub fn view(&mut self, chat_id: Option<&str>, now: Instant, ttl: Duration) -> SessionView {
        let entry = self.entries.entry(self.active).or_default();
        let expired = entry
            .last_seen
            .is_some_and(|seen| now.duration_since(seen) > ttl);
        let chat_changed = entry.chat_id.as_deref() != chat_id;
        if expired || chat_changed {
            entry.delivered.clear();
            entry.chat_id = chat_id.map(str::to_string);
        }
        if chat_changed {
            entry.shown_once.clear();
        }
        entry.last_seen = Some(now);
        SessionView {
            client_name: entry.client_name.clone(),
            delivered: entry.delivered.clone(),
        }
    }

    /// The view for a caller that passed `ctx` (or none). The marker is known
    /// when this connection issued it, it was used within
    /// [`CONTEXT_MAX_AGE_MS`], and no compaction or clear was reported after
    /// its last use (`reset_after_ms`, from the agent's hook).
    pub fn view_context(
        &mut self,
        chat_id: Option<&str>,
        ctx: Option<&str>,
        now: Instant,
        ttl: Duration,
        reset_after_ms: Option<i64>,
    ) -> ContextView {
        let base = self.view(chat_id, now, ttl);
        let now_ms = unix_ms();
        let entry = self.entries.entry(self.active).or_default();
        // A compaction or clear after the last delivery: the agent lost the bodies.
        let reset_since_delivery = reset_after_ms
            .is_some_and(|reset| entry.recorded_ms.is_none_or(|at| at <= reset));
        let connection_delivered = if reset_since_delivery {
            HashMap::new()
        } else {
            base.delivered.clone()
        };
        entry
            .contexts
            .retain(|c| now_ms - c.touched_ms <= CONTEXT_MAX_AGE_MS);
        let found = ctx
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .and_then(|id| entry.contexts.iter().position(|c| c.id == id));
        let valid = found
            .filter(|&i| reset_after_ms.is_none_or(|reset| entry.contexts[i].touched_ms > reset));
        let (ctx_id, delivered, known) = match (found, valid) {
            (_, Some(i)) => (
                entry.contexts[i].id.clone(),
                entry.contexts[i].delivered.clone(),
                true,
            ),
            (Some(i), None) => {
                // Compacted or cleared: the marker stays, its bodies are sent again.
                entry.contexts[i].delivered.clear();
                (entry.contexts[i].id.clone(), HashMap::new(), false)
            }
            (None, None) => {
                let id = mint_context_id();
                entry.contexts.push(AgentContext {
                    id: id.clone(),
                    delivered: HashMap::new(),
                    touched_ms: now_ms,
                });
                if entry.contexts.len() > MAX_CONTEXTS {
                    entry
                        .contexts
                        .sort_by_key(|c| std::cmp::Reverse(c.touched_ms));
                    entry.contexts.truncate(MAX_CONTEXTS);
                }
                (id, HashMap::new(), false)
            }
        };
        if let Some(c) = entry.contexts.iter_mut().find(|c| c.id == ctx_id) {
            c.touched_ms = now_ms;
        }
        ContextView {
            client_name: base.client_name,
            connection_delivered: if known {
                HashMap::new()
            } else {
                connection_delivered
            },
            delivered,
            ctx_id,
            known,
            shown_once: entry.shown_once.iter().cloned().collect(),
        }
    }

    /// Add `delivered` to the context `ctx_id` (and to the connection's own record).
    pub fn record_context(&mut self, ctx_id: &str, delivered: Vec<(String, u64)>) {
        let entry = self.entries.entry(self.active).or_default();
        let now_ms = unix_ms();
        match entry.contexts.iter_mut().find(|c| c.id == ctx_id) {
            Some(c) => {
                c.delivered.extend(delivered.iter().cloned());
                c.touched_ms = now_ms;
            }
            None => entry.contexts.push(AgentContext {
                id: ctx_id.to_string(),
                delivered: delivered.iter().cloned().collect(),
                touched_ms: now_ms,
            }),
        }
        entry.delivered.extend(delivered);
        entry.recorded_ms = Some(now_ms);
    }

    /// Remember that a once-per-session notice (`audits`, `budget`) was shown.
    pub fn mark_shown(&mut self, names: impl IntoIterator<Item = String>) {
        self.entries
            .entry(self.active)
            .or_default()
            .shown_once
            .extend(names);
    }

    pub fn record(&mut self, delivered: impl IntoIterator<Item = (String, u64)>) {
        let entry = self.entries.entry(self.active).or_default();
        entry.delivered.extend(delivered);
        entry.recorded_ms = Some(unix_ms());
    }

    /// The active connection's state, for a client that is a new process each
    /// call (`ax tool`, `ax preflight`): saved after a call, restored before the next.
    pub fn snapshot(&self) -> ConnectionState {
        let entry = self.entries.get(&self.active).cloned().unwrap_or_default();
        let now_ms = unix_ms();
        ConnectionState {
            client_name: entry.client_name,
            chat_id: entry.chat_id,
            delivered: entry.delivered,
            last_seen_ms: entry
                .last_seen
                .map(|seen| now_ms - seen.elapsed().as_millis() as i64),
            chat_session: entry.chat_session,
            context_epoch: entry.context_epoch,
            context_namespace: entry.context_namespace,
            contexts: entry.contexts,
            shown_once: entry.shown_once,
        }
    }

    /// Make `state` the active connection's state (see [`Self::snapshot`]).
    pub fn restore(&mut self, state: ConnectionState) {
        let now = Instant::now();
        let last_seen = state.last_seen_ms.map(|ms| {
            let age = u64::try_from(unix_ms() - ms).unwrap_or(0);
            now.checked_sub(Duration::from_millis(age)).unwrap_or(now)
        });
        self.entries.insert(
            self.active,
            Entry {
                client_name: state.client_name,
                chat_id: state.chat_id,
                delivered: state.delivered,
                last_seen,
                chat_session: state.chat_session,
                context_epoch: state.context_epoch,
                context_namespace: state.context_namespace,
                // The last delivery: the newest context that received a body.
                recorded_ms: state
                    .contexts
                    .iter()
                    .filter(|c| !c.delivered.is_empty())
                    .map(|c| c.touched_ms)
                    .max(),
                contexts: state.contexts,
                shown_once: state.shown_once,
            },
        );
    }

    /// A context epoch is independent of durable chat identity. Reset invalidates
    /// delivery acknowledgements and graph reuse without deleting durable notes.
    pub fn observe_context(&mut self, epoch: Option<&str>, reset: bool) -> (String, bool) {
        let entry = self.entries.entry(self.active).or_default();
        let changed = reset
            || entry.context_epoch.is_none()
            || epoch.is_some_and(|e| entry.context_epoch.as_deref() != Some(e));
        // An explicit reset or a new epoch says the agent lost its context: no
        // marker it passes back may withhold bodies any more. The first call
        // of a connection (no epoch yet) is not a reset.
        let lost = reset
            || epoch.is_some_and(|e| {
                entry
                    .context_epoch
                    .as_deref()
                    .is_some_and(|known| known != e)
            });
        if lost {
            for context in &mut entry.contexts {
                context.delivered.clear();
            }
        }
        if changed {
            entry.delivered.clear();
            entry.context_namespace = Some(crate::chat_session::mint_session());
            entry.context_epoch = Some(if reset {
                crate::chat_session::mint_session()
            } else {
                epoch
                    .map(str::to_owned)
                    .unwrap_or_else(crate::chat_session::mint_session)
            });
        }
        (entry.context_epoch.clone().unwrap_or_default(), changed)
    }

    pub fn context_namespace(&self) -> Option<String> {
        self.entries.get(&self.active)?.context_namespace.clone()
    }

    /// The chat session this connection used last.
    pub fn connection_session(&self) -> Option<String> {
        self.entries.get(&self.active)?.chat_session.clone()
    }

    pub fn remember_session(&mut self, id: &str) {
        self.entries.entry(self.active).or_default().chat_session = Some(id.to_string());
    }

    pub fn end(&mut self, connection: u64) {
        self.entries.remove(&connection);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TTL: Duration = Duration::from_secs(60);

    fn delivered(pairs: &[(&str, u64)]) -> HashMap<String, u64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn a_caller_without_a_marker_gets_bodies_and_the_same_marker_gets_references() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        s.begin("claude-code");
        let parent = s.view_context(Some("chat"), None, t, TTL, None);
        assert!(!parent.known && parent.delivered.is_empty());
        s.record_context(&parent.ctx_id, vec![("rule:a".into(), 7)]);
        // Same context, marker passed back: references.
        let again = s.view_context(Some("chat"), Some(&parent.ctx_id), t, TTL, None);
        assert!(again.known);
        assert_eq!(again.delivered, delivered(&[("rule:a", 7)]));
        // A subagent on the same connection and chat passes no marker: bodies.
        let sub = s.view_context(Some("chat"), None, t, TTL, None);
        assert!(sub.delivered.is_empty());
        assert_ne!(sub.ctx_id, parent.ctx_id);
        // A wrong marker: bodies, and a fresh marker.
        let wrong = s.view_context(Some("chat"), Some("c_nope"), t, TTL, None);
        assert!(wrong.delivered.is_empty() && !wrong.known);
        assert_ne!(wrong.ctx_id, "c_nope");
    }

    #[test]
    fn a_caller_without_a_marker_learns_what_the_connection_already_sent() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        s.begin("claude-code");
        let first = s.view_context(Some("chat"), None, t, TTL, None);
        assert!(first.connection_delivered.is_empty());
        s.record_context(&first.ctx_id, vec![("rule:a".into(), 7)]);
        let next = s.view_context(Some("chat"), None, t, TTL, None);
        assert!(next.delivered.is_empty(), "no marker: no references");
        assert_eq!(next.connection_delivered, delivered(&[("rule:a", 7)]));
        // A known marker uses its own record, not the connection's.
        let known = s.view_context(Some("chat"), Some(&first.ctx_id), t, TTL, None);
        assert!(known.connection_delivered.is_empty());
        // A compaction after the delivery: nothing counts as held.
        let reset = unix_ms() + 1;
        let compacted = s.view_context(Some("chat"), None, t, TTL, Some(reset));
        assert!(compacted.connection_delivered.is_empty());
        // A new chat or a long pause: nothing either.
        let other = s.view_context(Some("other"), None, t, TTL, None);
        assert!(other.connection_delivered.is_empty());
        s.record_context(&other.ctx_id, vec![("rule:a".into(), 7)]);
        let later = s.view_context(Some("other"), None, t + TTL * 2, TTL, None);
        assert!(later.connection_delivered.is_empty());
    }

    #[test]
    fn a_compaction_after_the_last_use_sends_the_bodies_again() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        let first = s.view_context(None, None, t, TTL, None);
        s.record_context(&first.ctx_id, vec![("rule:a".into(), 7)]);
        let compacted_at = unix_ms() + 1;
        let after = s.view_context(None, Some(&first.ctx_id), t, TTL, Some(compacted_at));
        assert!(!after.known && after.delivered.is_empty());
        assert_eq!(after.ctx_id, first.ctx_id);
    }

    #[test]
    fn contexts_survive_a_snapshot() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        let v = s.view_context(Some("chat"), None, t, TTL, None);
        s.record_context(&v.ctx_id, vec![("rule:a".into(), 7)]);
        s.mark_shown(["audits".to_string()]);
        let mut next = PolicySessions::default();
        next.restore(serde_json::from_value(serde_json::to_value(s.snapshot()).unwrap()).unwrap());
        let again = next.view_context(Some("chat"), Some(&v.ctx_id), t, TTL, None);
        assert!(again.known);
        assert_eq!(again.shown_once, vec!["audits".to_string()]);
    }

    #[test]
    fn reconnect_does_not_reuse_an_explicit_epoch_namespace() {
        let mut s = PolicySessions::default();
        s.begin("cursor");
        s.observe_context(Some("same-epoch"), false);
        let old = s.context_namespace().unwrap();
        s.observe_context(Some("same-epoch"), false);
        assert_eq!(s.context_namespace().unwrap(), old);
        s.begin("cursor");
        s.observe_context(Some("same-epoch"), false);
        assert_ne!(s.context_namespace().unwrap(), old);
    }

    #[test]
    fn records_and_returns_delivered_for_same_chat() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        s.begin("cursor-vscode");
        assert_eq!(s.view(Some("chat-1"), t, TTL).delivered, HashMap::new());
        s.record([("rule:a".to_string(), 7)]);
        let v = s.view(Some("chat-1"), t + Duration::from_secs(5), TTL);
        assert_eq!(v.delivered, delivered(&[("rule:a", 7)]));
        assert_eq!(v.client_name, "cursor-vscode");
    }

    #[test]
    fn new_chat_resets_delivered() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        s.begin("cursor");
        s.view(Some("chat-1"), t, TTL);
        s.record([("rule:a".to_string(), 7)]);
        assert!(s.view(Some("chat-2"), t, TTL).delivered.is_empty());
    }

    #[test]
    fn ttl_expiry_resets_delivered() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        s.begin("cursor");
        s.view(None, t, TTL);
        s.record([("rule:a".to_string(), 7)]);
        assert!(s
            .view(None, t + TTL + Duration::from_secs(1), TTL)
            .delivered
            .is_empty());
    }

    #[test]
    fn initialize_resets_delivered() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        s.begin("cursor");
        s.view(None, t, TTL);
        s.record([("rule:a".to_string(), 7)]);
        s.begin("claude-code");
        let v = s.view(None, t, TTL);
        assert!(v.delivered.is_empty());
        assert_eq!(v.client_name, "claude-code");
    }

    #[test]
    fn connections_are_isolated() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        s.set_active(1);
        s.begin("cursor");
        s.view(None, t, TTL);
        s.record([("rule:a".to_string(), 7)]);
        s.set_active(2);
        s.begin("cursor");
        assert!(s.view(None, t, TTL).delivered.is_empty());
        s.set_active(1);
        assert_eq!(s.view(None, t, TTL).delivered, delivered(&[("rule:a", 7)]));
    }

    #[test]
    fn chat_session_is_per_connection_and_reset_by_initialize() {
        let mut s = PolicySessions::default();
        s.set_active(1);
        s.begin("cursor");
        assert_eq!(s.connection_session(), None);
        s.remember_session("axs_one");
        s.set_active(2);
        assert_eq!(s.connection_session(), None);
        s.remember_session("axs_two");
        s.set_active(1);
        assert_eq!(s.connection_session().as_deref(), Some("axs_one"));
        s.remember_session("axs_three");
        assert_eq!(s.connection_session().as_deref(), Some("axs_three"));
        s.begin("cursor");
        assert_eq!(s.connection_session(), None);
        s.set_active(2);
        s.end(2);
        assert_eq!(s.connection_session(), None);
    }

    #[test]
    fn missing_initialize_still_tracks() {
        let mut s = PolicySessions::default();
        let t = Instant::now();
        s.view(None, t, TTL);
        s.record([("rule:a".to_string(), 7)]);
        assert_eq!(s.view(None, t, TTL).delivered, delivered(&[("rule:a", 7)]));
    }

    #[test]
    fn a_snapshot_restores_what_the_agent_received_and_the_graph_namespace() {
        let mut s = PolicySessions::default();
        s.begin("ax-cli");
        s.observe_context(None, false);
        s.view(Some("chat-1"), Instant::now(), Duration::from_secs(60));
        s.record([("rule:a".to_string(), 7u64)]);
        let saved = s.snapshot();

        let mut next = PolicySessions::default();
        next.restore(serde_json::from_value(serde_json::to_value(&saved).unwrap()).unwrap());
        assert_eq!(next.context_namespace(), s.context_namespace());
        let view = next.view(Some("chat-1"), Instant::now(), Duration::from_secs(60));
        assert_eq!(view.delivered.get("rule:a"), Some(&7));
        assert_eq!(view.client_name, "ax-cli");
        // An unchanged epoch keeps the namespace, so graph replies are reused.
        let before = next.context_namespace();
        next.observe_context(None, false);
        assert_eq!(next.context_namespace(), before);
    }
}
