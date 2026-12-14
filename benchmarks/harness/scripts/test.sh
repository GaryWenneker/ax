#!/bin/sh
# Runs the unit tests against Harbor and against Pier, each in its own virtualenv.
# AX_BENCH_TEST_BIN=<dir with an ax binary> also runs the tests that need ax.
set -eu
cd "$(dirname "$0")/.."
for fw in harbor datacurve-pier; do
  venv=".venv-$fw"
  [ -d "$venv" ] || uv venv -q "$venv" --python 3.13
  uv pip install -q --python "$venv/bin/python" "$fw" pytest pytest-asyncio -e .
  "$venv/bin/python" -m pytest -q
done
