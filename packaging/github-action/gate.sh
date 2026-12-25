#!/usr/bin/env bash
# The ax quality gate as one step of a GitHub Actions job. `action.yml` in the
# root of the repository runs this script.
#
# It installs ax (unless AX_GATE_BIN names one), indexes the checkout, runs
# `ax ship --ci` against the base branch, and writes the step outputs and the
# job summary. What `ax init` adds to the checkout is removed again. With
# AX_GATE_AFFECTED_COMMAND it then runs that command on the affected test files.
#
# The bash that macOS ships (3.2) has to be able to run this file.
#
# Read from the environment, as `action.yml` sets them:
#   AX_GATE_BASE            input `base`: branch or commit to compare with
#   AX_GATE_PR_BASE         the base branch of the pull request, when there is one
#   AX_GATE_DEFAULT_BRANCH  the default branch of the repository
#   AX_GATE_VERSION         input `version`: the ax release to install
#   AX_GATE_VERIFY          input `verify`: auto, require or off
#   AX_GATE_CLEANUP         input `cleanup`: true or false
#   AX_GATE_AFFECTED_COMMAND  input `affected-command`: gets the affected test files as arguments
#   AX_GATE_BIN             input `ax-bin`: an ax program to use as it is
#   AX_GATE_INSTALLER       the installer script (install-slim.sh of this repository)
#   AX_GATE_GITHUB_TOKEN    input `github-token`, handed to the installer and to nothing else
set -euo pipefail

# The last release whose gate selects no tests in a project that is one git
# repository. A release this action installs has to be newer.
LAST_RELEASE_WITHOUT_THE_FIX="2026.13.14"

fail() {
    printf '::error title=ax quality gate::%s\n' "$1" >&2
    exit 2
}

note() {
    printf '%s\n' "$*" >&2
}

set_output() {
    if [ -n "${GITHUB_OUTPUT:-}" ]; then
        printf '%s=%s\n' "$1" "$2" >>"$GITHUB_OUTPUT"
    fi
}

# set_output_from_file NAME FILE: an output of several lines.
set_output_from_file() {
    if [ -n "${GITHUB_OUTPUT:-}" ]; then
        local delimiter="ax_gate_${$}_${RANDOM}${RANDOM}"
        {
            printf '%s<<%s\n' "$1" "$delimiter"
            cat "$2"
            printf '%s\n' "$delimiter"
        } >>"$GITHUB_OUTPUT"
    fi
}

# is_newer A B: release A (YEAR.BUILD.PATCH) is newer than release B.
is_newer() {
    local a b i
    local old_ifs="$IFS"
    IFS=.
    # shellcheck disable=SC2206
    a=($1)
    # shellcheck disable=SC2206
    b=($2)
    IFS="$old_ifs"
    for i in 0 1 2; do
        if [ "$((10#${a[$i]:-0}))" -gt "$((10#${b[$i]:-0}))" ]; then
            return 0
        fi
        if [ "$((10#${a[$i]:-0}))" -lt "$((10#${b[$i]:-0}))" ]; then
            return 1
        fi
    done
    return 1
}

has_commit() {
    git rev-parse -q --verify "$1^{commit}" >/dev/null 2>&1
}

# Every file git does not track, ignored ones included, one per line.
untracked_files() {
    git -c core.quotePath=false ls-files --others "$@" | LC_ALL=C sort
}

# Folders git does not track, each at the highest level it does not, empty
# ones included.
untracked_folders() {
    git -c core.quotePath=false ls-files --others --directory | sed -n '/\/$/p' | LC_ALL=C sort
}

# Tracked files whose content differs from the index, one per line.
changed_tracked_files() {
    git -c core.quotePath=false diff --name-only | LC_ALL=C sort
}

# A path this script may delete or restore: inside the checkout, written
# plainly. Git quotes a name with unusual characters; ax writes no such file.
is_plain_path() {
    case "$1" in
    '' | /* | '"'* | .. | ../* | */../* | */..) return 1 ;;
    esac
    return 0
}

remove_added() {
    local path dir
    while IFS= read -r path; do
        is_plain_path "$path" || continue
        rm -f -- "$path" 2>/dev/null || true
        dir=$(dirname -- "$path")
        while [ "$dir" != "." ] && [ "$dir" != "/" ] && rmdir -- "$dir" 2>/dev/null; do
            dir=$(dirname -- "$dir")
        done
    done
}

