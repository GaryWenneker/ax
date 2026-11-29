#!/usr/bin/env python3
"""Hand-written mutants for crates/ax-intelligence.

    python3 docs/specs/ax-intelligence/mutants.py

Each mutant replaces one exact piece of source, runs the crate's tests and
must make them fail. The script fails closed: a pattern that is not found
exactly once, a file that did not change, a restore that leaves a diff, or a
test run that ends in anything but "passed" or "failed" stops it with exit 1.
Needs a clean `git status` for the crate; restores with `git checkout`.
"""
import os
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
CRATE = "crates/ax-intelligence"
ENV = dict(os.environ, CARGO_TARGET_DIR=os.environ.get("CARGO_TARGET_DIR", "target-intelligence"))

# (name, file, original, replacement)
MUTANTS = [
    ("version gate off by one", "src/contract.rs", "if found > u64::from(CONTRACT_VERSION) {", "if found > 1 + u64::from(CONTRACT_VERSION) {"),
    ("version 0 accepted", "src/contract.rs", ".filter(|version| *version >= 1)", ".filter(|_| true)"),
    ("external allowed at level 1", "src/config.rs", "self.enabled && self.level >= 2 && !self.offline", "self.enabled && self.level >= 1 && !self.offline"),
    ("external allowed while offline", "src/config.rs", "self.level >= 2 && !self.offline && self.security", "self.level >= 2 && self.security"),
    ("external allowed without the switch", "src/config.rs", "!self.offline && self.security.external_processing", "!self.offline"),
    ("local models without loopback switch", "src/config.rs", "self.enabled && self.level >= 1 && self.security.allow_loopback", "self.enabled && self.level >= 1"),
    ("project may raise the level", "src/config.rs", "(project.level > user.level, \"level\"),", "(false, \"level\"),"),
    ("project may switch on", "src/config.rs", "(raised(user.enabled, project.enabled), \"enabled\"),", "(false, \"enabled\"),"),
    ("project may leave offline mode", "src/config.rs", "(lowered(user.offline, project.offline), \"offline\"),", "(false, \"offline\"),"),
    ("project may add a provider", "src/config.rs", "        if !allowed {\n            return Some(format!(\"providers.{name}\"));", "        if false && !allowed {\n            return Some(format!(\"providers.{name}\"));"),
    ("any credential reference accepted", "src/config.rs", "        return path.starts_with('/') && path.len() > 1 && !path.contains(\"..\");\n    }\n    false", "        return path.starts_with('/') && path.len() > 1 && !path.contains(\"..\");\n    }\n    true"),
    ("unknown provider keys accepted", "src/config.rs", ".find(|key| !PROVIDER_KEYS.contains(&key.as_str()))", ".find(|_| false)"),
    ("level above 4 accepted", "src/config.rs", ".filter(|level| *level <= u64::from(MAX_LEVEL))", ".filter(|_| true)"),
    ("negative budget accepted", "src/config.rs", "if number < 0.0 || (positive && number == 0.0) {", "if positive && number == 0.0 {"),
    ("unknown capability accepted", "src/config.rs", "if !CAPABILITIES.contains(&name) {", "if false {"),
    ("missing profile accepted", "src/config.rs", "if !BUILTIN_PROFILES.contains(&profile) && !profiles.contains_key(profile) {", "if false {"),
    ("invalid config stays on", "src/config.rs", "        Err(error) => return off(error),\n    };\n    let Some(project) = project else {", "        Err(_) => IntelligenceConfig { enabled: true, ..IntelligenceConfig::default() },\n    };\n    let Some(project) = project else {"),
    ("broken file read as absent", "src/config.rs", ".map_err(|_| invalid(label, \"is not valid JSON\"))?;", ".unwrap_or(Value::Null);"),
    ("status prints the reference", "src/config.rs", ".and_then(|reference| reference.split(':').next())", ".map(|reference| reference)"),
    ("mock ignores its failure", "src/provider/mock.rs", "if let Some(failure) = &self.failure {\n            return Err(failure.clone());\n        }", ""),
    ("mock digest ignores the text", "src/provider/mock.rs", "            digest.write(item.text.as_bytes());\n", ""),
    ("no deadline", "src/runtime.rs", "let deadline = Duration::from_millis(request.deadline_ms);", "let deadline = Duration::from_secs(3600);"),
    ("zero deadline reaches the provider", "src/runtime.rs", "    if request.deadline_ms == 0 {\n        return Err(IntelligenceError::Timeout);\n    }\n", ""),
    ("cancel ignored", "src/runtime.rs", "        _ = cancel.cancelled() => Err(IntelligenceError::Cancelled),\n", "        _ = std::future::pending::<()>() => Err(IntelligenceError::Cancelled),\n"),
    ("latency not recorded", "src/runtime.rs", "response.execution.latency_ms = started.elapsed().as_millis() as u64;", ""),
    ("two errors share a code", "src/error.rs", "Self::Timeout => \"timeout\",", "Self::Timeout => \"cancelled\","),
    # plan 08: storage and cache
    ("rollback keeps the version row", "src/storage.rs", "\"DELETE FROM intelligence_schema_versions WHERE scope = ? AND version = ?\"", "\"DELETE FROM intelligence_schema_versions WHERE scope = ? AND version = ? AND 0\""),
    ("version table never dropped", "src/storage.rs", "if left.get::<i64, _>(\"n\") == 0 {", "if false {"),
    ("rollback above the current version accepted", "src/storage.rs", "    if to > at {", "    if false {"),
    ("migrate reapplies a version", "src/storage.rs", "        if step.version <= at {", "        if false {"),
    ("a down script forgets a table", "src/storage.rs", "            \"DROP TABLE IF EXISTS intelligence_profiles\",\n", ""),
    ("failure injected after commit is not atomic", "src/storage.rs", "            if fail_at == Some(index) {\n                return Err(IntelligenceError::Storage(\"injected failure\".into()));\n            }", "            if fail_at == Some(index) {\n                tx.commit().await.map_err(storage)?;\n                return Err(IntelligenceError::Storage(\"injected failure\".into()));\n            }"),
    ("cache ignores the project", "src/cache.rs", "WHERE identity = ? AND project_id = ? AND expires_at_ms > ?", "WHERE identity = ? AND ? IS NOT NULL AND expires_at_ms > ?"),
    ("cache serves an entry at its expiry", "src/cache.rs", "AND project_id = ? AND expires_at_ms > ?", "AND project_id = ? AND expires_at_ms >= ?"),
    ("cache stores a response that is not completed", "src/cache.rs", "if response.status != ResponseStatus::Completed || ttl_ms <= 0 {", "if ttl_ms <= 0 {"),
    ("hit not marked cached", "src/cache.rs", "                response.execution.cached = true;\n", ""),
    ("hit keeps its cost", "src/cache.rs", "                response.usage.estimated_cost = 0.0;\n", ""),
    ("identity without length prefix", "src/cache.rs", "            hasher.update(&(part.len() as u64).to_le_bytes());\n", ""),
    ("identity ignores the policy version", "src/cache.rs", "            &self.policy_version,\n", "            \"\",\n"),
    ("identity ignores the source revision", "src/cache.rs", "            &self.source_revision_hash,\n", "            \"\",\n"),
    ("size cap ignored", "src/cache.rs", "            if kept > self.max_bytes {", "            if false {"),
    ("oversized response stored", "src/cache.rs", "        if text.len() as u64 > self.max_bytes {", "        if false {"),
    ("misses not counted", "src/cache.rs", "let (hits, misses) = if hit { (1, 0) } else { (0, 1) };", "let (hits, misses) = if hit { (1, 0) } else { (0, 0) };"),
    ("unreadable row served as a hit", "src/cache.rs", "                    self.count(&key.project_id, false).await?;\n                    return Ok(None);\n                };", "                    return Ok(Some(CacheHit::Negative(String::new())));\n                };"),
    # plan 04: credentials
    ('Debug prints the secret', 'src/credentials.rs', "impl std::fmt::Debug for Secret {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n        f.write_str(MASK)", "impl std::fmt::Debug for Secret {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n        f.write_str(&self.0)"),
    ('Display prints the secret', 'src/credentials.rs', "impl std::fmt::Display for Secret {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n        f.write_str(MASK)", "impl std::fmt::Display for Secret {\n    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {\n        f.write_str(&self.0)"),
    ('env value not trimmed', 'src/credentials.rs', '.map(|value| value.trim().to_string())', '.map(|value| value.to_string())'),
    ('empty env value accepted', 'src/credentials.rs', '                .filter(|value| !value.is_empty())\n', ''),
    ('project entry not preferred', 'src/credentials.rs', 'if let Some(project) = self.project_id {', 'if let Some(project) = None::<&str> {'),
    ('file permissions ignored', 'src/credentials.rs', 'if meta.permissions().mode() & 0o077 != 0 {', 'if false {'),
    ('group-readable file accepted', 'src/credentials.rs', 'meta.permissions().mode() & 0o077 != 0', 'meta.permissions().mode() & 0o007 != 0'),
    ('file inside the project accepted', 'src/credentials.rs', '            if real.starts_with(&root) {', '            if false {'),
    ('file size cap ignored', 'src/credentials.rs', 'if meta.len() > MAX_FILE_BYTES {', 'if false {'),
    ('empty credential file accepted', 'src/credentials.rs', '        if value.is_empty() {\n            return Err(IntelligenceError::CredentialMissing);\n        }\n        Ok(Secret::new(value))', '        Ok(Secret::new(value))'),
    ('empty value stored', 'src/credentials.rs', 'if secret.expose().trim().is_empty() {', 'if false {'),
    ('credential name unchecked', 'src/credentials.rs', '    if store_name(name) {\n        Ok(())', '    if true {\n        Ok(())'),
    ('remove always confirms', 'src/credentials.rs', 'self.store.delete(&store_id(name, scope))', 'self.store.delete(&store_id(name, scope)).map(|_| true)'),
    ('project id stored in clear', 'src/credentials.rs', 'blake3::hash(project.as_bytes()).to_hex()', 'project'),
    ('parent traversal in a file reference accepted', 'src/credentials.rs', 'path.starts_with(\'/\') && path.len() > 1 && !path.contains("..")', "path.starts_with('/') && path.len() > 1"),
    ('relative file reference accepted', 'src/credentials.rs', "if path.starts_with('/') && path.len() > 1", 'if path.len() > 1'),
    ('present hides a store failure', 'src/credentials.rs', '            Err(error) => Err(error),\n        }\n    }\n}', '            Err(_) => Ok(false),\n        }\n    }\n}'),
    ('keychain name with a slash accepted', 'src/credentials.rs', '            .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))\n}', '            .all(|c| c.is_ascii_alphanumeric() || "_-./".contains(c))\n}'),
    ("credential codes collide", "src/error.rs", 'Self::CredentialMissing => "credential_missing",', 'Self::CredentialMissing => "credential_unsafe",'),
    # plan 07: budget
    ('estimate rounds down', 'src/budget.rs', '(amount * MICROS).ceil() as i64', '(amount * MICROS).floor() as i64'),
    ('unknown price is free', 'src/budget.rs', '.ok_or(IntelligenceError::PriceUnknown)?;', '.unwrap_or(0.0);'),
    ('exchange rate assumed 1', 'src/budget.rs', 'config\n        .usd_per_eur\n        .ok_or(IntelligenceError::CurrencyRateMissing)?;', 'config.usd_per_eur.unwrap_or(1.0);'),
    ('USD to EUR multiplies', 'src/budget.rs', '("USD", "EUR") => Ok(amount / rate),', '("USD", "EUR") => Ok(amount * rate),'),
    ('estimate ignores output', 'src/budget.rs', '+ max_output_tokens as f64 * price.output', ''),
    ('hard limit off by one', 'src/budget.rs', 'if committed.saturating_add(request.micros) > limit.limit_micros {', 'if committed.saturating_add(request.micros) >= limit.limit_micros {'),
    ('hard limit ignored', 'src/budget.rs', '                if limit.hard {\n                    return Err(IntelligenceError::BudgetExceeded);\n                }\n', ''),
    ('reservation not in an immediate transaction', 'src/budget.rs', 'begin_with("BEGIN IMMEDIATE")', 'begin_with("BEGIN DEFERRED")'),
    ('released reservations still count', 'src/budget.rs', "WHEN state = 'released' THEN 0", "WHEN state = 'never' THEN 0"),
    ('actual cost ignored in the total', 'src/budget.rs', 'ELSE COALESCE(actual_micros, reserved_micros) END', 'ELSE reserved_micros END'),
    ('task cap ignored', 'src/budget.rs', 'if request\n            .max_task_micros\n            .is_some_and(|max| request.micros > max)\n        {', 'if false {'),
    ('currency mismatch ignored', 'src/budget.rs', 'if limit.currency != request.currency {', 'if false {'),
    ('budget of another scope id applies', 'src/budget.rs', '            if limit.scope_id != value {\n                continue;\n            }\n', ''),
    ('settled row can be settled again', 'src/budget.rs', "reasoning_tokens = ?, settled_at_ms = ?\n             WHERE request_id = ? AND state = 'reserved'", 'reasoning_tokens = ?, settled_at_ms = ?\n             WHERE request_id = ?'),
    ('missing usage marked settled', 'src/budget.rs', '} else {\n            "estimated"\n        };', '} else {\n            "settled"\n        };'),
    ('recovery misses the exact age', 'src/budget.rs', "WHERE state = 'reserved' AND created_at_ms <= ?", "WHERE state = 'reserved' AND created_at_ms < ?"),
    ('recovery closes fresh reservations', 'src/budget.rs', '.bind(now_ms.saturating_sub(max_age_ms))', '.bind(now_ms)'),
    ('day budget counts the month', 'src/budget.rs', 'Period::Day => ("day", day),', 'Period::Day => ("month", month),'),
    ('year not advanced for January and February', 'src/budget.rs', 'i64::from(month <= 2)', '0'),
    ('export includes the end bound', 'src/budget.rs', 'created_at_ms >= ? AND created_at_ms < ? ORDER BY', 'created_at_ms >= ? AND created_at_ms <= ? ORDER BY'),
    ('csv fields not quoted', 'src/budget.rs', 'if text.contains([\',\', \'"\', \'\\n\', \'\\r\']) {', 'if false {'),
    ('simulated month is 31 days', 'src/budget.rs', 'u64::from(cycles_per_day) * 30 * u64::from(external_percent)', 'u64::from(cycles_per_day) * 31 * u64::from(external_percent)'),
    ('negative reservation accepted', 'src/budget.rs', 'if request.micros < 0 {', 'if false {'),
    ('budget definition unchecked', 'src/budget.rs', 'if column(&limit.scope).is_none() || limit.limit_micros < 0 || limit.scope_id.is_empty() {', 'if false {'),
]


