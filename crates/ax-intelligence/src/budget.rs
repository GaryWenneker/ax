//! Cost control. Money is held as whole micros (millionths) of the budget
//! currency. A call is paid for before it is made: the estimate is reserved
//! against every budget that applies, in one immediate transaction, and the
//! reservation becomes the actual cost when the provider reports usage.
//!
//! The figures are ax's own estimate. They are not a provider invoice.

use sqlx::{Row, SqlitePool};

use crate::config::BudgetConfig;
use crate::error::IntelligenceError;

pub const MICROS: f64 = 1_000_000.0;

/// Per million tokens.
#[derive(Debug, Clone, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub currency: String,
    pub version: String,
}

fn storage(error: sqlx::Error) -> IntelligenceError {
    IntelligenceError::Storage(error.to_string())
}

/// `amount` of `from` in the budget currency. No exchange rate is assumed.
fn convert(amount: f64, from: &str, config: &BudgetConfig) -> Result<f64, IntelligenceError> {
    if from == config.currency {
        return Ok(amount);
    }
    let rate = config
        .usd_per_eur
        .ok_or(IntelligenceError::CurrencyRateMissing)?;
    match (from, config.currency.as_str()) {
        ("USD", "EUR") => Ok(amount / rate),
        ("EUR", "USD") => Ok(amount * rate),
        _ => Err(IntelligenceError::CurrencyRateMissing),
    }
}

/// The most this call can cost, in micros of the budget currency: every input
/// token, and output up to its cap. A model without a price uses the
/// configured `unknownPrice`, or is refused. An unknown price is never free.
pub fn estimate(
    input_tokens: u64,
    max_output_tokens: u64,
    price: Option<&Price>,
    config: &BudgetConfig,
) -> Result<i64, IntelligenceError> {
    let amount = match price {
        Some(price) => {
            let raw = (input_tokens as f64 * price.input + max_output_tokens as f64 * price.output)
                / MICROS;
            convert(raw, &price.currency, config)?
        }
        None => {
            let rate = config
                .unknown_price
                .ok_or(IntelligenceError::PriceUnknown)?;
            (input_tokens + max_output_tokens) as f64 * rate / MICROS
        }
    };
    Ok((amount * MICROS).ceil() as i64)
}

/// What the call did cost, from the usage the provider reported.
pub fn actual(
    input_tokens: u64,
    output_tokens: u64,
    price: Option<&Price>,
    config: &BudgetConfig,
) -> Result<i64, IntelligenceError> {
    estimate(input_tokens, output_tokens, price, config)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    Month,
}

impl Period {
    pub fn name(self) -> &'static str {
        match self {
            Period::Day => "day",
            Period::Month => "month",
        }
    }
}

/// UTC calendar day (`2026-11-29`) and month (`2026-11`) of a timestamp.
pub fn day_and_month(at_ms: i64) -> (String, String) {
    let days = at_ms.div_euclid(86_400_000);
    // Civil-from-days, proleptic Gregorian.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        format!("{year:04}-{month:02}-{day:02}"),
        format!("{year:04}-{month:02}"),
    )
}

/// One budget. `scope` is `user`, `project`, `provider`, `model` or
/// `capability`; `scope_id` is `*` for the user scope.
#[derive(Debug, Clone, PartialEq)]
pub struct BudgetLimit {
    pub scope: String,
    pub scope_id: String,
    pub period: Period,
    pub limit_micros: i64,
    pub currency: String,
    pub hard: bool,
}

pub const SCOPES: &[&str] = &["user", "project", "provider", "model", "capability"];

#[derive(Debug, Clone, PartialEq)]
pub struct ReserveRequest {
    pub request_id: String,
    pub project_id: String,
    pub capability: String,
    pub provider_id: String,
    pub model_id: String,
    pub micros: i64,
    pub currency: String,
    pub pricing_version: String,
    /// The most this single task may cost, when the capability sets one.
    pub max_task_micros: Option<i64>,
    pub now_ms: i64,
}

