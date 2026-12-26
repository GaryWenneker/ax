#!/usr/bin/env python3
"""Unit tests for scripts/serve_folder.py."""

from __future__ import annotations

import contextlib
import io
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from pathlib import Path

from serve_folder import byte_range, main, make_server

SCRIPT = Path(__file__).resolve().parent / "serve_folder.py"

BODY = bytes(range(256)) * 300  # 76,800 bytes: more than one chunk


class ByteRange(unittest.TestCase):
    def test_ranges_of_one_part(self) -> None:
        self.assertIsNone(byte_range(None, 100))
        self.assertIsNone(byte_range("", 100))
        self.assertEqual(byte_range("bytes=0-", 100), (0, 99))
        self.assertEqual(byte_range("bytes=10-19", 100), (10, 19))
        self.assertEqual(byte_range("bytes=90-500", 100), (90, 99))
        self.assertEqual(byte_range("bytes=-10", 100), (90, 99))
        self.assertEqual(byte_range("bytes=-500", 100), (0, 99))

    def test_a_header_this_does_not_serve_gets_the_whole_file(self) -> None:
        for header in ("bytes=0-1,5-6", "lines=1-2", "bytes=-", "bytes=a-b"):
            with self.subTest(header=header):
                self.assertIsNone(byte_range(header, 100))

    def test_a_range_outside_the_file_is_an_error(self) -> None:
        for header in ("bytes=100-", "bytes=200-300", "bytes=20-10", "bytes=-0"):
            with self.subTest(header=header), self.assertRaises(ValueError):
                byte_range(header, 100)