def run(args, **kw):
    return subprocess.run(args, cwd=ROOT, env=ENV, text=True, capture_output=True, **kw)


def tests():
    """True when the suite passes, False when it fails; anything else stops."""
    result = run(["cargo", "test", "-p", "ax-intelligence", "--offline"], timeout=900)
    out = result.stdout + result.stderr
    if result.returncode == 0 and "test result: ok" in out and "FAILED" not in out:
        return True
    if result.returncode != 0 and ("test result: FAILED" in out or "error[E" in out or "error: " in out):
        return False
    sys.exit(f"mutants: unreadable test outcome (exit {result.returncode})\n{out[-2000:]}")


def main():
    if run(["git", "status", "--porcelain", CRATE]).stdout.strip():
        sys.exit("mutants: the crate has uncommitted changes; commit or stash first")
    if not tests():
        sys.exit("mutants: the suite is not green before mutation")
    survivors = []
    for name, file, original, replacement in MUTANTS:
        path = os.path.join(ROOT, CRATE, file)
        source = open(path, encoding="utf-8").read()
        if source.count(original) != 1:
            sys.exit(f"mutants: pattern for '{name}' found {source.count(original)} times in {file}")
        mutated = source.replace(original, replacement)
        if mutated == source:
            sys.exit(f"mutants: '{name}' did not change {file}")
        open(path, "w", encoding="utf-8").write(mutated)
        try:
            killed = not tests()
        finally:
            run(["git", "checkout", "--", os.path.join(CRATE, file)])
        if run(["git", "status", "--porcelain", CRATE]).stdout.strip():
            sys.exit(f"mutants: restore after '{name}' left a diff")
        print(f"{'killed  ' if killed else 'SURVIVED'}  {name}", flush=True)
        if not killed:
            survivors.append(name)
    print(f"\nmutants: {len(MUTANTS) - len(survivors)}/{len(MUTANTS)} killed")
    if survivors:
        sys.exit("mutants: survivors: " + "; ".join(survivors))


if __name__ == "__main__":
    main()
