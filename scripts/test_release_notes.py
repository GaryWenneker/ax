#!/usr/bin/env python3
"""Unit tests for scripts/release_notes.py."""

from __future__ import annotations

import unittest

from release_notes import classify, previous_tag, render


class ReleaseNotesTests(unittest.TestCase):
    def test_previous_tag_is_the_highest_lower_version(self) -> None:
        tags = ["v2026.9.0", "v2026.10.0", "v2026.10.1", "v2026.11.0", "models-1", "v2026.2.0"]
        self.assertEqual(previous_tag("v2026.11.0", tags), "v2026.10.1")
        self.assertEqual(previous_tag("v2026.10.0", tags), "v2026.9.0")
        self.assertIsNone(previous_tag("v2026.1.0", tags))

    def test_release_chores_are_left_out(self) -> None:
        for subject in (
            "Version 2026.11.0",
            "Move the deployment templates to v2026.10.1",
            "Point the release pointer at v2026.10.1 after all assets published.",
            "Merge pull request #12 from x/y",
            "chore: bump deps",
            "Remote tool list test: ax_project_memory is read with the context grant",
        ):
            self.assertIsNone(classify(subject), subject)

    def test_sections(self) -> None:
        self.assertEqual(classify("Docs: the call log")[0], "Documentation")
        self.assertEqual(classify("Docs: the call log")[1], "The call log")
        self.assertEqual(classify("fix: crash on empty index")[0], "Fixes")
        self.assertEqual(classify("A held index lock no longer blocks sync")[0], "Fixes")
        self.assertEqual(classify("feat: history search"), ("New and changed", "History search"))
        self.assertEqual(classify("ax model CLI and MCP tool")[1], "ax model CLI and MCP tool")

    def test_render(self) -> None:
        text = render(
            "v2026.11.0",
            "v2026.10.1",
            ["Version 2026.11.0", "History search", "History search", "Docs: guide", "fix: lock"],
            "GaryWenneker/ax",
        )
        self.assertTrue(text.startswith("## ax 2026.11.0\n"))
        self.assertEqual(text.count("- History search"), 1)
        self.assertIn("### Fixes\n\n- Lock", text)
        self.assertIn("### Documentation\n\n- Guide", text)
        self.assertIn("compare/v2026.10.1...v2026.11.0", text)

    def test_render_without_user_facing_changes(self) -> None:
        text = render("v2026.11.1", "v2026.11.0", ["Version 2026.11.1"], "GaryWenneker/ax")
        self.assertIn("Maintenance release", text)


if __name__ == "__main__":
    unittest.main()