# set_gate_base REF: make the gate compare with REF. The gate reads the branch
# to compare with from `.ax/ship.toml`, where a table names one per repository
# folder. A project that names its own keeps it; the report is checked below.
set_gate_base() {
    local folder
    if [ -f .ax/ship.toml ] && grep -q '^[[:space:]]*\[ship\.target_branches\]' .ax/ship.toml; then
        note "This project's .ax/ship.toml names its own base branches; they are left as they are."
        return 0
    fi
    if [ "$initialized_here" != true ]; then
        # The settings of a project that was initialized before this step
        # are put back when the step ends.
        if [ -f .ax/ship.toml ]; then
            cp -p .ax/ship.toml "$work/ship.toml.before"
            ship_toml=changed
        else
            ship_toml=created
        fi
    fi
    folder=$(basename -- "$(pwd -P)" | sed 's/\\/\\\\/g; s/"/\\"/g')
    printf '\n# Added by the ax GitHub Action: the commit range this run gates.\n[ship.target_branches]\n"%s" = "%s"\n' \
        "$folder" "$1" >>.ax/ship.toml
}

# Put the checkout back as it was before this step: the settings of a project
# that was already initialized, and for one this step initialized, delete what
# `ax init` added and what ax wrote into `.ax` since, and restore the tracked
# files it changed.
restore_checkout() {
    local path
    case "$ship_toml" in
    changed) cp -p "$work/ship.toml.before" .ax/ship.toml ;;
    created) rm -f .ax/ship.toml ;;
    esac
    ship_toml=""
    [ "$initialized_here" = true ] && [ "$cleanup" = true ] || return 0
    initialized_here=false
    remove_added <"$work/added-by-init.txt"
    if [ -d .ax ]; then
        untracked_files -- .ax | LC_ALL=C comm -13 "$work/untracked-before.txt" - | remove_added
    fi
    # `ax init` also makes folders it puts nothing in.
    while IFS= read -r path; do
        is_plain_path "$path" || continue
        if [ -d "$path" ]; then
            find "$path" -depth -type d -empty -exec rmdir {} \; 2>/dev/null || true
        fi
    done <"$work/folders-added-by-init.txt"
    while IFS= read -r path; do
        is_plain_path "$path" || continue
        if [ -f "$work/changed-before/$path" ]; then
            cp -p -- "$work/changed-before/$path" "$path"
        else
            git checkout -q -- "$path" 2>/dev/null || true
        fi
    done <"$work/changed-by-init.txt"
}

case "${RUNNER_OS:-$(uname -s)}" in
Linux | macOS | Darwin) ;;
*) fail "This action runs on Linux and macOS runners. On Windows, install ax with install-slim.ps1 and run 'ax ship --ci' in a step of your own." ;;
esac

command -v git >/dev/null 2>&1 || fail "git is not on PATH."
[ "$(git rev-parse --is-inside-work-tree 2>/dev/null)" = "true" ] ||
    fail "This folder is not a git checkout. Check the repository out before this step."
[ -z "$(git rev-parse --show-prefix)" ] ||
    fail "The gate runs in the root of a repository; this folder is inside one. Point the input 'path' at the root."

# The token is for the installer alone. The gate runs the project's tests,
# which is code of the pull request: they do not inherit it.
installer_token="${AX_GATE_GITHUB_TOKEN:-}"
unset AX_GATE_GITHUB_TOKEN

work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/ax-gate.XXXXXX")
initialized_here=false
ship_toml=""
cleanup="${AX_GATE_CLEANUP:-true}"
trap restore_checkout EXIT

# The branch to compare with: the input, else the pull request's base branch,
# else the default branch of the repository.
base="${AX_GATE_BASE:-}"
[ -n "$base" ] || base="${AX_GATE_PR_BASE:-}"
[ -n "$base" ] || base="${AX_GATE_DEFAULT_BRANCH:-}"
[ -n "$base" ] || fail "No base branch to compare with. Set the input 'base'."
case "$base" in
-* | *[!A-Za-z0-9._/-]*) fail "The input 'base' may hold letters, digits, '.', '_', '/' and '-' only, and may not start with '-'." ;;
esac

