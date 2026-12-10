"""Shell commands and prompt text shared by the Harbor and Pier adapters.

Nothing here imports Harbor or Pier, so it can be tested with a plain shell.
"""

from __future__ import annotations

import re
import shlex

# Newest ax release at the time of writing. Override with the agent kwarg
# ``ax_version`` (``--ak ax_version=2026.5.0``) to measure another release.
DEFAULT_AX_VERSION = "2026.4.0"

AX_REPO = "GaryWenneker/ax"
AX_BIN_DIR = "/usr/local/bin"
AX_BIN = f"{AX_BIN_DIR}/ax"
SETUP_LOG_NAME = "ax-setup.log"

MODES = ("mcp", "cli")

_VERSION_RE = re.compile(r"^\d+\.\d+\.\d+$")


def normalize_version(version: str | None) -> str:
    """Return ``X.Y.Z`` for ``X.Y.Z`` or ``vX.Y.Z``; refuse anything else.

    The value is placed in a shell command and a URL, so it is validated
    instead of quoted.
    """
    value = (version or DEFAULT_AX_VERSION).strip()
    if value.startswith("v"):
        value = value[1:]
    if not _VERSION_RE.match(value):
        raise ValueError(f"ax_version must look like 2026.4.0, got {version!r}")
    return value


def validate_mode(mode: str) -> str:
    if mode not in MODES:
        raise ValueError(f"ax_mode must be one of {', '.join(MODES)}, got {mode!r}")
    return mode


def system_packages_command() -> str:
    """Root step: the ax installer needs curl, tar and a certificate store."""
    return (
        "if command -v curl >/dev/null 2>&1 && command -v tar >/dev/null 2>&1; then :;"
        " elif command -v apk >/dev/null 2>&1; then"
        " apk add --no-cache curl tar ca-certificates;"
        " elif command -v apt-get >/dev/null 2>&1; then"
        " apt-get update && apt-get install -y curl tar ca-certificates;"
        " elif command -v dnf >/dev/null 2>&1; then"
        " dnf install -y curl tar;"
        " elif command -v yum >/dev/null 2>&1; then"
        " yum install -y curl tar;"
        ' else echo "ax-bench: no known package manager; assuming curl and tar exist" >&2;'
        " fi"
    )


def install_command(version: str | None = None) -> str:
    """Root step: install the pinned headless ax with ax's own installer.

    The installer is taken from the release tag, and it checks the archive
    against that release's SHA256SUMS. A failure here fails the trial setup:
    a trial that silently ran without ax would spoil the measurement.
    """
    v = normalize_version(version)
    url = f"https://raw.githubusercontent.com/{AX_REPO}/v{v}/install-slim.sh"
    return (
        "set -eu; "
        f"curl -fsSL {url} -o /tmp/ax-install-slim.sh; "
        f"AX_VERSION=v{v} AX_BIN_DIR={AX_BIN_DIR} AX_SKIP_PROJECT_INIT=1 "
        "sh /tmp/ax-install-slim.sh; "
        "rm -f /tmp/ax-install-slim.sh; "
        f"{AX_BIN} version"
    )


def version_check_command() -> str:
    return f"{AX_BIN} version"


