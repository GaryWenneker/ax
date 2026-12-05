//! Remote client visibility (Phase G, SPEC.md section 5.5).
//!
//! A remote server cannot read a client's spool. A client that uploads
//! reports its own counts; the server keeps the last report per client in
//! `clients.json`. A report is shown as `LAST_KNOWN` with its age, never as
//! a current value, and a client that never reported does not exist here:
//! its state is UNKNOWN, never zero.

use std::fs;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::spool::{Spool, SpoolError};

/// `.ax/offline/clients.json` on the server.
pub const CLIENTS_FILE: &str = "clients.json";
/// Most clients kept; the one heard from longest ago goes first.
pub const MAX_CLIENTS: usize = 256;
/// A report younger than this counts as `RECENT`.
pub const RECENT: Duration = Duration::from_secs(15 * 60);
const MAX_LABEL_CHARS: usize = 80;

/// What a client says about its own spool when it uploads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientReport {
    pub client_id: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub pending: Option<u64>,
    #[serde(default)]
    pub processing: Option<u64>,
    #[serde(default)]
    pub conflicts: Option<u64>,
    #[serde(default)]
    pub rejected: Option<u64>,
    #[serde(default)]
    pub oldest_pending_age_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Stored {
    report: ClientReport,
    /// Server clock when the report arrived (seconds since the Unix epoch).
    received_at: u64,
    uploads: u64,
}

/// One client as the admin page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClientView {
    #[serde(flatten)]
    pub report: ClientReport,
    /// `RECENT` (reported within [`RECENT`]) or `LAST_KNOWN`.
    pub state: &'static str,
    pub reported_at: String,
    pub age_seconds: u64,
    pub uploads: u64,
}

/// Parse and check a report from the network. Unknown keys and bad values
/// are refused; the label is trimmed to printable text.
pub fn parse_report(value: &Value) -> Result<ClientReport, String> {
    let mut report: ClientReport =
        serde_json::from_value(value.clone()).map_err(|e| format!("client report: {e}"))?;
    let id = &report.client_id;
    if !(8..=64).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("client report: client_id is 8 to 64 hex characters".into());
    }
    report.label = report.label.map(|l| {
        l.chars()
            .filter(|c| !c.is_control())
            .take(MAX_LABEL_CHARS)
            .collect::<String>()
            .trim()
            .to_string()
    });
    report.label = report.label.filter(|l| !l.is_empty());
    Ok(report)
}

/// The id a client reports: stable for one spool, says nothing about the
/// machine (a hash of the spool path and its creation time).
pub fn client_id(spool: &Spool) -> String {
    let created = spool
        .manifest()
        .ok()
        .flatten()
        .map(|m| m.created_at)
        .unwrap_or_default();
    let seed = format!("{}\n{created}", spool.root().display());
    blake3::hash(seed.as_bytes()).to_hex()[..16].to_string()
}

fn epoch(t: SystemTime) -> u64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn read(spool: &Spool) -> Vec<Stored> {
    fs::read(spool.root().join(CLIENTS_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Keep `report` as the last word of its client.
pub fn record(spool: &Spool, report: ClientReport, now: SystemTime) -> Result<(), SpoolError> {
    let mut all = read(spool);
    let uploads = match all
        .iter()
        .position(|s| s.report.client_id == report.client_id)
    {
        Some(i) => all.remove(i).uploads + 1,
        None => 1,
    };
    all.push(Stored {
        report,
        received_at: epoch(now),
        uploads,
    });
    all.sort_by_key(|s| std::cmp::Reverse(s.received_at));
    all.truncate(MAX_CLIENTS);
    let bytes = serde_json::to_vec_pretty(&all).map_err(SpoolError::Json)?;
    spool.write_atomic(&spool.root().join(CLIENTS_FILE), &bytes)
}

/// Every client that ever reported, most recent first.
pub fn list(spool: &Spool, now: SystemTime) -> Vec<ClientView> {
    let now_s = epoch(now);
    let mut all = read(spool);
    all.sort_by_key(|s| std::cmp::Reverse(s.received_at));
    all.into_iter()
        .map(|s| {
            let age = now_s.saturating_sub(s.received_at);
            let at = SystemTime::UNIX_EPOCH + Duration::from_secs(s.received_at);
            ClientView {
                report: s.report,
                state: if age <= RECENT.as_secs() {
                    "RECENT"
                } else {
                    "LAST_KNOWN"
                },
                reported_at: chrono::DateTime::<chrono::Utc>::from(at)
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                age_seconds: age,
                uploads: s.uploads,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;
    use serde_json::json;

    #[test]
    fn a_report_is_checked_and_kept_as_last_known() {
        let dir = tempfile::tempdir().unwrap();
        let (spool, _) = Spool::init(dir.path(), Some("p"), Limits::default()).unwrap();
        assert!(parse_report(&json!({"client_id": "not hex!"})).is_err());
        assert!(parse_report(&json!({"client_id": "abcdef12", "bogus": 1})).is_err());
        assert!(parse_report(&json!({"client_id": "abcdef12", "pending": -1})).is_err());
        let report = parse_report(&json!({
            "client_id": "abcdef12",
            "label": "  laptop\u{7}  ",
            "pending": 3,
        }))
        .unwrap();
        assert_eq!(report.label.as_deref(), Some("laptop"));
        // Not given is not zero.
        assert_eq!(report.conflicts, None);

        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        record(&spool, report.clone(), t0).unwrap();
        record(
            &spool,
            ClientReport {
                pending: Some(0),
                ..report
            },
            t0 + Duration::from_secs(60),
        )
        .unwrap();
        let later = list(&spool, t0 + Duration::from_secs(120));
        assert_eq!(later.len(), 1);
        assert_eq!(
            (later[0].state, later[0].uploads, later[0].report.pending),
            ("RECENT", 2, Some(0))
        );
        let much_later = list(&spool, t0 + Duration::from_secs(86_400));
        assert_eq!(much_later[0].state, "LAST_KNOWN");
        assert_eq!(much_later[0].age_seconds, 86_400 - 60);
    }

    #[test]
    fn the_client_id_is_stable_hex_and_the_list_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let (spool, _) = Spool::init(dir.path(), None, Limits::default()).unwrap();
        let id = client_id(&spool);
        assert_eq!(id, client_id(&spool));
        assert!(parse_report(&json!({"client_id": id})).is_ok());
        assert!(!id.contains(&dir.path().display().to_string()));
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        for n in 0..(MAX_CLIENTS + 5) {
            let report = ClientReport {
                client_id: format!("{n:016x}"),
                ..Default::default()
            };
            record(&spool, report, t0 + Duration::from_secs(n as u64)).unwrap();
        }
        let all = list(&spool, t0 + Duration::from_secs(10_000));
        assert_eq!(all.len(), MAX_CLIENTS);
        // The oldest ones went.
        assert!(all
            .iter()
            .all(|c| c.report.client_id != format!("{:016x}", 0)));
    }
}