if [ -n "${AX_GATE_BIN:-}" ]; then
    # A relative path is read from the workspace, whatever folder is gated.
    case "$AX_GATE_BIN" in
    /*) ax="$AX_GATE_BIN" ;;
    *) ax="${GITHUB_WORKSPACE:-$PWD}/$AX_GATE_BIN" ;;
    esac
    [ -x "$ax" ] || fail "The input 'ax-bin' does not name a program this runner can start."
else
    installer="${AX_GATE_INSTALLER:-$(dirname -- "$0")/../../install-slim.sh}"
    [ -f "$installer" ] || fail "The ax installer is missing from the action's files."
    version="${AX_GATE_VERSION:-}"
    case "$version" in
    '' | latest) version="" ;;
    *[!A-Za-z0-9._-]*) fail "The input 'version' names a release such as v2026.14.0." ;;
    v*) ;;
    *) version="v$version" ;;
    esac
    mkdir -p "$work/bin" "$work/installer-home"
    # A home of its own: the installer then finds no ax of the runner's to
    # replace and writes nothing outside this step's folder.
    HOME="$work/installer-home" AX_VERSION="$version" AX_VERIFY="${AX_GATE_VERIFY:-auto}" \
        GH_TOKEN="$installer_token" GITHUB_TOKEN="$installer_token" \
        sh "$installer" --bin-dir "$work/bin" >&2 ||
        fail "ax could not be installed. The installer's own message is above."
    ax="$work/bin/ax"
    [ -x "$ax" ] || fail "The installer finished without an ax program."
    if [ -n "${GITHUB_PATH:-}" ]; then
        printf '%s\n' "$work/bin" >>"$GITHUB_PATH"
    fi
fi

# ax keeps its own files in this step's folder, asks nobody anything, and
# sends nothing.
export AX_HOME_DIR="$work/ax-home"
export AX_NO_UPDATE_CHECK=1 AX_NO_WATCHDOG=1 AX_NO_IDE_PANEL=1 AX_TELEMETRY=0 NO_COLOR=1
mkdir -p "$AX_HOME_DIR"

ax_version=$("$ax" version 2>/dev/null | sed -n '1s/^ax \([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\).*/\1/p') || true
[ -n "$ax_version" ] || fail "The ax program did not run on this runner: 'ax version' named no version."
# Reported before the check below, so a job can tell which release was refused.
set_output ax-version "$ax_version"
if [ -z "${AX_GATE_BIN:-}" ] && ! is_newer "$ax_version" "$LAST_RELEASE_WITHOUT_THE_FIX"; then
    fail "ax $ax_version selects no tests in a project that is one git repository, so its gate would pass without running any. Use a release newer than $LAST_RELEASE_WITHOUT_THE_FIX."
fi

# The base has to be in this checkout, with the history it shares with HEAD.
compare=""
if git remote get-url origin >/dev/null 2>&1; then
    deepen=""
    if [ "$(git rev-parse --is-shallow-repository 2>/dev/null)" = "true" ]; then
        deepen="--unshallow"
    fi
    # shellcheck disable=SC2086
    if git fetch --quiet --no-tags $deepen origin "+refs/heads/$base:refs/remotes/origin/$base" 2>"$work/fetch.err"; then
        compare="origin/$base"
    fi
fi
if [ -z "$compare" ]; then
    if has_commit "$base"; then
        compare="$base"
    else
        [ -s "$work/fetch.err" ] && cat "$work/fetch.err" >&2
        fail "The base '$base' is not a branch of origin and not a commit in this checkout. A commit or a tag needs a checkout with fetch-depth: 0."
    fi
fi
git merge-base "$compare" HEAD >/dev/null 2>&1 ||
    fail "'$compare' and the checked-out commit share no history in this checkout. Check out with fetch-depth: 0."
base_commit=$(git rev-parse "$compare^{commit}")
set_output base "$compare"

if [ -f .ax/ax.db ]; then
    note "This checkout already holds an ax index; indexing it in full."
    "$ax" index --force --quiet >&2 || fail "'ax index --force' failed. Its message is above."
    set_gate_base "$compare"
else
    untracked_files >"$work/untracked-before.txt"
    untracked_folders >"$work/folders-before.txt"
    changed_tracked_files >"$work/changed-before.txt"
    mkdir -p "$work/changed-before"
    while IFS= read -r path; do
        is_plain_path "$path" || continue
        if [ -f "$path" ]; then
            mkdir -p "$work/changed-before/$(dirname -- "$path")"
            cp -p -- "$path" "$work/changed-before/$path"
        fi
    done <"$work/changed-before.txt"
    : >"$work/added-by-init.txt"
    : >"$work/folders-added-by-init.txt"
    : >"$work/changed-by-init.txt"
    initialized_here=true

    if ! "$ax" init . --non-interactive --no-hooks --mode cli >"$work/init.log" 2>&1; then
        cat "$work/init.log" >&2
        fail "'ax init' failed. Its output is above."
    fi
    set_gate_base "$compare"

    untracked_files | LC_ALL=C comm -13 "$work/untracked-before.txt" - >"$work/added-by-init.txt"
    untracked_folders | LC_ALL=C comm -13 "$work/folders-before.txt" - >"$work/folders-added-by-init.txt"
    changed_tracked_files >"$work/changed-after.txt"
    # A file that was already changed counts only when init changed it again.
    while IFS= read -r path; do
        if [ -f "$work/changed-before/$path" ] && cmp -s -- "$work/changed-before/$path" "$path"; then
            continue
        fi
        printf '%s\n' "$path"
    done <"$work/changed-after.txt" >"$work/changed-by-init.txt"
