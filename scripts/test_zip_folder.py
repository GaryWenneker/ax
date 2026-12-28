#!/usr/bin/env python3
"""Unit tests for scripts/zip_folder.py."""

from __future__ import annotations

import contextlib
import io
import os
import tempfile
import unittest
import zipfile
from pathlib import Path

from zip_folder import check_zip, entry_problem, extract_zip, main, raw_names, zip_folder


def backslash_zip(path: Path, folder: str = "ax-slim-win32-x64", file: str = "ax.exe") -> None:
    """A zip as Windows PowerShell's Compress-Archive writes it: `folder\\file`.

    Written with a forward slash and then changed in place, because zipfile
    itself replaces a backslash on a Windows host. The name keeps its length,
    so every offset in the file still holds.
    """
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr(f"{folder}/{file}", "program")
    good, bad = f"{folder}/{file}".encode(), f"{folder}\\{file}".encode()
    data = path.read_bytes()
    # Once in the header before the data and once in the directory at the end.
    assert data.count(good) == 2, data.count(good)
    path.write_bytes(data.replace(good, bad))


class Packing(unittest.TestCase):
    def test_every_file_is_named_with_forward_slashes_under_the_folder_name(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / "ax-slim-win32-x64"
            (stage / "docs").mkdir(parents=True)
            (stage / "ax.exe").write_bytes(b"MZ program")
            (stage / "docs" / "LICENSE").write_text("MIT\n", encoding="utf-8")
            out = Path(tmp) / "ax-slim-win32-x64.zip"
            names = zip_folder(stage, out)
            self.assertEqual(names, ["ax-slim-win32-x64/ax.exe", "ax-slim-win32-x64/docs/LICENSE"])
            # No entry for a directory, and the names as the file stores them.
            self.assertEqual(raw_names(out), names)
            self.assertEqual(check_zip(out), [])
            with zipfile.ZipFile(out) as z:
                self.assertEqual(z.read("ax-slim-win32-x64/ax.exe"), b"MZ program")
                self.assertEqual({info.compress_type for info in z.infolist()}, {zipfile.ZIP_DEFLATED})
            self.assertEqual(sorted(p.name for p in Path(tmp).iterdir()), ["ax-slim-win32-x64", "ax-slim-win32-x64.zip"])

    def test_it_replaces_an_older_archive(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / "ax-admin-win32-arm64"
            stage.mkdir()
            (stage / "ax-admin.exe").write_bytes(b"new")
            out = Path(tmp) / "ax-admin-win32-arm64.zip"
            backslash_zip(out, "ax-admin-win32-arm64", "ax-admin.exe")
            zip_folder(stage, out)
            self.assertEqual(raw_names(out), ["ax-admin-win32-arm64/ax-admin.exe"])

    def test_an_empty_folder_is_refused_and_leaves_no_file(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / "empty"
            stage.mkdir()
            with self.assertRaises(ValueError):
                zip_folder(stage, Path(tmp) / "empty.zip")
            self.assertEqual([p.name for p in Path(tmp).iterdir()], ["empty"])

    @unittest.skipUnless(os.sep == "/", "a file name holds a backslash only where it is no separator")
    def test_a_file_named_with_a_backslash_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / "stage"
            stage.mkdir()
            (stage / "a\\b.exe").write_bytes(b"x")
            with self.assertRaises(ValueError) as caught:
                zip_folder(stage, Path(tmp) / "stage.zip")
            self.assertIn("backslash", str(caught.exception))
            self.assertFalse((Path(tmp) / "stage.zip").exists())
            self.assertFalse((Path(tmp) / "stage.zip.part").exists())


class Checking(unittest.TestCase):
    def test_a_backslash_entry_is_named_on_every_host(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "ax-slim-win32-x64.zip"
            backslash_zip(archive)
            self.assertEqual(raw_names(archive), ["ax-slim-win32-x64\\ax.exe"])
            (problem,) = check_zip(archive)
            self.assertIn("ax-slim-win32-x64.zip", problem)
            self.assertIn("backslash", problem)
            # The archive is still one a tolerant reader opens.
            with zipfile.ZipFile(archive) as z:
                self.assertEqual(z.read(z.infolist()[0]), b"program")

    def test_names_a_strict_reader_refuses(self) -> None:
        for name in ("a\\b.exe", "/etc/ax", "C:/ax/ax.exe", "a/../b", "a/b\x07.exe", "a/" + "n" * 256, "d/" * 2100 + "f"):
            with self.subTest(name=name[:20]):
                self.assertIsNotNone(entry_problem(name))
        for name in ("ax-slim-win32-x64/ax.exe", "a/b/c.txt", "a b/c..d", "a/" + "n" * 255):
            with self.subTest(name=name[:20]):
                self.assertIsNone(entry_problem(name))

    def test_an_archive_without_an_entry_is_named(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "nothing.zip"
            zipfile.ZipFile(archive, "w").close()
            self.assertEqual(check_zip(archive), ["nothing.zip: holds no entry"])


class Extracting(unittest.TestCase):
    def test_a_backslash_entry_unpacks_as_a_path(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "ax-slim-win32-x64.zip"
            backslash_zip(archive)
            names = extract_zip(archive, Path(tmp) / "out")
            self.assertEqual(names, ["ax-slim-win32-x64/ax.exe"])
            self.assertEqual((Path(tmp) / "out" / "ax-slim-win32-x64" / "ax.exe").read_bytes(), b"program")
            self.assertEqual([p.name for p in (Path(tmp) / "out").iterdir()], ["ax-slim-win32-x64"])

    def test_what_was_packed_unpacks_the_same(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / "bundle"
            (stage / "docs").mkdir(parents=True)
            (stage / "ax.exe").write_bytes(b"MZ program")
            (stage / "docs" / "LICENSE").write_text("MIT\n", encoding="utf-8")
            zip_folder(stage, Path(tmp) / "bundle.zip")
            names = extract_zip(Path(tmp) / "bundle.zip", Path(tmp) / "out")
            self.assertEqual(names, ["bundle/ax.exe", "bundle/docs/LICENSE"])
            self.assertEqual((Path(tmp) / "out" / "bundle" / "ax.exe").read_bytes(), b"MZ program")

    def test_an_entry_that_would_leave_the_folder_is_refused(self) -> None:
        for name in ("../escaped.txt", "a/../../escaped.txt", "/abs/escaped.txt", "..\\escaped.txt"):
            with self.subTest(name=name), tempfile.TemporaryDirectory() as tmp:
                archive = Path(tmp) / "bad.zip"
                stand_in = b"p" * 40
                with zipfile.ZipFile(archive, "w") as z:
                    z.writestr(zipfile.ZipInfo(stand_in.decode()), "x")
                # Write the name as bytes of the same length: zipfile cleans a name it is given.
                data = archive.read_bytes()
                self.assertEqual(data.count(stand_in), 2)
                padded = name.encode().ljust(len(stand_in), b"_")
                self.assertEqual(len(padded), len(stand_in), name)
                archive.write_bytes(data.replace(stand_in, padded))
                self.assertEqual(raw_names(archive), [padded.decode()])
                out = Path(tmp) / "inner" / "out"
                with self.assertRaises(ValueError):
                    extract_zip(archive, out)
                self.assertEqual(sorted(p.name for p in Path(tmp).rglob("*escaped*")), [])

    def test_an_archive_without_a_file_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "nothing.zip"
            zipfile.ZipFile(archive, "w").close()
            with self.assertRaises(ValueError):
                extract_zip(archive, Path(tmp) / "out")


class CommandLine(unittest.TestCase):
    def run_main(self, *args: str) -> tuple[int, str]:
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            code = main(list(args))
        return code, err.getvalue()

    def test_pack_then_check(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / "ax-slim-win32-x64"
            stage.mkdir()
            (stage / "ax.exe").write_bytes(b"MZ")
            out = Path(tmp) / "ax-slim-win32-x64.zip"
            self.assertEqual(self.run_main(str(stage), str(out)), (0, ""))
            self.assertEqual(self.run_main("--check", str(out)), (0, ""))

    def test_check_ends_with_one_and_names_each_bad_archive(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            good, bad = Path(tmp) / "good.zip", Path(tmp) / "bad.zip"
            with zipfile.ZipFile(good, "w") as z:
                z.writestr("folder/file", "x")
            backslash_zip(bad)
            code, err = self.run_main("--check", str(good), str(bad))
            self.assertEqual(code, 1)
            self.assertIn("bad.zip", err)
            self.assertNotIn("good.zip", err)

    def test_extract_then_pack_again(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            old = Path(tmp) / "ax-slim-win32-x64.zip"
            backslash_zip(old)
            self.assertEqual(self.run_main("--extract", str(old), str(Path(tmp) / "out")), (0, ""))
            new = Path(tmp) / "new.zip"
            self.assertEqual(self.run_main(str(Path(tmp) / "out" / "ax-slim-win32-x64"), str(new)), (0, ""))
            self.assertEqual(raw_names(new), ["ax-slim-win32-x64/ax.exe"])

    def test_extract_of_something_that_is_no_zip_ends_with_one(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "not.zip").write_bytes(b"not a zip")
            code, err = self.run_main("--extract", str(Path(tmp) / "not.zip"), str(Path(tmp) / "out"))
            self.assertEqual(code, 1)
            self.assertIn("zip_folder:", err)

    def test_wrong_use_ends_with_two(self) -> None:
        self.assertEqual(self.run_main()[0], 2)
        self.assertEqual(self.run_main("--check")[0], 2)
        self.assertEqual(self.run_main("--extract", "only-one")[0], 2)
        self.assertEqual(self.run_main("no-such-folder", "out.zip")[0], 2)


if __name__ == "__main__":
    unittest.main()