/// A soft budget that this reservation takes past its limit.
#[derive(Debug, Clone, PartialEq)]
pub struct Warning {
    pub scope: String,
    pub scope_id: String,
    pub period: Period,
    pub limit_micros: i64,
    pub committed_micros: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BudgetStatus {
    pub limit: BudgetLimit,
    /// Settled spend plus open reservations in the current period.
    pub committed_micros: i64,
    pub remaining_micros: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UsageRow {
    pub request_id: String,
    pub project_id: String,
    pub capability: String,
    pub provider_id: String,
    pub model_id: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub reasoning_tokens: i64,
    /// What ax reserved before the call.
    pub estimated_micros: i64,
    /// What the provider's reported usage came to. `None` until settled, and
    /// when the provider reported nothing.
    pub actual_micros: Option<i64>,
    pub currency: String,
    /// `reserved`, `settled`, `estimated`, `unreconciled` or `released`.
    pub state: String,
    pub day: String,
}

pub struct Ledger<'a> {
    pool: &'a SqlitePool,
}

/// Rows that count against a budget: everything but a released reservation.
/// A settled row counts at its actual cost, any other at what was reserved.
const COMMITTED: &str = "COALESCE(SUM(CASE WHEN state = 'released' THEN 0 ELSE COALESCE(actual_micros, reserved_micros) END), 0)";

fn column(scope: &str) -> Option<&'static str> {
    match scope {
        "user" => Some("'*'"),
        "project" => Some("project_id"),
        "provider" => Some("provider_id"),
        "model" => Some("model_id"),
        "capability" => Some("capability"),
        _ => None,
    }
}

impl<'a> Ledger<'a> {
    pub fn new(pool: &'a SqlitePool) -> Self {
        Self { pool }
    }