class Serving(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        root = Path(self.tmp.name)
        self.folder = root / "served"
        (self.folder / "inner").mkdir(parents=True)
        (self.folder / "ax-slim-win32-x64.zip").write_bytes(BODY)
        (self.folder / "inner" / "deep.txt").write_bytes(b"deep")
        (self.folder / ".hidden").write_bytes(b"hidden")
        (root / "outside.txt").write_bytes(b"outside")
        self.server = make_server(self.folder, 0, quiet=True)
        self.addCleanup(self.server.server_close)
        thread = threading.Thread(target=self.server.serve_forever, kwargs={"poll_interval": 0.02}, daemon=True)
        thread.start()
        self.addCleanup(thread.join, 5)
        self.addCleanup(self.server.shutdown)
        self.base = f"http://127.0.0.1:{self.server.server_address[1]}"

    def fetch(self, path: str, method: str = "GET", headers: dict[str, str] | None = None):
        request = urllib.request.Request(self.base + path, method=method, headers=headers or {})
        try:
            with urllib.request.urlopen(request, timeout=10) as response:
                return response.status, dict(response.headers), response.read()
        except urllib.error.HTTPError as err:
            return err.code, dict(err.headers), err.read()

    def test_it_listens_on_this_machine_only(self) -> None:
        self.assertEqual(self.server.server_address[0], "127.0.0.1")

    def test_a_file_is_served_whole(self) -> None:
        status, headers, body = self.fetch("/ax-slim-win32-x64.zip")
        self.assertEqual(status, 200)
        self.assertEqual(body, BODY)
        self.assertEqual(headers["Content-Length"], str(len(BODY)))
        self.assertEqual(headers["Accept-Ranges"], "bytes")

    def test_head_gives_the_size_and_no_body(self) -> None:
        status, headers, body = self.fetch("/ax-slim-win32-x64.zip", method="HEAD")
        self.assertEqual((status, body), (200, b""))
        self.assertEqual(headers["Content-Length"], str(len(BODY)))

    def test_a_range_is_served_as_that_part(self) -> None:
        status, headers, body = self.fetch("/ax-slim-win32-x64.zip", headers={"Range": "bytes=70000-70999"})
        self.assertEqual(status, 206)
        self.assertEqual(body, BODY[70000:71000])
        self.assertEqual(headers["Content-Range"], f"bytes 70000-70999/{len(BODY)}")
        status, headers, body = self.fetch("/ax-slim-win32-x64.zip", headers={"Range": "bytes=-5"})
        self.assertEqual((status, body), (206, BODY[-5:]))

    def test_a_range_outside_the_file_is_refused(self) -> None:
        status, headers, _ = self.fetch("/ax-slim-win32-x64.zip", headers={"Range": f"bytes={len(BODY)}-"})
        self.assertEqual(status, 416)
        self.assertEqual(headers["Content-Range"], f"bytes */{len(BODY)}")

    def test_nothing_but_a_file_directly_in_the_folder_is_served(self) -> None:
        for path in (
            "/",
            "/missing.zip",
            "/inner",
            "/inner/deep.txt",
            "/.hidden",
            "/../outside.txt",
            "/%2e%2e/outside.txt",
            "/..%2foutside.txt",
            "/..%5coutside.txt",
            "/inner%2fdeep.txt",
        ):
            with self.subTest(path=path):
                status, _, body = self.fetch(path)
                self.assertEqual((status, body), (404, b""))


class Logging(unittest.TestCase):
    def test_a_request_is_logged_with_its_sender_and_range(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "file.zip").write_bytes(BODY)
            server = make_server(Path(tmp), 0)
            thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02}, daemon=True)
            thread.start()
            err = io.StringIO()
            try:
                with contextlib.redirect_stderr(err):
                    request = urllib.request.Request(
                        f"http://127.0.0.1:{server.server_address[1]}/file.zip",
                        headers={"Range": "bytes=0-9", "User-Agent": "a-test"},
                    )
                    with urllib.request.urlopen(request, timeout=10) as response:
                        self.assertEqual(response.read(), BODY[:10])
            finally:
                server.shutdown()
                thread.join(5)
                server.server_close()
            self.assertIn('"GET /file.zip HTTP/1.1" 206, bytes=0-9, by a-test', err.getvalue())


    def test_a_request_that_cannot_be_read_is_refused_and_the_next_one_served(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "file.zip").write_bytes(BODY)
            server = make_server(Path(tmp), 0)
            thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02}, daemon=True)
            thread.start()
            err = io.StringIO()
            try:
                with contextlib.redirect_stderr(err):
                    with socket.create_connection(server.server_address, timeout=10) as raw:
                        raw.sendall(b"NOT A REQUEST LINE AT ALL\r\n\r\n")
                        answer = b""
                        # Until the server closes: what it sends first depends on the Python version.
                        while chunk := raw.recv(4096):
                            answer += chunk
                    self.assertIn(b"400", answer)
                    with urllib.request.urlopen(f"http://127.0.0.1:{server.server_address[1]}/file.zip", timeout=10) as response:
                        self.assertEqual(response.read(), BODY)
            finally:
                server.shutdown()
                thread.join(5)
                server.server_close()
            self.assertNotIn("Traceback", err.getvalue())
            self.assertIn(" 400, whole file, by -", err.getvalue())


    def test_a_connection_dropped_after_the_file_leaves_no_traceback(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "file.zip").write_bytes(b"small")
            server = make_server(Path(tmp), 0)
            thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02}, daemon=True)
            thread.start()
            err = io.StringIO()
            try:
                with contextlib.redirect_stderr(err):
                    raw = socket.create_connection(server.server_address, timeout=10)
                    raw.sendall(b"GET /file.zip HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                    answer = b""
                    while not answer.endswith(b"small"):
                        answer += raw.recv(4096)
                    # Reset the connection instead of closing it, as winget's downloader does
                    # while the server waits for a next request on it.
                    raw.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
                    raw.close()
                    # The next request is served, by which time the reset has been handled.
                    for _ in range(3):
                        with urllib.request.urlopen(f"http://127.0.0.1:{server.server_address[1]}/file.zip", timeout=10) as response:
                            self.assertEqual(response.read(), b"small")
            finally:
                server.shutdown()
                thread.join(5)
                server.server_close()
            self.assertNotIn("Traceback", err.getvalue())
            self.assertNotIn("Exception occurred", err.getvalue())


class CommandLine(unittest.TestCase):
    def run_main(self, *args: str) -> tuple[int, str]:
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            code = main(list(args))
        return code, err.getvalue()

    def test_wrong_use_ends_with_two(self) -> None:
        self.assertEqual(self.run_main()[0], 2)
        self.assertEqual(self.run_main("folder", "port")[0], 2)
        self.assertEqual(self.run_main("no-such-folder", "8765")[0], 2)

    def test_a_port_in_use_ends_with_one(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            server = make_server(Path(tmp), 0)
            try:
                # In a process with a time limit: a server that did start would never return.
                done = subprocess.run(
                    [sys.executable, str(SCRIPT), tmp, str(server.server_address[1])],
                    capture_output=True, text=True, timeout=30, check=False,
                )
            finally:
                server.server_close()
            self.assertEqual(done.returncode, 1, done.stderr)
            self.assertIn("cannot listen", done.stderr)


if __name__ == "__main__":
    unittest.main()
