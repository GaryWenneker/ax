from __future__ import annotations

from pathlib import Path

import pytest

pytest.importorskip("pier")

from pier.agents.factory import AgentFactory  # noqa: E402

from _fake import FakeEnvironment  # noqa: E402


def _agent(tmp_path: Path, cls: str, model: str, **kwargs):
    return AgentFactory.create_agent_from_import_path(
        f"ax_bench.pier_agents:{cls}",
        logs_dir=tmp_path,
        model_name=model,
        **kwargs,
    )


def test_install_spec_adds_the_pinned_ax(tmp_path):
    agent = _agent(tmp_path, "MiniSweAgentAx", "anthropic/claude-opus-5-5", ax_version="v2026.5.0")
    spec = agent.install_spec()
    assert spec.agent_name == "mini-swe-agent-ax"
    assert spec.steps[-1].user == "root"
    assert "AX_VERSION=v2026.5.0" in spec.steps[-1].run
    assert spec.verification_command.endswith("/usr/local/bin/ax version")
    assert spec.metadata["ax_version"] == "2026.5.0"
    stock = _agent(tmp_path, "MiniSweAgentAx", "anthropic/claude-opus-5-5")
    assert stock.install_spec().fingerprint() != spec.fingerprint()


def test_network_allowlist_is_the_stock_one(tmp_path, monkeypatch):
    monkeypatch.setenv("ANTHROPIC_API_KEY", "test-key")
    agent = _agent(tmp_path, "ClaudeCodeAx", "anthropic/claude-opus-5-5")
    assert agent.network_allowlist().domains == ["api.anthropic.com"]


async def test_mini_swe_agent_gets_the_cli_preamble(tmp_path, monkeypatch):
    monkeypatch.setenv("ANTHROPIC_API_KEY", "test-key")
    agent = _agent(tmp_path, "MiniSweAgentAx", "anthropic/claude-opus-5-5")
    env = FakeEnvironment()
    await agent.run("Fix the bug.", env, None)
    assert "ax init --non-interactive" in env.commands[0][1]
    assert agent.mcp_servers == []
    text = env.text()
    assert "ax explore" in text and "Fix the bug." in text


async def test_claude_run_prepares_ax_then_registers_mcp(tmp_path, monkeypatch):
    monkeypatch.setenv("ANTHROPIC_API_KEY", "test-key")
    agent = _agent(tmp_path, "ClaudeCodeAx", "anthropic/claude-opus-5-5")
    env = FakeEnvironment()
    await agent.run("Fix the bug.", env, None)
    assert "ax init --non-interactive" in env.commands[0][1]
    text = env.text()
    assert "/usr/local/bin/ax" in text and "--mcp" in text
    assert "ax explore" not in text