fi

report="$work/report.json"
set +e
"$ax" ship --ci >"$report"
gate_code=$?
set -e

# A gate that finds no base passes without comparing anything. The report has
# to name the commit this run asked for.
compared_with=$(sed -n '/"base_oid"/{
s/^ *"base_oid": *"\([0-9a-f]*\)".*$/\1/p
q
}' "$report")
if [ -z "$compared_with" ]; then
    fail "The gate compared nothing: its report names no base commit (exit code $gate_code)."
fi
if [ "$compared_with" != "$base_commit" ]; then
    fail "The gate compared with commit $compared_with, not with '$compare' ($base_commit). This project's .ax/ship.toml names another base under [ship.target_branches]."
fi

# A release from before the fix writes every changed path with the name of
# the checkout's folder in front. It then finds no code under those paths,
# selects no tests and passes. The version check above knows one such release;
# this one sees it in the report of any.
folder=$(basename -- "$(pwd -P)")
first_changed=$(git -c core.quotePath=false diff --name-only "$compare...HEAD" -- | sed -n 1p)
if [ -n "$first_changed" ] && grep -qF "\"$folder/$first_changed\"" "$report" &&
    ! grep -qF "\"$first_changed\"" "$report"; then
    fail "ax $ax_version reports the changed file '$first_changed' as '$folder/$first_changed', so its gate matched no code and ran no tests. Use a newer release of ax."
fi

"$ax" affected --base "$compare" --quiet >"$work/affected.txt" 2>"$work/affected.err" || {
    cat "$work/affected.err" >&2
    fail "'ax affected' failed. Its message is above."
}
affected_count=$(grep -c . "$work/affected.txt" || true)

passed=false
[ "$gate_code" -eq 0 ] && passed=true
set_output passed "$passed"
set_output report "$report"
set_output affected-count "$affected_count"
set_output_from_file affected-tests "$work/affected.txt"

restore_checkout

# The affected test files, run with the command of the project's own runner.
# The gate has run the tests it could tie to a changed function; these are the
# test files that reach a changed file through their imports.
affected_command="${AX_GATE_AFFECTED_COMMAND:-}"
affected_passed=""
if [ -n "$affected_command" ] && [ "$affected_count" -gt 0 ]; then
    files=()
    while IFS= read -r path; do
        [ -z "$path" ] || files+=("$path")
    done <"$work/affected.txt"
    note "Running the affected test files: $affected_command ${files[*]}"
    if bash -c "$affected_command \"\$@\"" ax-gate "${files[@]}"; then
        affected_passed=true
    else
        affected_passed=false
    fi
fi
set_output affected-passed "$affected_passed"

if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
    {
        if [ "$passed" = true ] && [ "$affected_passed" != false ]; then
            printf '## ax quality gate: passed\n\n'
        else
            printf '## ax quality gate: failed\n\n'
        fi
        printf 'Compared the checked-out commit with `%s`, using ax %s.\n\n' "$compare" "$ax_version"
        if command -v jq >/dev/null 2>&1; then
            printf -- '- Changed files: %s\n' "$(jq -r '.changed_files | length' "$report")"
            printf -- '- Impacted tests: %s\n\n' "$(jq -r '.tia.tests | length' "$report")"
            printf '| Step | Result | Detail |\n| --- | --- | --- |\n'
            jq -r '.quality_gate.steps[]
                | "| \(.step) | \(.status) | \((.detail // "") | gsub("[\\r\\n]+"; " ") | gsub("\\|"; "\\|")) |"' "$report"
            printf '\n'
        fi
        printf 'Test files affected by the change: %s\n\n' "$affected_count"
        if [ "$affected_count" -gt 0 ]; then
            printf '```text\n'
            cat "$work/affected.txt"
            printf '```\n'
        fi
        case "$affected_passed" in
        true) printf '\nThe affected test files passed.\n' ;;
        false) printf '\nThe affected test files failed.\n' ;;
        esac
    } >>"$GITHUB_STEP_SUMMARY"
fi

if [ "$passed" != true ]; then
    printf '::error title=ax quality gate::The gate failed. Its steps are in the job summary and its report is in %s.\n' "$report" >&2
fi
if [ "$affected_passed" = false ]; then
    printf '::error title=ax quality gate::The affected test files failed. The output of the command is above.\n' >&2
fi
if [ "$gate_code" -ne 0 ]; then
    exit "$gate_code"
fi
if [ "$affected_passed" = false ]; then
    exit 1
fi
exit 0
