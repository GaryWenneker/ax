#!/bin/sh
# Build the headless ax binary and copy it to slim/dist/.
#
#   slim/build.sh                 # static Linux binary, native arch of the container engine
#   slim/build.sh linux/amd64     # explicit platform (emulated when not native)
#   slim/build.sh native          # this machine's own system with cargo (macOS, Linux, WSL2)
#   AX_FEATURES="mimalloc replication orchestration intelligence admin semantic answer" slim/build.sh   # keep all tree-sitter grammars
#   AX_FEATURES="minimal-grammars mimalloc replication intelligence admin" slim/build.sh   # without agent orchestration
#   AX_FEATURES="minimal-grammars mimalloc replication orchestration intelligence" slim/build.sh   # without `ax admin`
#   AX_ADMIN_UI_SHA256=<sha256 of ax-admin-ui.tar.gz> slim/build.sh   # the interface `ax admin` may download
#   AX_LTO=thin slim/build.sh     # less memory for the final link
#
# The Linux builds use docker (BuildKit) or podman, whichever is installed, and write
# slim/dist/ax-linux-<arch>. `native` needs Rust and writes slim/dist/ax-<system>-<arch>;
# on macOS that is the only way to get a macOS binary.
# `ax admin` holds no interface files: it downloads the release asset ax-admin-ui.tar.gz
# and serves it only when its SHA-256 is the AX_ADMIN_UI_SHA256 of the build. A build
# without that variable downloads nothing; start it with AX_ADMIN_UI_DIR=<built interface>.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
platform="${1:-}"

if [ "$platform" = native ]; then
    case "$(uname -s)" in
        Linux) system=linux ;;
        Darwin) system=darwin ;;
        *) echo "slim/build.sh native: unsupported system '$(uname -s)'" >&2; exit 1 ;;
    esac
    target_dir="${CARGO_TARGET_DIR:-$root/target-slim}"
    [ -n "${AX_LTO:-}" ] && export CARGO_PROFILE_RELEASE_SLIM_LTO="$AX_LTO"
    (cd "$root" && CARGO_TARGET_DIR="$target_dir" cargo build --locked -p ax-cli \
        --no-default-features --features "${AX_FEATURES-minimal-grammars mimalloc replication orchestration intelligence admin semantic answer}" \
        --profile release-slim)
    out="$root/slim/dist/ax-$system-$(uname -m)"
    mkdir -p "$root/slim/dist"
    cp "$target_dir/release-slim/ax" "$out"
    # A fixed local signing identity, when this Mac has one, so the keychain keeps trusting rebuilds.
    "$root/slim/sign-local.sh" "$out"
    "$out" version
    ls -l "$out"
    exit 0
fi
engine="${CONTAINER_ENGINE:-$(command -v docker >/dev/null 2>&1 && echo docker || echo podman)}"

set -- build -f "$root/slim/Dockerfile" --target builder -t ax-slim-builder
if [ -z "$platform" ] && [ "$engine" = podman ]; then
    # podman reuses a locally tagged base image of another architecture; pin the host's.
    platform="linux/$(podman info --format '{{.Host.Arch}}')"
fi
[ -n "$platform" ] && set -- "$@" --platform "$platform"
# AX_FEATURES overrides the Dockerfile default ("minimal-grammars mimalloc replication orchestration intelligence admin semantic answer").
[ -n "${AX_FEATURES+set}" ] && set -- "$@" --build-arg "AX_FEATURES=$AX_FEATURES"
[ -n "${AX_ADMIN_UI_SHA256:-}" ] && set -- "$@" --build-arg "AX_ADMIN_UI_SHA256=$AX_ADMIN_UI_SHA256"
# AX_LTO=thin for container engines with less than ~6 GB of memory.
[ -n "${AX_LTO:-}" ] && set -- "$@" --build-arg "AX_LTO=$AX_LTO"
if [ "$engine" = podman ]; then
    # podman does not pick up <Dockerfile>.dockerignore on its own.
    set -- "$@" --ignorefile "$root/slim/Dockerfile.dockerignore"
fi
"$engine" "$@" "$root"

arch="$("$engine" run --rm --entrypoint uname ax-slim-builder -m)"
mkdir -p "$root/slim/dist"
cid="$("$engine" create ax-slim-builder)"
trap '"$engine" rm -f "$cid" >/dev/null' EXIT
"$engine" cp "$cid:/out/ax" "$root/slim/dist/ax-linux-$arch"
ls -l "$root/slim/dist/ax-linux-$arch"
