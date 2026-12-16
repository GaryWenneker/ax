"""ax on Pier, the framework that runs DeepSWE v1.1.

    pier run -p deep-swe/tasks \\
      --agent-import-path ax_bench.pier_agents:MiniSweAgentAx -m anthropic/<model> ...

Each class is the stock Pier agent plus ax. Run the stock agent with the same
model for the baseline. ax is installed in the install phase and needs no
network while the agent works, so the agent's network allowlist is unchanged.
"""

from __future__ import annotations

from typing import Any

from pier.agents.installed.claude_code import ClaudeCode
from pier.agents.installed.codex import Codex
from pier.agents.installed.mini_swe_agent import MiniSweAgent
from pier.models.agent.install import AgentInstallSpec, InstallStep
from pier.models.task.config import MCPServerConfig
from pier.models.trial.paths import EnvironmentPaths

from ax_bench import core
from ax_bench._mixin import AxAgentMixin


class _PierAx(AxAgentMixin):
    AX_MCP_SERVER_CLASS = MCPServerConfig

    def _ax_logs_dir(self) -> str:
        return EnvironmentPaths.agent_dir.as_posix()

    def install_spec(self) -> AgentInstallSpec:
        spec = super().install_spec()
        steps = [
            *spec.steps,
            InstallStep(
                user="root",
                env={"DEBIAN_FRONTEND": "noninteractive"},
                run=core.system_packages_command(),
            ),
            InstallStep(user="root", run=core.install_command(self._ax_version)),
        ]
        verification = spec.verification_command
        check = core.version_check_command()
        return AgentInstallSpec(
            agent_name=self.name(),
            version=spec.version,
            steps=steps,
            verification_command=f"{verification} && {check}" if verification else check,
            metadata={**spec.metadata, "ax_version": self._ax_version},
        )

    async def run(self, instruction: str, environment: Any, context: Any) -> None:
        instruction = await self._ax_before_run(instruction, environment)
        await super().run(instruction, environment, context)


class ClaudeCodeAx(_PierAx, ClaudeCode):
    """Claude Code with the ax MCP server and ax's Claude Code hooks."""

    AX_DEFAULT_MODE = "mcp"
    AX_IS_CLAUDE = True

    @staticmethod
    def name() -> str:
        return "claude-code-ax"


class CodexAx(_PierAx, Codex):
    """Codex CLI with the ax MCP server."""

    AX_DEFAULT_MODE = "mcp"

    @staticmethod
    def name() -> str:
        return "codex-ax"


class MiniSweAgentAx(_PierAx, MiniSweAgent):
    """mini-swe-agent (shell only) with the ax CLI and a short preamble.

    This is the harness of the public DeepSWE leaderboard plus ax.
    """

    AX_DEFAULT_MODE = "cli"

    @staticmethod
    def name() -> str:
        return "mini-swe-agent-ax"
