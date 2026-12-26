#!/usr/bin/env python3
"""Serve the files of one folder over HTTP on this machine only.

  python scripts/serve_folder.py <folder> <port>

The winget workflow uses it on a pull request: it packs the Windows programs
with the commit's own packer, serves them here and lets winget install them
from `http://127.0.0.1:<port>/<file>`, because a pull request has no release
of its own to install from.

It listens on 127.0.0.1 and nowhere else, answers GET and HEAD for a file
directly in the folder, and honours a `Range` of one part, which Windows'
Delivery Optimization asks for. It lists no folder and follows no path. Each
request is written to stderr with the program that sent it and the range it
asked for. Standard library only.
"""

from __future__ import annotations

import os
import re
import sys
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import unquote, urlsplit

RANGE = re.compile(r"^bytes=(\d*)-(\d*)$")
CHUNK = 1 << 16


def byte_range(header: str | None, size: int) -> tuple[int, int] | None:
    """The first and last byte a `Range` header asks for, or None when it is not one this serves.

    Raises ValueError for a range that lies outside the file.
    """
    if not header:
        return None
    match = RANGE.match(header.strip())
    if not match or match.groups() == ("", ""):
        return None
    first, last = match.groups()
    if first == "":
        # The last N bytes.
        count = int(last)
        if count == 0:
            raise ValueError(header)
        return max(size - count, 0), size - 1
    start = int(first)
    end = min(int(last), size - 1) if last else size - 1
    if start >= size or start > end:
        raise ValueError(header)
    return start, end


class FolderHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    folder: Path
    quiet = False

    def log_request(self, code: object = "-", size: object = "-") -> None:
        if self.quiet:
            return
        status = code.value if isinstance(code, HTTPStatus) else code
        # A request line that cannot be read is answered before there are headers.
        headers = getattr(self, "headers", None) or {}
        asked = headers.get("Range") or "whole file"
        self.log_message('"%s" %s, %s, by %s', self.requestline, status, asked, headers.get("User-Agent", "-"))

    def do_GET(self) -> None:
        self.answer(body=True)

    def do_HEAD(self) -> None:
        self.answer(body=False)

    def file_asked_for(self) -> Path | None:
        name = unquote(urlsplit(self.path).path).lstrip("/")
        # A file directly in the folder: no path, no parent, no hidden file.
        if not name or name.startswith(".") or "/" in name or "\\" in name or ":" in name:
            return None
        path = self.folder / name
        return path if path.is_file() else None

    def refuse(self, status: HTTPStatus, headers: dict[str, str] | None = None) -> None:
        self.send_response(status)
        for key, value in (headers or {}).items():
            self.send_header(key, value)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def answer(self, body: bool) -> None:
        path = self.file_asked_for()
        if path is None:
            self.refuse(HTTPStatus.NOT_FOUND)
            return
        size = path.stat().st_size
        try:
            part = byte_range(self.headers.get("Range"), size)
        except ValueError:
            self.refuse(HTTPStatus.REQUESTED_RANGE_NOT_SATISFIABLE, {"Content-Range": f"bytes */{size}"})
            return
        start, end = part if part else (0, size - 1)
        self.send_response(HTTPStatus.PARTIAL_CONTENT if part else HTTPStatus.OK)
        self.send_header("Content-Type", "application/octet-stream")
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(end - start + 1))
        if part:
            self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
        self.end_headers()
        if not body:
            return
        with path.open("rb") as handle:
            handle.seek(start)
            left = end - start + 1
            while left > 0:
                data = handle.read(min(CHUNK, left))
                if not data:
                    break
                self.wfile.write(data)
                left -= len(data)


class FolderServer(ThreadingHTTPServer):
    daemon_threads = True
    # On Windows the option behind this lets a second program listen on a port that is
    # in use; there a port that is taken has to be an error.
    allow_reuse_address = os.name != "nt"

    def handle_error(self, request: object, client_address: object) -> None:
        # A program that drops its connection once it has the file is no error.
        if isinstance(sys.exc_info()[1], ConnectionError):
            return
        super().handle_error(request, client_address)


def make_server(folder: Path, port: int, quiet: bool = False) -> FolderServer:
    """A server for `folder` on 127.0.0.1. Port 0 takes a free one (see `server_address`)."""
    handler = type("Handler", (FolderHandler,), {"folder": folder.resolve(), "quiet": quiet})
    return FolderServer(("127.0.0.1", port), handler)


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if len(args) != 2 or not args[1].isdigit():
        print(__doc__, file=sys.stderr)
        return 2
    folder = Path(args[0])
    if not folder.is_dir():
        print(f"not a folder: {folder}", file=sys.stderr)
        return 2
    try:
        server = make_server(folder, int(args[1]))
    except OSError as err:
        print(f"cannot listen on 127.0.0.1:{args[1]}: {err}", file=sys.stderr)
        return 1
    print(f"serving {folder} on http://127.0.0.1:{server.server_address[1]}", file=sys.stderr, flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
