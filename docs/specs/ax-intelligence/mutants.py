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
