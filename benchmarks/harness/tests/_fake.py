"""A sandbox stand-in that records every command instead of running it."""

from __future__ import annotations

from types import SimpleNamespace
from typing import Any
from unittest.mock import AsyncMock, MagicMock


class FakeEnvironment(MagicMock):
    def __init__(self, *args: Any, **kwargs: Any) -> None:
        super().__init__(*args, **kwargs)
        self.commands: list[tuple[str | None, str]] = []
        self.uploads: list[str] = []

        async def _exec(command: str, user: Any = None, **_: Any) -> Any:
            self.commands.append((None if user is None else str(user), command))
            return SimpleNamespace(return_code=0, stdout="", stderr="")

        async def _upload(source_path: Any = None, target_path: Any = None, **kw: Any):
            try:
                self.uploads.append(open(source_path, encoding="utf-8").read())
            except Exception:
                pass

        self.exec = AsyncMock(side_effect=_exec)
        self.upload_file = AsyncMock(side_effect=_upload)
        self.agent_process_env = lambda env=None: env

    def text(self) -> str:
        return "\n".join(c for _, c in self.commands) + "\n".join(self.uploads)
