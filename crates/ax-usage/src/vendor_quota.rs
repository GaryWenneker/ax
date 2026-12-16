//! Plan usage read from the vendors themselves, for people whose agent does
//! not run `ax statusline` (the Claude desktop app never runs it).
//!
//! - Claude: `GET https://api.anthropic.com/api/oauth/usage` with the Claude
//!   Code sign-in (macOS Keychain item `Claude Code-credentials`, else
//!   `~/.claude/.credentials.json`). The answer holds `five_hour`,
//!   `seven_day` and per-model week windows with `utilization` (0..100) and
//!   `resets_at`. This endpoint is not documented by Anthropic and may change;
//!   a failure is logged and the Usage page keeps its last reading.
//!   Readings go into `claude_plan_limit`, the same table `ax statusline`
//!   fills, with `session_id` [`CLAUDE_SOURCE`].
//! - GitHub Copilot: `GET https://api.github.com/copilot_internal/user` with
//!   the GitHub CLI sign-in (`GH_TOKEN`, `GITHUB_TOKEN` or `gh auth token`).
//!   The answer holds the plan and `quota_snapshots` (premium requests, chat,
//!   completions) with entitlement, remaining and percent remaining. Readings
//!   go into `vendor_quota`.
//!
//! Tokens are read for one request and never stored or logged. The fetch runs
//! inside `ax mcp remote serve` every [`FETCH_EVERY`]; `usage.planFetch: false`
//! in `~/.ax/config.json` (or `AX_PLAN_FETCH=0`) turns it off.

use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;

use crate::plan_limits::{LimitWindow, StatusInput};

/// How often the background task asks the vendors.
pub const FETCH_EVERY: Duration = Duration::from_secs(10 * 60);
/// `claude_plan_limit.session_id` of readings ax fetched itself.
pub const CLAUDE_SOURCE: &str = "ax:usage-api";

fn time_ms(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64() {
        // Seconds or milliseconds.
        return Some(if n < 10_000_000_000 { n * 1000 } else { n });
    }
    let s = v.as_str()?;
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(t.timestamp_millis());
    }
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|t| t.and_utc().timestamp_millis())
}

/// The windows of Claude's usage answer. A window without a numeric
/// `utilization` (null for a model the plan does not limit) is left out.
pub fn parse_claude_usage(value: &Value) -> Vec<LimitWindow> {
    let Some(obj) = value.as_object() else {
        return Vec::new();
    };
    let mut out: Vec<LimitWindow> = obj
        .iter()
        .filter_map(|(key, w)| {
            let used = w.get("utilization")?.as_f64()?;
            Some(LimitWindow {
                window: key.clone(),
                used_percentage: used,
                resets_at_ms: w.get("resets_at").and_then(time_ms),
            })
        })
        .collect();
    out.sort_by(|a, b| a.window.cmp(&b.window));
    out
}

/// One quota of a vendor's plan.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    pub quota: String,
    pub used_percentage: Option<f64>,
    pub entitlement: Option<f64>,
    pub remaining: Option<f64>,
    pub unlimited: bool,
    pub resets_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VendorQuota {
    pub vendor: String,
    pub plan: Option<String>,
    pub quotas: Vec<Quota>,
}

/// Copilot's `copilot_internal/user` answer. `None` without `quota_snapshots`.
pub fn parse_copilot_user(value: &Value) -> Option<VendorQuota> {
    let snapshots = value.get("quota_snapshots")?.as_object()?;
    let resets = value
        .get("quota_reset_date_utc")
        .or_else(|| value.get("quota_reset_date"))
        .and_then(time_ms);
    let mut quotas: Vec<Quota> = snapshots
        .iter()
        .filter_map(|(key, q)| {
            let q = q.as_object()?;
            let num = |k: &str| q.get(k).and_then(Value::as_f64);
            let unlimited = q.get("unlimited").and_then(Value::as_bool).unwrap_or(false);
            let entitlement = num("entitlement");
            let remaining = num("remaining");
            // A quota with no entitlement is not part of the plan: no share.
            let used = if unlimited || entitlement == Some(0.0) {
                None
            } else if let Some(left) = num("percent_remaining") {
                Some((100.0 - left).clamp(0.0, 100.0))
            } else {
                match (entitlement, remaining) {
                    (Some(e), Some(r)) if e > 0.0 => Some(((e - r) / e * 100.0).clamp(0.0, 100.0)),
                    _ => None,
                }
            };
            Some(Quota {
                quota: key.clone(),
                used_percentage: used,
                entitlement,
                remaining,
                unlimited,
                resets_at_ms: resets,
            })
        })
        .collect();
    quotas.sort_by(|a, b| a.quota.cmp(&b.quota));
    Some(VendorQuota {
        vendor: "copilot".into(),
        plan: value
            .get("copilot_plan")
            .and_then(Value::as_str)
            .map(str::to_string),
        quotas,
    })
}

