"""Runs the real ax binary through the prepare step in a throwaway project.

Set AX_BENCH_TEST_BIN to a directory that holds an `ax` binary; without it
the tests that need ax are skipped.
"""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

import pytest

from ax_bench import core

AX_DIR = os.environ.get("AX_BENCH_TEST_BIN")
needs_ax = pytest.mark.skipif(not AX_DIR, reason="AX_BENCH_TEST_BIN not set")


def test_version_is_validated():
    assert core.normalize_version("v2026.5.0") == "2026.5.0"
    assert core.normalize_version(None) == core.DEFAULT_AX_VERSION
    with pytest.raises(ValueError):
        core.normalize_version("2026.4.0; rm -rf /")


def test_install_command_pins_the_release():
    cmd = core.install_command("2026.4.0")
    assert "/GaryWenneker/ax/v2026.4.0/install-slim.sh" in cmd
    assert "AX_VERSION=v2026.4.0" in cmd


def test_instruction_is_untouched_with_mcp():
    assert core.wrap_instruction("do it", mode="mcp") == "do it"
    wrapped = core.wrap_instruction("do it", mode="cli")
    assert wrapped.endswith("do it") and "ax explore" in wrapped
    with pytest.raises(ValueError):
        core.wrap_instruction("x", mode="other")


def _run_prepare(tmp_path: Path, project: Path, **kwargs) -> str:
    home = tmp_path / "home"
    home.mkdir(exist_ok=True)
    logs = tmp_path / "logs"
    cmd = core.prepare_command(logs_dir=str(logs), **kwargs).replace(
        core.AX_BIN_DIR, AX_DIR
    )
    env = {"HOME": str(home), "PATH": f"{AX_DIR}:/usr/bin:/bin"}
    out = subprocess.run(
        ["bash", "-c", cmd], cwd=project, env=env, capture_output=True, text=True
    )
    assert out.returncode == 0, out.stderr
    return out.stdout.strip()


def _git(project: Path, *args: str) -> str:
    return subprocess.run(
        ["git", "-c", "user.name=t", "-c", "user.email=t@example.com", *args],
        cwd=project,
        capture_output=True,
        text=True,
        check=True,
    ).stdout


@needs_ax
def test_prepare_indexes_and_keeps_git_clean(tmp_path: Path):
    project = tmp_path / "proj"
    project.mkdir()
    (project / "m.py").write_text("def add(a, b):\n    return a + b\n")
    (project / "AGENTS.md").write_text("# Project rules\n")
    _git(project, "init", "-q")
    _git(project, "add", "-A")
    _git(project, "commit", "-qm", "init")

    cfg = tmp_path / "logs" / "sessions"
    last = _run_prepare(tmp_path, project, claude_config_dir=str(cfg))

    assert last == "ax-bench: index=ok git=1"
    assert (project / ".ax" / "ax.db").exists()
    # Nothing ax wrote shows up for the task's own git commands.
    assert _git(project, "status", "--porcelain") == ""
    (project / "new.py").write_text("x = 1\n")
    _git(project, "add", "-A")
    assert _git(project, "diff", "--cached", "--name-only").split() == ["new.py"]
    # ax's git hooks are gone, its Claude Code hooks are where Claude reads them.
    hooks = project / ".git" / "hooks"
    assert not [h for h in hooks.iterdir() if not h.name.endswith(".sample")]
    assert "read-guard" in (cfg / "settings.json").read_text()
    # The index answers.
    env = {"HOME": str(tmp_path / "home"), "PATH": f"{AX_DIR}:/usr/bin:/bin"}
    out = subprocess.run(
        ["ax", "query", "add"], cwd=project, env=env, capture_output=True, text=True
    )
    assert "add" in out.stdout


@needs_ax
def test_prepare_without_hooks_or_git(tmp_path: Path):
    project = tmp_path / "plain"
    project.mkdir()
    (project / "m.py").write_text("def add(a, b):\n    return a + b\n")
    cfg = tmp_path / "logs" / "sessions"
    last = _run_prepare(tmp_path, project, claude_config_dir=str(cfg), hooks=False)
    assert last == "ax-bench: index=ok git=0"
    assert not (cfg / "settings.json").exists()


@needs_ax
def test_prepare_never_fails_the_trial(tmp_path: Path):
    # A home directory is refused by `ax init`; the step still succeeds.
    home = tmp_path / "home"
    home.mkdir()
    last = _run_prepare(tmp_path, home)
    assert last.startswith("ax-bench: index=")
