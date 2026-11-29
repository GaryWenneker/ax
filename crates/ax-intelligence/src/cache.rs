//! Result cache in the project database. An entry is found only by the hash
//! of all twelve identity parts, so a change of model, prompt, policy, source
//! revision or parameters is a miss without any invalidation pass.

use sqlx::{Row, SqlitePool};

use crate::contract::{IntelligenceResponse, ResponseStatus};
use crate::error::IntelligenceError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheKey {
    pub task_type: String,
    pub project_id: String,
    pub tenant_id: String,
    pub provider_id: String,
    pub model_id: String,
    pub model_version: String,
    pub prompt_version: String,
    pub policy_version: String,
    pub context_hash: String,
    pub source_revision_hash: String,
    pub schema_version: u32,
    /// Canonical JSON of the generation parameters.
    pub generation_parameters: String,
}

impl CacheKey {
    /// blake3 over the twelve parts, each prefixed with its length so that
    /// ("ab", "c") and ("a", "bc") differ.
    pub fn identity(&self) -> String {
        let version = self.schema_version.to_string();
        let parts: [&str; 12] = [
            &self.task_type,
            &self.project_id,
            &self.tenant_id,
            &self.provider_id,
            &self.model_id,
            &self.model_version,
            &self.prompt_version,
            &self.policy_version,
            &self.context_hash,
            &self.source_revision_hash,
            &version,
            &self.generation_parameters,
        ];
        let mut hasher = blake3::Hasher::new();
        for part in parts {
            hasher.update(&(part.len() as u64).to_le_bytes());
            hasher.update(part.as_bytes());
        }
        hasher.finalize().to_hex().to_string()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CacheHit {
    /// A stored success: `execution.cached` is true and its cost is zero.
    Response(Box<IntelligenceResponse>),
    /// A stored failure that is still fresh, with its error code.
    Negative(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CacheStats {
    pub entries: u64,
    pub negative_entries: u64,
    pub bytes: u64,
    pub hits: u64,
    pub misses: u64,
}

pub struct Cache<'a> {
    pool: &'a SqlitePool,
    max_bytes: u64,
}

fn storage(error: sqlx::Error) -> IntelligenceError {
    IntelligenceError::Storage(error.to_string())
}

impl<'a> Cache<'a> {
    pub fn new(pool: &'a SqlitePool, max_bytes: u64) -> Self {
        Self { pool, max_bytes }
    }

    async fn count(&self, project_id: &str, hit: bool) -> Result<(), IntelligenceError> {
        let (hits, misses) = if hit { (1, 0) } else { (0, 1) };
        sqlx::query(
            "INSERT INTO intelligence_cache_counters (project_id, hits, misses) VALUES (?, ?, ?)
             ON CONFLICT (project_id) DO UPDATE SET hits = hits + excluded.hits, misses = misses + excluded.misses",
        )
        .bind(project_id)
        .bind(hits)
        .bind(misses)
        .execute(self.pool)
        .await
        .map_err(storage)?;
        Ok(())
    }

    /// The fresh entry for `key`, if any. Counts a hit or a miss.
    pub async fn get(
        &self,
        key: &CacheKey,
        now_ms: i64,
    ) -> Result<Option<CacheHit>, IntelligenceError> {
        let identity = key.identity();
        let row = sqlx::query(
            "SELECT response_json, negative_code FROM intelligence_results
             WHERE identity = ? AND project_id = ? AND expires_at_ms > ?",
        )
        .bind(&identity)
        .bind(&key.project_id)
        .bind(now_ms)
        .fetch_optional(self.pool)
        .await
        .map_err(storage)?;
        let Some(row) = row else {
            self.count(&key.project_id, false).await?;
            return Ok(None);
        };
        let hit = match row.get::<Option<String>, _>("negative_code") {
            Some(code) => CacheHit::Negative(code),
            None => {
                let text: String = row.get("response_json");
                let Ok(mut response) = serde_json::from_str::<IntelligenceResponse>(&text) else {
                    // A row this build cannot read is not a result.
                    self.count(&key.project_id, false).await?;
                    return Ok(None);
                };
                response.execution.cached = true;
                response.execution.latency_ms = 0;
                response.usage.estimated_cost = 0.0;
                response.usage.actual_cost = Some(0.0);
                CacheHit::Response(Box::new(response))
            }
        };
        sqlx::query("UPDATE intelligence_results SET hit_count = hit_count + 1 WHERE identity = ?")
            .bind(&identity)
            .execute(self.pool)
            .await
            .map_err(storage)?;
        self.count(&key.project_id, true).await?;
        Ok(Some(hit))
    }

    /// Store a validated success. Returns false, and stores nothing, for a
    /// response that is not `completed`.
    pub async fn put(
        &self,
        key: &CacheKey,
        response: &IntelligenceResponse,
        ttl_ms: i64,
        now_ms: i64,
    ) -> Result<bool, IntelligenceError> {
        if response.status != ResponseStatus::Completed || ttl_ms <= 0 {
            return Ok(false);
        }
        let text = serde_json::to_string(response)
            .map_err(|error| IntelligenceError::Storage(error.to_string()))?;
        if text.len() as u64 > self.max_bytes {
            return Ok(false);
        }
        self.write(key, &text, None, ttl_ms, now_ms).await?;
        Ok(true)
    }

    /// Remember a failure for a short time so that it is not retried at once.
    pub async fn put_negative(
        &self,
        key: &CacheKey,
        code: &str,
        ttl_ms: i64,
        now_ms: i64,
    ) -> Result<(), IntelligenceError> {
        self.write(key, "", Some(code), ttl_ms, now_ms).await
    }

    async fn write(
        &self,
        key: &CacheKey,
        text: &str,
        negative: Option<&str>,
        ttl_ms: i64,
        now_ms: i64,
    ) -> Result<(), IntelligenceError> {
        let provenance = serde_json::json!({
            "provider": key.provider_id,
            "model": key.model_id,
            "modelVersion": key.model_version,
            "promptVersion": key.prompt_version,
            "policyVersion": key.policy_version,
            "sourceRevision": key.source_revision_hash,
        })
        .to_string();
        let bytes = (text.len() + provenance.len()) as i64;
        sqlx::query(
            "INSERT OR REPLACE INTO intelligence_results
             (identity, project_id, task_type, response_json, negative_code, provenance, bytes, hit_count, created_at_ms, expires_at_ms)
             VALUES (?, ?, ?, ?, ?, ?, ?, 0, ?, ?)",
        )
        .bind(key.identity())
        .bind(&key.project_id)
        .bind(&key.task_type)
        .bind(text)
        .bind(negative)
        .bind(provenance)
        .bind(bytes)
        .bind(now_ms)
        .bind(now_ms.saturating_add(ttl_ms))
        .execute(self.pool)
        .await
        .map_err(storage)?;
        self.cleanup(now_ms).await?;
        Ok(())
    }

    /// Remove expired entries, then the oldest ones until the cache fits
    /// `max_bytes`. Returns how many rows were removed.
    pub async fn cleanup(&self, now_ms: i64) -> Result<u64, IntelligenceError> {
        let mut removed = sqlx::query("DELETE FROM intelligence_results WHERE expires_at_ms <= ?")
            .bind(now_ms)
            .execute(self.pool)
            .await
            .map_err(storage)?
            .rows_affected();
        let rows = sqlx::query("SELECT identity, bytes FROM intelligence_results ORDER BY created_at_ms DESC, identity DESC")
            .fetch_all(self.pool)
            .await
            .map_err(storage)?;
        let mut kept: u64 = 0;
        for row in rows {
            kept += row.get::<i64, _>("bytes") as u64;
            if kept > self.max_bytes {
                sqlx::query("DELETE FROM intelligence_results WHERE identity = ?")
                    .bind(row.get::<String, _>("identity"))
                    .execute(self.pool)
                    .await
                    .map_err(storage)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    pub async fn stats(&self, project_id: &str) -> Result<CacheStats, IntelligenceError> {
        let row = sqlx::query(
            "SELECT COUNT(*) AS entries, COALESCE(SUM(negative_code IS NOT NULL), 0) AS negative,
                    COALESCE(SUM(bytes), 0) AS bytes
             FROM intelligence_results WHERE project_id = ?",
        )
        .bind(project_id)
        .fetch_one(self.pool)
        .await
        .map_err(storage)?;
        let counters = sqlx::query(
            "SELECT hits, misses FROM intelligence_cache_counters WHERE project_id = ?",
        )
        .bind(project_id)
        .fetch_optional(self.pool)
        .await
        .map_err(storage)?;
        Ok(CacheStats {
            entries: row.get::<i64, _>("entries") as u64,
            negative_entries: row.get::<i64, _>("negative") as u64,
            bytes: row.get::<i64, _>("bytes") as u64,
            hits: counters
                .as_ref()
                .map_or(0, |c| c.get::<i64, _>("hits") as u64),
            misses: counters
                .as_ref()
                .map_or(0, |c| c.get::<i64, _>("misses") as u64),
        })
    }
}