/// The access token in Claude Code's stored sign-in JSON.
pub fn claude_token_from_credentials(text: &str) -> Option<String> {
    let v: Value = serde_json::from_str(text.trim()).ok()?;
    v.get("claudeAiOauth")?
        .get("accessToken")?
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

fn claude_token() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-s",
                "Claude Code-credentials",
                "-w",
            ])
            .output()
            .ok()?;
        if out.status.success() {
            if let Some(t) = claude_token_from_credentials(&String::from_utf8_lossy(&out.stdout)) {
                return Some(t);
            }
        }
    }
    let path = ax_utils::paths::home_dir()?
        .join(".claude")
        .join(".credentials.json");
    claude_token_from_credentials(&std::fs::read_to_string(path).ok()?)
}

fn github_token() -> Option<String> {
    for key in ["GH_TOKEN", "GITHUB_TOKEN"] {
        if let Ok(t) = std::env::var(key) {
            if !t.trim().is_empty() {
                return Some(t.trim().to_string());
            }
        }
    }
    let out = std::process::Command::new("gh")
        .args(["auth", "token"])
        .output()
        .ok()?;
    let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !t.is_empty()).then_some(t)
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("ax-usage")
        .build()
        .map_err(|e| e.to_string())
}

async fn get_json(req: reqwest::RequestBuilder) -> Result<Value, String> {
    let resp = req.send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    resp.json().await.map_err(|e| e.to_string())
}

/// Ask Anthropic for the Claude plan's windows. `Ok(None)` when no Claude
/// Code sign-in is found on this machine.
pub async fn fetch_claude() -> Result<Option<Vec<LimitWindow>>, String> {
    let Some(token) = tokio::task::spawn_blocking(claude_token)
        .await
        .ok()
        .flatten()
    else {
        return Ok(None);
    };
    let body = get_json(
        client()?
            .get("https://api.anthropic.com/api/oauth/usage")
            .bearer_auth(token)
            .header("anthropic-beta", "oauth-2025-04-20"),
    )
    .await?;
    Ok(Some(parse_claude_usage(&body)))
}

/// Ask GitHub for the Copilot plan's quotas. `Ok(None)` without a GitHub
/// sign-in or when the account has no Copilot quota.
pub async fn fetch_copilot() -> Result<Option<VendorQuota>, String> {
    let Some(token) = tokio::task::spawn_blocking(github_token)
        .await
        .ok()
        .flatten()
    else {
        return Ok(None);
    };
    let body = get_json(
        client()?
            .get("https://api.github.com/copilot_internal/user")
            .header("Authorization", format!("token {token}"))
            .header("Accept", "application/json"),
    )
    .await?;
    Ok(parse_copilot_user(&body))
}

/// Store Copilot's quotas as one snapshot.
pub async fn record_vendor(pool: &SqlitePool, q: &VendorQuota, now_ms: i64) -> Result<(), String> {
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    for quota in &q.quotas {
        sqlx::query(
            "INSERT INTO vendor_quota (captured_at_ms, vendor, plan, quota, used_percentage,
                 entitlement, remaining, unlimited, resets_at_ms)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(now_ms)
        .bind(&q.vendor)
        .bind(&q.plan)
        .bind(&quota.quota)
        .bind(quota.used_percentage)
        .bind(quota.entitlement)
        .bind(quota.remaining)
        .bind(quota.unlimited as i64)
        .bind(quota.resets_at_ms)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())
}

