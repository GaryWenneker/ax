#!/usr/bin/env python3
"""Contract tests for the packages that install ax in an agent.

  packaging/claude-code-plugin   the Claude Code plugin (marketplace: .claude-plugin/marketplace.json)
  packaging/codex-plugin         the Codex plugin (marketplace: .agents/plugins/marketplace.json)
  gemini-extension.json          the Gemini CLI extension, which has to sit in the repository root

Each holds no program, no MCP server and no hook: it carries one setup text
that installs the released ax and runs `ax install` for its agent. Standard
library only.
"""

from __future__ import annotations

import json
import re
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CLAUDE = ROOT / "packaging" / "claude-code-plugin"
CODEX = ROOT / "packaging" / "codex-plugin"
PNG = bytes.fromhex("89504e470d0a1a0a")
INSTALLERS = (
    "curl -fsSL https://getax.wenneker.io/install-slim.sh | sh",
    "irm https://getax.wenneker.io/install-slim.ps1 | iex",
)


def load(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def ax_version() -> str:
    text = (ROOT / "crates" / "ax-cli" / "Cargo.toml").read_text(encoding="utf-8")
    return re.search(r'(?m)^version = "([^"]+)"', text).group(1)


def front_matter(path: Path) -> dict[str, str]:
    """The `key: value` lines between the two `---` lines that open a skill."""
    lines = path.read_text(encoding="utf-8").split("\n")
    assert lines[0] == "---", path
    return dict(line.split(": ", 1) for line in lines[1 : lines.index("---", 1)])


def setup_texts() -> dict[str, str]:
    """The setup text of each agent, by its `ax install --target` id."""
    command = tomllib.loads((ROOT / "commands" / "ax" / "setup.toml").read_text(encoding="utf-8"))
    return {
        "claude": (CLAUDE / "skills" / "setup" / "SKILL.md").read_text(encoding="utf-8"),
        "codex": (CODEX / "skills" / "setup" / "SKILL.md").read_text(encoding="utf-8"),
        "gemini": command["prompt"],
    }


class DocumentedCommands(unittest.TestCase):
    """The commands the docs give fetch only the folders named after `--sparse`.

    Without `--sparse` an agent clones the whole repository, so the docs name
    the folders, and those have to hold the marketplace file and the plugin it
    points at.
    """

    DOCS = (
        "README.md",
        "site/src/content/docs/getting-started/installation.md",
    )
    COMMANDS = {
        "packaging/claude-code-plugin/README.md": (
            "claude plugin marketplace add GaryWenneker/ax --sparse .claude-plugin packaging/claude-code-plugin",
            "claude plugin install ax@getax",
        ),
        "packaging/codex-plugin/README.md": (
            "codex plugin marketplace add GaryWenneker/ax --sparse .agents/plugins --sparse packaging/codex-plugin",
            "codex plugin add ax@getax",
        ),
    }

    def test_every_page_gives_the_same_commands(self) -> None:
        for readme, commands in self.COMMANDS.items():
            for page in (readme, *self.DOCS):
                text = (ROOT / page).read_text(encoding="utf-8")
                for command in commands:
                    self.assertIn(command, text, page)

    def test_the_sparse_folders_hold_the_marketplace_file_and_its_plugin(self) -> None:
        cases = (
            (".claude-plugin/marketplace.json", (".claude-plugin", "packaging/claude-code-plugin")),
            (".agents/plugins/marketplace.json", (".agents/plugins", "packaging/codex-plugin")),
        )
        for marketplace, folders in cases:
            command = next(
                add for add, _ in self.COMMANDS.values() if all(f" {folder}" in add for folder in folders)
            )
            named = [part for part in command.split(" --sparse ", 1)[1].replace("--sparse ", "").split()]
            self.assertEqual(tuple(named), folders, command)
            self.assertIn(str(Path(marketplace).parent.as_posix()), folders, marketplace)
            source = load(ROOT / marketplace)["plugins"][0]["source"]
            path = source["path"] if isinstance(source, dict) else source
            self.assertIn(Path(path).as_posix().removeprefix("./"), folders, marketplace)
            self.assertEqual(load(ROOT / marketplace)["name"], "getax", marketplace)


class Versions(unittest.TestCase):
    MANIFESTS = (
        "packaging/claude-code-plugin/.claude-plugin/plugin.json",
        "packaging/codex-plugin/.codex-plugin/plugin.json",
        "gemini-extension.json",
    )

    def test_every_manifest_carries_the_version_of_ax(self) -> None:
        for rel in self.MANIFESTS:
            with self.subTest(manifest=rel):
                self.assertEqual(load(ROOT / rel)["version"], ax_version())

    def test_the_version_script_stamps_every_manifest(self) -> None:
        script = (ROOT / "scripts" / "set-version.py").read_text(encoding="utf-8")
        for rel in self.MANIFESTS:
            self.assertIn(f'"{rel}"', script)

    def test_manifests_are_written_as_the_version_script_writes_them(self) -> None:
        for rel in self.MANIFESTS:
            with self.subTest(manifest=rel):
                text = (ROOT / rel).read_text(encoding="utf-8")
                self.assertEqual(text, json.dumps(json.loads(text), indent=2, ensure_ascii=False) + "\n")


class SetupTexts(unittest.TestCase):
    def test_each_installs_the_release_and_connects_its_own_agent(self) -> None:
        for agent, text in setup_texts().items():
            with self.subTest(agent=agent):
                for command in INSTALLERS:
                    self.assertIn(command, text)
                self.assertIn(f"ax install --yes --target {agent}", text)
                self.assertEqual(re.findall(r"--target (\w+)", text), [agent])
                self.assertIn("ax init --non-interactive", text)
                # It changes the machine, so it asks first.
                self.assertIn("go on when they agree", text)

    def test_the_installers_it_names_are_the_ones_the_site_serves(self) -> None:
        for name in ("install-slim.sh", "install-slim.ps1"):
            self.assertTrue((ROOT / "site" / "public" / name).is_file(), name)


class SelfContained(unittest.TestCase):
    """A store copies the plugin folder alone, and a hook or an MCP entry would
    double what `ax install` writes."""

    def test_plugin_folders_hold_no_hook_no_server_and_no_link(self) -> None:
        for folder in (CLAUDE, CODEX):
            with self.subTest(folder=folder.name):
                self.assertFalse((folder / "hooks").exists())
                self.assertFalse((folder / ".mcp.json").exists())
                for path in folder.rglob("*"):
                    self.assertFalse(path.is_symlink(), path)
                self.assertTrue((folder / "README.md").is_file())

    def test_manifests_declare_no_hook_and_no_server(self) -> None:
        for rel in Versions.MANIFESTS:
            with self.subTest(manifest=rel):
                manifest = load(ROOT / rel)
                self.assertEqual(manifest["name"], "ax")
                for key in ("hooks", "mcpServers", "apps"):
                    self.assertNotIn(key, manifest)


class ClaudeCodePlugin(unittest.TestCase):
    def test_the_skill_is_named_setup_and_says_when_to_use_it(self) -> None:
        meta = front_matter(CLAUDE / "skills" / "setup" / "SKILL.md")
        self.assertEqual(meta["name"], "setup")
        self.assertIn("Claude Code", meta["description"])

    def test_the_icon_is_a_png(self) -> None:
        self.assertEqual((CLAUDE / ".claude-plugin" / "icon.png").read_bytes()[:8], PNG)

    def test_the_marketplace_lists_the_plugin_by_a_path_inside_the_repository(self) -> None:
        market = load(ROOT / ".claude-plugin" / "marketplace.json")
        self.assertTrue(market["owner"]["name"])
        (entry,) = market["plugins"]
        self.assertEqual(entry["name"], load(CLAUDE / ".claude-plugin" / "plugin.json")["name"])
        self.assertEqual((ROOT / entry["source"]).resolve(), CLAUDE)
        self.assertTrue(entry["source"].startswith("./"))


class CodexPlugin(unittest.TestCase):
    def test_the_skill_is_named_setup_and_says_when_to_use_it(self) -> None:
        meta = front_matter(CODEX / "skills" / "setup" / "SKILL.md")
        self.assertEqual(meta["name"], "setup")
        self.assertIn("Codex", meta["description"])

    def test_the_manifest_points_at_files_the_plugin_holds(self) -> None:
        manifest = load(CODEX / ".codex-plugin" / "plugin.json")
        self.assertTrue((CODEX / manifest["skills"] / "setup" / "SKILL.md").is_file())
        interface = manifest["interface"]
        for key in ("composerIcon", "logo"):
            self.assertEqual((CODEX / interface[key]).read_bytes()[:8], PNG)
        self.assertLessEqual(len(interface["displayName"]), 30)
        self.assertLessEqual(len(interface["shortDescription"]), 30)

    def test_the_marketplace_entry_says_how_the_plugin_installs(self) -> None:
        market = load(ROOT / ".agents" / "plugins" / "marketplace.json")
        (entry,) = market["plugins"]
        self.assertEqual(entry["name"], "ax")
        self.assertEqual(entry["source"]["source"], "local")
        self.assertEqual((ROOT / entry["source"]["path"]).resolve(), CODEX)
        policy = entry["policy"]
        self.assertEqual(policy["installation"], "AVAILABLE")
        # When Codex asks the user to sign in: on install or on first use.
        sign_in = policy["authentication"]
        self.assertRegex(sign_in, r"^ON_(INSTALL|USE)$")
        self.assertTrue(entry["category"])


class GeminiExtension(unittest.TestCase):
    def test_the_manifest_names_a_small_context_file_of_its_own(self) -> None:
        manifest = load(ROOT / "gemini-extension.json")
        self.assertRegex(manifest["name"], r"^[a-zA-Z0-9-]+$")
        context = manifest["contextFileName"]
        # Without it Gemini CLI loads the GEMINI.md of this repository into every session.
        self.assertNotEqual(context, "GEMINI.md")
        self.assertFalse(context.startswith("/") or ".." in context.split("/"))
        self.assertLess(len((ROOT / context).read_text(encoding="utf-8")), 600)

    def test_the_setup_command_is_ax_setup(self) -> None:
        command = tomllib.loads((ROOT / "commands" / "ax" / "setup.toml").read_text(encoding="utf-8"))
        self.assertTrue(command["description"])
        self.assertEqual(sorted(p.relative_to(ROOT).as_posix() for p in (ROOT / "commands").rglob("*") if p.is_file()),
                         ["commands/ax/setup.toml"])

    def test_the_repository_root_holds_nothing_else_gemini_would_load(self) -> None:
        # The extension is the repository root, and Gemini CLI loads these folders from it.
        for folder in ("hooks", "skills", "agents", "policies"):
            self.assertFalse((ROOT / folder).exists(), folder)


if __name__ == "__main__":
    unittest.main()