def prepare_command(
    *,
    logs_dir: str,
    claude_config_dir: str | None = None,
    hooks: bool = True,
) -> str:
    """Agent step, run in the task's working directory at the start of ``run``.

    It indexes the working directory with ``ax init`` and keeps the files ax
    writes out of the task's git history. It runs inside the agent's time
    budget on purpose, so the cost of indexing is part of the measurement.

    The step never fails the trial. Some tasks start in a directory ax will
    not index (a home directory or the filesystem root); the agent then runs
    with ax installed but without a graph. What happened is in
    ``<logs_dir>/ax-setup.log`` and in its last line, ``ax-bench: index=...``.
    """
    log = shlex.quote(f"{logs_dir.rstrip('/')}/{SETUP_LOG_NAME}")
    lines = [
        f'export PATH="{AX_BIN_DIR}:$HOME/.local/bin:$PATH"',
        "export AX_TELEMETRY=0 AX_NO_SPINNER=1",
        f"mkdir -p {shlex.quote(logs_dir)} 2>/dev/null || true",
        "{",
        '  echo "ax-bench: cwd=$(pwd)"',
        "  ax version",
        "  ax telemetry off || true",
        "  AXB_GIT=0",
        "  if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then AXB_GIT=1; fi",
        '  AXB_BEFORE=""',
        '  if [ "$AXB_GIT" = 1 ]; then'
        ' AXB_BEFORE="$(git status --porcelain 2>/dev/null || true)"; fi',
        "  AXB_INDEX=ok",
        "  ax init --non-interactive --clean . </dev/null || AXB_INDEX=failed",
        "  ax status || true",
    ]
    if claude_config_dir:
        cfg = shlex.quote(claude_config_dir)
        # `ax init --non-interactive` connects no agent; this writes ax's
        # Claude Code hooks and instruction files, as a user's install does.
        lines.append("  ax install --yes --target claude --path . </dev/null || true")
        if hooks:
            # Harbor and Pier point CLAUDE_CONFIG_DIR at the trial's log
            # folder, so the hooks ax wrote to ~/.claude are copied there.
            lines += [
                f"  mkdir -p {cfg}",
                f"  if [ -f \"$HOME/.claude/settings.json\" ] && [ ! -f {cfg}/settings.json ]; then"
                f" cp \"$HOME/.claude/settings.json\" {cfg}/settings.json; fi",
            ]
    lines += [
        '  if [ "$AXB_GIT" = 1 ]; then',
        '    AXB_DIR="$(git rev-parse --git-dir)"',
        '    mkdir -p "$AXB_DIR/info"',
        # Files ax created: keep them out of `git status` and `git add -A`.
        "    git status --porcelain 2>/dev/null | while IFS= read -r l; do",
        '      case "$AXB_BEFORE" in *"$l"*) continue ;; esac',
        '      p="${l#???}"',
        '      case "$l" in',
        '        "?? "*) printf \'/%s\\n\' "$p" >> "$AXB_DIR/info/exclude" ;;',
        # Tracked files ax appended to (an existing AGENTS.md, for example).
        '        *) git update-index --skip-worktree -- "$p" 2>/dev/null || true ;;',
        "      esac",
        "    done",
        # ax's git hooks run sync, quality gates and memory capture on every
        # commit. A task's own git activity should not trigger them.
        "    for h in post-commit post-checkout post-merge; do",
        '      f="$AXB_DIR/hooks/$h"',
        '      if [ -f "$f" ] && grep -q "ax\' sync" "$f" 2>/dev/null; then rm -f "$f"; fi',
        "    done",
        "  fi",
        '  echo "ax-bench: index=$AXB_INDEX git=$AXB_GIT"',
        f"}} > {log} 2>&1 || true",
        f"tail -n 1 {log} 2>/dev/null || true",
    ]
    return "\n".join(lines)


def mcp_server_args(*, claude: bool) -> list[str]:
    """Arguments of the stdio MCP server, as ``ax install`` writes them."""
    path = "${CLAUDE_PROJECT_DIR:-.}" if claude else "."
    return ["serve", "--mcp", "--path", path]


CLI_PREAMBLE = """\
This environment has `ax`, a local code-intelligence CLI, on PATH. If the \
working directory is a code repository it has been indexed. Use it when you \
need to understand code structure; it is faster than reading whole files:

- `ax explore "<question or symbol names>"`: numbered source of the relevant symbols across files
- `ax query <name>`: find symbols by name
- `ax node <symbol>`: a symbol's full source with its direct callers and callees
- `ax callers <symbol>` / `ax callees <symbol>` / `ax impact <symbol>`: usages and change impact
- `ax sync`: refresh the index after you changed files

Treat ax output as source you have already read. Use ordinary shell tools \
for anything ax does not cover (configuration, data files, running programs). \
If an `ax` command fails, continue without it.

Task:

"""


def wrap_instruction(instruction: str, *, mode: str) -> str:
    """The task text the agent receives.

    With MCP the task text is left exactly as the benchmark wrote it: ax
    reaches the agent through its MCP tools, hooks and instruction files.
    A shell-only agent has no other channel, so it gets a short preamble.
    """
    if validate_mode(mode) == "cli":
        return CLI_PREAMBLE + instruction
    return instruction