/// The newest reading of each vendor quota, as the Usage page shows it.
pub async fn latest_vendor_quotas(pool: &SqlitePool) -> Result<Value, String> {
    type Row = (
        String,
        Option<String>,
        String,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        i64,
        Option<i64>,
        i64,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT v.vendor, v.plan, v.quota, v.used_percentage, v.entitlement, v.remaining,
                v.unlimited, v.resets_at_ms, v.captured_at_ms
           FROM vendor_quota v
           JOIN (SELECT vendor, MAX(captured_at_ms) AS at FROM vendor_quota GROUP BY vendor) l
             ON l.vendor = v.vendor AND l.at = v.captured_at_ms
          ORDER BY v.vendor, v.quota",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut vendors: Vec<Value> = Vec::new();
    for (vendor, plan, quota, used, entitlement, remaining, unlimited, resets, at) in rows {
        let entry = json!({
            "quota": quota,
            "usedPercentage": used,
            "entitlement": entitlement,
            "remaining": remaining,
            "unlimited": unlimited != 0,
            "resetsAt": resets,
        });
        match vendors.last_mut() {
            Some(v) if v["vendor"] == vendor.as_str() => {
                v["quotas"].as_array_mut().expect("quotas").push(entry)
            }
            _ => vendors.push(json!({
                "vendor": vendor, "plan": plan, "capturedAt": at, "quotas": [entry],
            })),
        }
    }
    Ok(Value::Array(vendors))
}

/// Whether the fetch is on: `usage.planFetch` in `~/.ax/config.json`
/// (default true), and `AX_PLAN_FETCH=0` turns it off.
pub fn fetch_enabled() -> bool {
    if std::env::var("AX_PLAN_FETCH").is_ok_and(|v| v.trim() == "0") {
        return false;
    }
    let Some(path) = crate::budget::global_config_path() else {
        return true;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return true;
    };
    serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v.get("usage")?.get("planFetch")?.as_bool())
        .unwrap_or(true)
}

/// Whether a reading is worth a row: a window's share or reset changed since
/// ax's last own reading, or that reading is an hour old.
async fn claude_changed(pool: &SqlitePool, windows: &[LimitWindow], now_ms: i64) -> bool {
    for w in windows {
        let last: Option<(f64, Option<i64>, i64)> = sqlx::query_as(
            "SELECT used_percentage, resets_at_ms, captured_at_ms FROM claude_plan_limit
              WHERE window = ? AND session_id = ? ORDER BY captured_at_ms DESC, id DESC LIMIT 1",
        )
        .bind(&w.window)
        .bind(CLAUDE_SOURCE)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
        match last {
            Some((pct, resets, at))
                if (pct - w.used_percentage).abs() < 0.005
                    && resets == w.resets_at_ms
                    && now_ms - at < 3_600_000 => {}
            _ => return true,
        }
    }
    false
}

/// Keep the vendor's plan name in `~/.ax/vendor-plans.json`, so the budget
/// settings (read without a database) know the plan. No token goes there.
fn remember_plan(q: &VendorQuota, now_ms: i64) {
    let Some(path) = crate::subscription_plan::vendor_plans_path() else {
        return;
    };
    let mut root: Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| json!({}));
    if !root.is_object() {
        root = json!({});
    }
    root[q.vendor.as_str()] = json!({ "plan": q.plan, "capturedAt": now_ms });
    if let Ok(text) = serde_json::to_string_pretty(&root) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// One round: ask every vendor and store what came back. Errors are logged
