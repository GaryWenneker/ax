"""The part of the adapters that is the same for Harbor and Pier."""

from __future__ import annotations

from typing import Any

from ax_bench import core


def _as_bool(value: Any, name: str) -> bool:
    if isinstance(value, bool):
        return value
    if isinstance(value, str) and value.strip().lower() in ("true", "1", "yes", "on"):
        return True
    if isinstance(value, str) and value.strip().lower() in ("false", "0", "no", "off"):
        return False
    raise ValueError(f"{name} must be true or false, got {value!r}")


class AxAgentMixin:
    """Adds ax to an installed agent of Harbor or Pier.

    Agent kwargs (``--ak name=value``):

    - ``ax_version``: ax release to install, default ``core.DEFAULT_AX_VERSION``.
    - ``ax_mode``: ``mcp`` or ``cli``; the default depends on the host agent.
    - ``ax_hooks``: Claude Code only. ``false`` leaves out ax's hooks
      (read guard, prompt hook, turn memory). Default ``true``, as installed
      by ``ax install``.
    """

    AX_DEFAULT_MODE = "mcp"
    AX_IS_CLAUDE = False
    AX_MCP_SERVER_CLASS: Any = None  # set by the framework module

    def __init__(
        self,
        *args: Any,
        ax_version: str | None = None,
        ax_mode: str | None = None,
        ax_hooks: bool | str = True,
        **kwargs: Any,
    ) -> None:
        self._ax_version = core.normalize_version(
            None if ax_version is None else str(ax_version)
        )
        self._ax_mode = core.validate_mode(ax_mode or self.AX_DEFAULT_MODE)
        self._ax_hooks = _as_bool(ax_hooks, "ax_hooks")
        super().__init__(*args, **kwargs)

    # -- helpers used by the framework subclasses ---------------------------

    def _ax_logs_dir(self) -> str:
        raise NotImplementedError

    def _ax_claude_config_dir(self) -> str | None:
        if not self.AX_IS_CLAUDE:
            return None
        return f"{self._ax_logs_dir().rstrip('/')}/sessions"

    def _ax_prepare_command(self) -> str:
        return core.prepare_command(
            logs_dir=self._ax_logs_dir(),
            claude_config_dir=self._ax_claude_config_dir(),
            hooks=self._ax_hooks,
        )

    def _ax_register_mcp_server(self) -> None:
        if self._ax_mode != "mcp":
            return
        servers = list(getattr(self, "mcp_servers", None) or [])
        if any(getattr(s, "name", None) == "ax" for s in servers):
            return
        servers.append(
            self.AX_MCP_SERVER_CLASS(
                name="ax",
                transport="stdio",
                command=core.AX_BIN,
                args=core.mcp_server_args(claude=self.AX_IS_CLAUDE),
            )
        )
        self.mcp_servers = servers

    async def _ax_before_run(self, instruction: str, environment: Any) -> str:
        await self.exec_as_agent(environment, command=self._ax_prepare_command())
        self._ax_register_mcp_server()
        return core.wrap_instruction(instruction, mode=self._ax_mode)
