"""ax on Harbor, the framework that runs Terminal-Bench 2.1.

    harbor run -d terminal-bench/terminal-bench-2-1 \\
      -a ax_bench.harbor_agents:ClaudeCodeAx -m anthropic/<model> ...

Each class is the stock Harbor agent plus ax: same agent version, same flags,
same trajectory. Run the stock agent with the same model for the baseline.
"""

from __future__ import annotations

from typing import Any

from harbor.agents.installed.claude_code import ClaudeCode
from harbor.agents.installed.codex import Codex
from harbor.agents.installed.mini_swe_agent import MiniSweAgent
from harbor.models.task.config import MCPServerConfig

from ax_bench import core
from ax_bench._mixin import AxAgentMixin


class _HarborAx(AxAgentMixin):
    AX_MCP_SERVER_CLASS = MCPServerConfig

    def _ax_logs_dir(self) -> str:
        return self.environment_logs_dir.as_posix()

    async def install(self, environment: Any) -> None:
        await super().install(environment)
        await self.exec_as_root(environment, command=core.system_packages_command())
        await self.exec_as_root(
            environment, command=core.install_command(self._ax_version)
        )

    async def run(self, instruction: str, environment: Any, context: Any) -> None:
        instruction = await self._ax_before_run(instruction, environment)
        await super().run(instruction, environment, context)


class ClaudeCodeAx(_HarborAx, ClaudeCode):
    """Claude Code with the ax MCP server and ax's Claude Code hooks."""

    AX_DEFAULT_MODE = "mcp"
    AX_IS_CLAUDE = True

    @staticmethod
    def name() -> str:
        return "claude-code-ax"


class CodexAx(_HarborAx, Codex):
    """Codex CLI with the ax MCP server."""

    AX_DEFAULT_MODE = "mcp"

    @staticmethod
    def name() -> str:
        return "codex-ax"


class MiniSweAgentAx(_HarborAx, MiniSweAgent):
    """mini-swe-agent (shell only) with the ax CLI and a short preamble."""

    AX_DEFAULT_MODE = "cli"

    @staticmethod
    def name() -> str:
        return "mini-swe-agent-ax"