/// per vendor; one vendor failing does not stop the other.
pub async fn fetch_once(now_ms: i64) {
    let pool = match crate::store::open_pool().await {
        Ok(pool) => pool,
        Err(error) => {
            tracing::warn!(target: "ax_usage::vendor_quota", "usage.db: {error}");
            return;
        }
    };
    match fetch_claude().await {
        Ok(Some(windows))
            if !windows.is_empty() && claude_changed(&pool, &windows, now_ms).await =>
        {
            let input = StatusInput {
                session_id: Some(CLAUDE_SOURCE.into()),
                windows,
                ..Default::default()
            };
            if let Err(error) = crate::plan_limits::record_with(&pool, &input, now_ms).await {
                tracing::warn!(target: "ax_usage::vendor_quota", "claude: {error}");
            }
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(target: "ax_usage::vendor_quota", "claude usage: {error}"),
    }
    match fetch_copilot().await {
        Ok(Some(q)) if !q.quotas.is_empty() => {
            remember_plan(&q, now_ms);
            if let Err(error) = record_vendor(&pool, &q, now_ms).await {
                tracing::warn!(target: "ax_usage::vendor_quota", "copilot: {error}");
            }
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(target: "ax_usage::vendor_quota", "copilot usage: {error}"),
    }
}

/// The background task: a round now, then every [`FETCH_EVERY`], while
/// [`fetch_enabled`].
pub fn spawn_background() -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(FETCH_EVERY);
        loop {
            interval.tick().await;
            if fetch_enabled() {
                let now = chrono::Utc::now().timestamp_millis();
                fetch_once(now).await;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_usage_windows_are_read_and_null_windows_left_out() {
        let w = parse_claude_usage(&json!({
            "five_hour": { "utilization": 12.0, "resets_at": "2026-12-13T15:00:00+00:00" },
            "seven_day": { "utilization": 34.5, "resets_at": "2026-12-18T09:00:00Z" },
            "seven_day_opus": { "utilization": null, "resets_at": null },
            "extra_usage": { "is_enabled": false }
        }));
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].window, "five_hour");
        assert_eq!(w[1].window, "seven_day");
        assert_eq!(w[1].used_percentage, 34.5);
        assert_eq!(w[1].resets_at_ms, Some(1_797_584_400_000));
        assert!(parse_claude_usage(&json!("nope")).is_empty());
    }

    #[test]
    fn copilot_quotas_are_read_with_their_share_used() {
        let q = parse_copilot_user(&json!({
            "copilot_plan": "individual_pro",
            "quota_reset_date": "2027-01-01",
            "quota_snapshots": {
                "premium_interactions": { "entitlement": 300, "remaining": 201, "percent_remaining": 67.0, "unlimited": false },
                "chat": { "entitlement": 0, "remaining": 0, "unlimited": true },
                "completions": { "entitlement": 300, "remaining": 150, "unlimited": false }
            }
        }))
        .unwrap();
        assert_eq!(q.plan.as_deref(), Some("individual_pro"));
        let by = |k: &str| q.quotas.iter().find(|x| x.quota == k).unwrap().clone();
        assert_eq!(by("premium_interactions").used_percentage, Some(33.0));
        assert_eq!(by("completions").used_percentage, Some(50.0));
        assert_eq!(by("chat").used_percentage, None);
        assert!(by("chat").unlimited);
        assert_eq!(by("chat").resets_at_ms, Some(1_798_761_600_000));
        let none = parse_copilot_user(&json!({
            "quota_snapshots": { "premium_interactions": { "entitlement": 0, "remaining": 0, "percent_remaining": 0.0, "unlimited": false } }
        }))
        .unwrap();
        assert_eq!(none.quotas[0].used_percentage, None);
        assert!(parse_copilot_user(&json!({ "login": "x" })).is_none());
    }

    #[test]
    fn the_claude_token_is_read_from_the_stored_sign_in() {
        assert_eq!(
            claude_token_from_credentials(
                r#"{"claudeAiOauth":{"accessToken":"t-1","expiresAt":1}}"#
            )
            .as_deref(),
            Some("t-1")
        );
        assert_eq!(claude_token_from_credentials("{}"), None);
        assert_eq!(claude_token_from_credentials("not json"), None);
    }

    #[tokio::test]
    async fn the_newest_copilot_snapshot_is_reported_per_vendor() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("u.db"))
            .await
            .unwrap();
        let mut q = parse_copilot_user(&json!({
            "copilot_plan": "individual_pro",
            "quota_snapshots": { "premium_interactions": { "entitlement": 300, "remaining": 300, "unlimited": false } }
        }))
        .unwrap();
        record_vendor(&pool, &q, 1_000).await.unwrap();
        q.quotas[0].used_percentage = Some(40.0);
        record_vendor(&pool, &q, 2_000).await.unwrap();
        let v = latest_vendor_quotas(&pool).await.unwrap();
        assert_eq!(v.as_array().unwrap().len(), 1);
        assert_eq!(v[0]["vendor"], "copilot");
        assert_eq!(v[0]["capturedAt"], 2_000);
        assert_eq!(v[0]["quotas"][0]["usedPercentage"], 40.0);
    }
}