    pub async fn set_limit(&self, limit: &BudgetLimit) -> Result<(), IntelligenceError> {
        if column(&limit.scope).is_none() || limit.limit_micros < 0 || limit.scope_id.is_empty() {
            return Err(IntelligenceError::ConfigInvalid {
                key: "budget".into(),
                reason: "unknown scope, empty id or negative limit".into(),
            });
        }
        sqlx::query(
            "INSERT OR REPLACE INTO intelligence_budgets (scope, scope_id, period, limit_micros, currency, hard)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&limit.scope)
        .bind(&limit.scope_id)
        .bind(limit.period.name())
        .bind(limit.limit_micros)
        .bind(&limit.currency)
        .bind(limit.hard)
        .execute(self.pool)
        .await
        .map_err(storage)?;
        Ok(())
    }

    pub async fn limits(&self) -> Result<Vec<BudgetLimit>, IntelligenceError> {
        let rows = sqlx::query(
            "SELECT scope, scope_id, period, limit_micros, currency, hard FROM intelligence_budgets
             ORDER BY scope, scope_id, period",
        )
        .fetch_all(self.pool)
        .await
        .map_err(storage)?;
        Ok(rows
            .iter()
            .map(|row| BudgetLimit {
                scope: row.get("scope"),
                scope_id: row.get("scope_id"),
                period: if row.get::<String, _>("period") == "day" {
                    Period::Day
                } else {
                    Period::Month
                },
                limit_micros: row.get("limit_micros"),
                currency: row.get("currency"),
                hard: row.get("hard"),
            })
            .collect())
    }

    /// Reserve `request.micros` against every budget that applies to it, or
    /// reserve nothing. Returns the soft budgets it runs over.
    pub async fn reserve(
        &self,
        request: &ReserveRequest,
    ) -> Result<Vec<Warning>, IntelligenceError> {
        if request.micros < 0 {
            return Err(IntelligenceError::BudgetExceeded);
        }
        if request
            .max_task_micros
            .is_some_and(|max| request.micros > max)
        {
            return Err(IntelligenceError::BudgetExceeded);
        }
        let (day, month) = day_and_month(request.now_ms);
        let limits = self.limits().await?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let mut warnings = Vec::new();
        for limit in &limits {
            let value = match limit.scope.as_str() {
                "user" => "*",
                "project" => request.project_id.as_str(),
                "provider" => request.provider_id.as_str(),
                "model" => request.model_id.as_str(),
                "capability" => request.capability.as_str(),
                _ => continue,
            };
            if limit.scope_id != value {
                continue;
            }
            if limit.currency != request.currency {
                return Err(IntelligenceError::CurrencyRateMissing);
            }
            let committed = committed(&mut tx, limit, &day, &month).await?;
            if committed.saturating_add(request.micros) > limit.limit_micros {
                if limit.hard {
                    return Err(IntelligenceError::BudgetExceeded);
                }
                warnings.push(Warning {
                    scope: limit.scope.clone(),
                    scope_id: limit.scope_id.clone(),
                    period: limit.period,
                    limit_micros: limit.limit_micros,
                    committed_micros: committed.saturating_add(request.micros),
                });
            }
        }
        sqlx::query(
            "INSERT INTO intelligence_usage
             (request_id, project_id, capability, provider_id, model_id, reserved_micros, currency, state,
              pricing_version, day, month, created_at_ms)
             VALUES (?, ?, ?, ?, ?, ?, ?, 'reserved', ?, ?, ?, ?)",
        )
        .bind(&request.request_id)
        .bind(&request.project_id)
        .bind(&request.capability)
        .bind(&request.provider_id)
        .bind(&request.model_id)
        .bind(request.micros)
        .bind(&request.currency)
        .bind(&request.pricing_version)
        .bind(&day)
        .bind(&month)
        .bind(request.now_ms)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(warnings)
    }

    /// Turn an open reservation into the actual cost. Without reported usage
    /// the estimate stands and the row is marked `estimated`. A cost above
    /// what was reserved is recorded as it is: it was spent.
    pub async fn reconcile(
        &self,
        request_id: &str,
        tokens: (u64, u64, u64),
        actual_micros: Option<i64>,
        now_ms: i64,
    ) -> Result<bool, IntelligenceError> {
        let state = if actual_micros.is_some() {
            "settled"
        } else {
            "estimated"
        };
        let done = sqlx::query(
            "UPDATE intelligence_usage
             SET state = ?, actual_micros = ?, input_tokens = ?, output_tokens = ?, reasoning_tokens = ?, settled_at_ms = ?
             WHERE request_id = ? AND state = 'reserved'",
        )
        .bind(state)
        .bind(actual_micros)
        .bind(tokens.0 as i64)
        .bind(tokens.1 as i64)
        .bind(tokens.2 as i64)
        .bind(now_ms)
        .bind(request_id)
        .execute(self.pool)
        .await
        .map_err(storage)?;
        Ok(done.rows_affected() == 1)
    }

    /// Give back a reservation whose call was never made or never answered.
    pub async fn release(&self, request_id: &str, now_ms: i64) -> Result<bool, IntelligenceError> {
        let done = sqlx::query(
            "UPDATE intelligence_usage SET state = 'released', settled_at_ms = ?
             WHERE request_id = ? AND state = 'reserved'",
        )
        .bind(now_ms)
        .bind(request_id)
        .execute(self.pool)
        .await
        .map_err(storage)?;
        Ok(done.rows_affected() == 1)
    }

    /// After a crash: a reservation older than the longest deadline may have
    /// reached the provider. It is kept at its estimate, marked `unreconciled`.
    pub async fn recover(&self, now_ms: i64, max_age_ms: i64) -> Result<u64, IntelligenceError> {
        let done = sqlx::query(
            "UPDATE intelligence_usage SET state = 'unreconciled', settled_at_ms = ?
             WHERE state = 'reserved' AND created_at_ms <= ?",
        )
        .bind(now_ms)
        .bind(now_ms.saturating_sub(max_age_ms))
        .execute(self.pool)
        .await
        .map_err(storage)?;
        Ok(done.rows_affected())
    }

    /// Every budget with what is committed against it in its current period.
    pub async fn status(&self, now_ms: i64) -> Result<Vec<BudgetStatus>, IntelligenceError> {
        let (day, month) = day_and_month(now_ms);
        let mut tx = self.pool.begin().await.map_err(storage)?;
        let mut out = Vec::new();
        for limit in self.limits().await? {
            let committed_micros = committed(&mut tx, &limit, &day, &month).await?;
            out.push(BudgetStatus {
                remaining_micros: limit.limit_micros - committed_micros,
                committed_micros,
                limit,
            });
        }
        Ok(out)
    }

    /// Usage rows created in `[from_ms, to_ms)`, oldest first.
    pub async fn export(
        &self,
        from_ms: i64,
        to_ms: i64,
    ) -> Result<Vec<UsageRow>, IntelligenceError> {
        let rows = sqlx::query(
            "SELECT request_id, project_id, capability, provider_id, model_id, input_tokens, output_tokens,
                    reasoning_tokens, reserved_micros, actual_micros, currency, state, day
             FROM intelligence_usage WHERE created_at_ms >= ? AND created_at_ms < ? ORDER BY created_at_ms, id",
        )
        .bind(from_ms)
        .bind(to_ms)
        .fetch_all(self.pool)
        .await
        .map_err(storage)?;
        Ok(rows
            .iter()
            .map(|row| {
                let state: String = row.get("state");
                UsageRow {
                    request_id: row.get("request_id"),
                    project_id: row.get("project_id"),
                    capability: row.get("capability"),
                    provider_id: row.get("provider_id"),
                    model_id: row.get("model_id"),
                    input_tokens: row.get("input_tokens"),
                    output_tokens: row.get("output_tokens"),
                    reasoning_tokens: row.get("reasoning_tokens"),
                    estimated_micros: row.get("reserved_micros"),
                    actual_micros: if state == "settled" {
                        row.get("actual_micros")
                    } else {
                        None
                    },
                    currency: row.get("currency"),
                    state,
                    day: row.get("day"),
                }
            })
            .collect())
    }
}

async fn committed(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    limit: &BudgetLimit,
    day: &str,
    month: &str,
) -> Result<i64, IntelligenceError> {
    let Some(column) = column(&limit.scope) else {
        return Ok(0);
    };
    let (period_column, period_value) = match limit.period {
        Period::Day => ("day", day),
        Period::Month => ("month", month),
    };
    // Safe: `column` and `period_column` come from the fixed lists above,
    // never from a caller; every value is bound.
    let sql = format!("SELECT {COMMITTED} AS total FROM intelligence_usage WHERE {column} = ? AND {period_column} = ?");
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(&limit.scope_id)
        .bind(period_value)
        .fetch_one(&mut **tx)
        .await
        .map_err(storage)?;
    Ok(row.get("total"))
}

fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

/// CSV with a header line. Estimated and actual cost are separate columns;
/// the actual column is empty when the provider reported no usage.
pub fn to_csv(rows: &[UsageRow]) -> String {
    let mut out = String::from(
        "day,project,capability,provider,model,input_tokens,output_tokens,reasoning_tokens,estimated_micros,actual_micros,currency,state,request_id\n",
    );
    for row in rows {
        let actual = row
            .actual_micros
            .map(|micros| micros.to_string())
            .unwrap_or_default();
        let fields = [
            csv_field(&row.day),
            csv_field(&row.project_id),
            csv_field(&row.capability),
            csv_field(&row.provider_id),
            csv_field(&row.model_id),
            row.input_tokens.to_string(),
            row.output_tokens.to_string(),
            row.reasoning_tokens.to_string(),
            row.estimated_micros.to_string(),
            actual,
            csv_field(&row.currency),
            csv_field(&row.state),
            csv_field(&row.request_id),
        ];
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct Simulation {
    pub cycles_per_day: u32,
    pub external_percent: u32,
    pub external_calls_per_month: u64,
    /// ax's estimate for a 30 day month. Not an invoice.
    pub monthly_micros: i64,
}

pub const SIMULATED_CYCLES: &[u32] = &[50, 100, 200, 500];
pub const SIMULATED_PERCENT: &[u32] = &[5, 10, 25, 50];

/// Monthly cost for each load in the spec, for calls of the given size.
pub fn simulate(
    input_tokens: u64,
    output_tokens: u64,
    price: Option<&Price>,
    config: &BudgetConfig,
) -> Result<Vec<Simulation>, IntelligenceError> {
    let per_call = estimate(input_tokens, output_tokens, price, config)?;
    let mut out = Vec::new();
    for &cycles_per_day in SIMULATED_CYCLES {
        for &external_percent in SIMULATED_PERCENT {
            let calls = u64::from(cycles_per_day) * 30 * u64::from(external_percent) / 100;
            out.push(Simulation {
                cycles_per_day,
                external_percent,
                external_calls_per_month: calls,
                monthly_micros: per_call.saturating_mul(calls as i64),
            });
        }
    }
    Ok(out)
}
