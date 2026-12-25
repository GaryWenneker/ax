#!/usr/bin/env python3
"""Choose CI work from changed paths, keeping web UI assets out of Rust builds."""
import os
from pathlib import PurePosixPath
import subprocess


CI_CONFIG = {'.github/workflows/ci.yml', 'scripts/ci-changes.py', 'scripts/test_ci_changes.py'}


def classify(paths):
    backend = any(
        (p.startswith('crates/') and not p.startswith('crates/ax-web/web-ui/'))
        or p.endswith('.rs')
        or PurePosixPath(p).name in {'Cargo.toml', 'Cargo.lock', 'rust-toolchain', 'rust-toolchain.toml'}
        or p.startswith('.cargo/')
        or p.startswith('database/')
        or p == 'scripts/check-home-dir.sh'
        # How the Rust tests run: a change here must run them.
        or p in {'.github/workflows/ci.yml', '.config/nextest.toml'}
        for p in paths
    )
    frontend = backend or any(
        p.startswith('crates/ax-web/web-ui/')
        or p in CI_CONFIG
        for p in paths
    )
    # The installer tests use a stand-in binary, so they follow the installers, the
    # release packaging and the copies the site serves, not the Rust code.
    installers = any(
        (('/' not in p) and p.startswith('install') and p.endswith(('.sh', '.ps1')))
        or p.startswith('site/public/install')
        or p.startswith('scripts/test-install')
        or p in {'scripts/package-slim-release.sh', 'scripts/package-admin-release.sh', 'scripts/zip_folder.py'}
        or p in CI_CONFIG
        for p in paths
    )
    return {'backend': backend, 'frontend': frontend, 'installers': installers}


def choose_base(head, verified, is_ancestor):
    """The newest commit that already passed CI and that HEAD builds on, or None.

    Comparing against it (not just the previous commit) keeps a website-only commit on
    top of an untested code commit from passing as tested: the release trusts a green CI
    run on its commit. `verified` lists commits with a successful CI run, newest first.
    """
    for sha in verified:
        if sha and sha != head and is_ancestor(sha, head):
            return sha
    return None


def _verified_commits():
    """Commits with a successful CI run, newest first; empty when gh cannot tell."""
    try:
        out = subprocess.check_output(
            ['gh', 'run', 'list', '--workflow', 'ci.yml', '--status', 'success',
             '--limit', '100', '--json', 'headSha', '--jq', '.[].headSha'],
            text=True, stderr=subprocess.DEVNULL)
    except (OSError, subprocess.CalledProcessError):
        return []
    return [line.strip() for line in out.splitlines() if line.strip()]


def _is_ancestor(sha, head):
    return subprocess.run(['git', 'merge-base', '--is-ancestor', sha, head],
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0


def main():
    base = os.environ.get('CI_BASE_SHA', '')
    head = os.environ.get('CI_HEAD_SHA', 'HEAD')
    if not base or set(base) == {'0'}:
        # Started by hand: compare against the newest commit that already passed CI.
        head = subprocess.check_output(['git', 'rev-parse', head], text=True).strip()
        base = choose_base(head, _verified_commits(), _is_ancestor) or ''
        print(f'base: {base or "none (everything runs)"}')
    if not base:
        flags = {'backend': True, 'frontend': True, 'installers': True}
    else:
        paths = subprocess.check_output(['git', 'diff', '--name-only', base, head], text=True).splitlines()
        flags = classify(paths)
    output = '\n'.join(f'{key}={str(value).lower()}' for key, value in flags.items()) + '\n'
    print(output, end='')
    if os.environ.get('GITHUB_OUTPUT'):
        with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as stream:
            stream.write(output)


if __name__ == '__main__':
    main()
