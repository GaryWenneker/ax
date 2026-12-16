from __future__ import annotations

from pathlib import Path

import pytest

pytest.importorskip("harbor")

from harbor.agents.factory import AgentFactory  # noqa: E402

from _fake import FakeEnvironment  # noqa: E402


def _agent(tmp_path: Path, cls: str, model: str, **kwargs):
    return AgentFactory.create_agent_from_import_path(
        f"ax_bench.harbor_agents:{cls}",
        logs_dir=tmp_path,
        model_name=model,
        **kwargs,
    )


def test_names_differ_from_the_stock_agents(tmp_path):
    assert _agent(tmp_path, "ClaudeCodeAx", "anthropic/claude-opus-5-5").name() == "claude-code-ax"
    assert _agent(tmp_path, "MiniSweAgentAx", "anthropic/claude-opus-5-5").name() == "mini-swe-agent-ax"
    assert _agent(tmp_path, "CodexAx", "openai/gpt-5.5").name() == "codex-ax"


def test_bad_kwargs_are_refused(tmp_path):
    with pytest.raises(ValueError):
        _agent(tmp_path, "ClaudeCodeAx", "anthropic/claude-opus-5-5", ax_version="latest")
    with pytest.raises(ValueError):
        _agent(tmp_path, "ClaudeCodeAx", "anthropic/claude-opus-5-5", ax_mode="x")


async def test_install_adds_the_pinned_ax(tmp_path):
    agent = _agent(tmp_path, "ClaudeCodeAx", "anthropic/claude-opus-5-5", ax_version="2026.5.0")
    env = FakeEnvironment()
    await agent.install(env)
    user, last = env.commands[-1]
    assert user == "root"
    assert "AX_VERSION=v2026.5.0" in last
    assert any("claude" in c for _, c in env.commands[:-1])


async def test_claude_run_prepares_ax_then_registers_mcp(tmp_path, monkeypatch):
    monkeypatch.setenv("ANTHROPIC_API_KEY", "test-key")
    agent = _agent(tmp_path, "ClaudeCodeAx", "anthropic/claude-opus-5-5")
    env = FakeEnvironment()
    await agent.run("Fix the bug.", env, None)
    first = env.commands[0][1]
    assert "ax init --non-interactive" in first
    assert "/logs/agent/sessions/settings.json" in first
    text = env.text()
    assert '"/usr/local/bin/ax"' in text and '"--mcp"' in text
    # The task text is passed on unchanged.
    assert "Fix the bug." in env.uploads
    assert [s.name for s in agent.mcp_servers] == ["ax"]


async def test_mini_swe_agent_gets_the_cli_preamble(tmp_path, monkeypatch):
    monkeypatch.setenv("ANTHROPIC_API_KEY", "test-key")
    agent = _agent(tmp_path, "MiniSweAgentAx", "anthropic/claude-opus-5-5")
    env = FakeEnvironment()
    await agent.run("Fix the bug.", env, None)
    assert "ax init --non-interactive" in env.commands[0][1]
    assert agent.mcp_servers == []
    text = env.text()
    assert "ax explore" in text and "Fix the bug." in text
