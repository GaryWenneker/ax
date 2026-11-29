#!/bin/sh
# Install the ax remote MCP server on a Linux host (bare metal or VM) as systemd services:
# Podman Quadlet units for ax and Caddy, a volume for the index, and /etc/ax-mcp/ax.env.
# Run as root on Ubuntu 24.04+, Debian 13+, Fedora 39+ or RHEL/Rocky/Alma 9.3+ (Podman 4.4+).
#
#   AX_PUBLIC_URL=https://ax.example.com AX_REPO_URL=https://github.com/OWNER/REPO \
#     AX_API_KEY="$(openssl rand -hex 32)" sh install-host.sh
#
# Point the domain at this host and open ports 80 and 443 first; Caddy then gets a
# certificate. --units-dir DIR uses unit files already on disk (cloud-init writes them);
# otherwise they are downloaded from the website. Deployment Center:
# https://getax.wenneker.io/deploy/
set -eu

BASE="${AX_DEPLOY_BASE:-https://getax.wenneker.io/deploy}"
UNITS="ax-mcp.container ax-caddy.container ax-mcp.network ax-data.volume"
QUADLET_DIR=/etc/containers/systemd
CONFIG_DIR=/etc/ax-mcp
units_dir=""

die() { printf 'install-host: %s\n' "$*" >&2; exit 1; }
say() { printf 'install-host: %s\n' "$*" >&2; }

while [ $# -gt 0 ]; do
  case "$1" in
    --units-dir) [ $# -ge 2 ] || die "--units-dir needs a directory"; units_dir="$2"; shift 2 ;;
    -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done

[ "$(id -u)" = 0 ] || die "run as root (sudo sh install-host.sh)"
[ "$(uname -s)" = Linux ] || die "this script is for Linux; on macOS or Windows use Docker or Podman with compose.yaml"

fetch() { # url file
  if command -v curl >/dev/null 2>&1; then curl -fsSL "$1" -o "$2"
  elif command -v wget >/dev/null 2>&1; then wget -qO "$2" "$1"
  else die "curl or wget is needed to download $1"; fi
}

install_podman() {
  command -v podman >/dev/null 2>&1 && return 0
  say "installing Podman"
  if command -v apt-get >/dev/null 2>&1; then
    DEBIAN_FRONTEND=noninteractive apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq podman >/dev/null
  elif command -v dnf >/dev/null 2>&1; then dnf install -y -q podman
  elif command -v zypper >/dev/null 2>&1; then zypper --non-interactive install podman
  else die "no supported package manager (apt, dnf, zypper); install Podman 4.4 or newer first"
  fi
}

check_podman() {
  version="$(podman version --format '{{.Client.Version}}' 2>/dev/null || podman --version | awk '{print $3}')"
  major="${version%%.*}"; rest="${version#*.}"; minor="${rest%%.*}"
  case "$major$minor" in *[!0-9]*|'') die "cannot read the Podman version ($version)" ;; esac
  if [ "$major" -lt 4 ] || { [ "$major" -eq 4 ] && [ "$minor" -lt 4 ]; }; then
    die "Podman $version has no Quadlet; Podman 4.4 or newer is needed (Ubuntu 24.04+, Debian 13+, Fedora 39+, RHEL 9.3+)"
  fi
}

write_env() {
  env_file="$CONFIG_DIR/ax.env"
  if [ -f "$env_file" ] && [ -z "${AX_API_KEY:-}" ]; then
    say "keeping $env_file"
  else
    : "${AX_PUBLIC_URL:?set AX_PUBLIC_URL to https://<your domain>}"
    : "${AX_REPO_URL:?set AX_REPO_URL to the git URL of the repository to serve}"
    : "${AX_API_KEY:?set AX_API_KEY to a random key of at least 32 characters (openssl rand -hex 32)}"
    [ "${#AX_API_KEY}" -ge 32 ] || die "AX_API_KEY must be at least 32 characters"
    case "$AX_PUBLIC_URL" in https://*) ;; *) die "AX_PUBLIC_URL must start with https://" ;; esac
    umask 077
    {
      printf 'AX_PUBLIC_URL=%s\n' "$AX_PUBLIC_URL"
      printf 'AX_REPO_URL=%s\n' "$AX_REPO_URL"
      printf 'AX_API_KEY=%s\n' "$AX_API_KEY"
      [ -n "${AX_REPO_REF:-}" ] && printf 'AX_REPO_REF=%s\n' "$AX_REPO_REF"
      [ -n "${AX_API_KEY_WRITE:-}" ] && printf 'AX_API_KEY_WRITE=%s\n' "$AX_API_KEY_WRITE"
      [ -n "${AX_PROJECT_ID:-}" ] && printf 'AX_PROJECT_ID=%s\n' "$AX_PROJECT_ID"
    } > "$env_file"
    chmod 600 "$env_file"
    say "wrote $env_file"
  fi
}

install_podman
check_podman
mkdir -p "$QUADLET_DIR" "$CONFIG_DIR"
chmod 700 "$CONFIG_DIR"

for unit in $UNITS; do
  if [ -n "$units_dir" ]; then
    [ -f "$units_dir/$unit" ] || die "$units_dir/$unit not found"
    [ "$units_dir" = "$QUADLET_DIR" ] || cp "$units_dir/$unit" "$QUADLET_DIR/$unit"
  else
    fetch "$BASE/podman/quadlet/$unit" "$QUADLET_DIR/$unit"
  fi
done
if [ -n "$units_dir" ] && [ -f "$units_dir/Caddyfile" ]; then
  [ "$units_dir/Caddyfile" = "$CONFIG_DIR/Caddyfile" ] || cp "$units_dir/Caddyfile" "$CONFIG_DIR/Caddyfile"
elif [ ! -f "$CONFIG_DIR/Caddyfile" ]; then
  fetch "$BASE/docker/Caddyfile" "$CONFIG_DIR/Caddyfile"
fi
write_env

systemctl daemon-reload
say "starting ax and Caddy (the first start pulls the image and indexes the repository)"
systemctl start ax-caddy.service
public="$(sed -n 's/^AX_PUBLIC_URL=//p' "$CONFIG_DIR/ax.env")"
project="$(sed -n 's/^AX_PROJECT_ID=//p' "$CONFIG_DIR/ax.env")"
say "done: agents connect to ${public}/projects/${project:-project}/mcp with Authorization: Bearer <AX_API_KEY>"
say "status: systemctl status ax-mcp ax-caddy; logs: journalctl -u ax-mcp -f"
