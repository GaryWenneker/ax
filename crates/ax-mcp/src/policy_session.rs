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
        entry.last_seen = Some(now);
        SessionView {
            client_name: entry.client_name.clone(),
            delivered: entry.delivered.clone(),
        }
    }

    pub fn record(&mut self, delivered: impl IntoIterator<Item = (String, u64)>) {
        self.entries
            .entry(self.active)
            .or_default()
            .delivered
            .extend(delivered);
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
