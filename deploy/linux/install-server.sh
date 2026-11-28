#!/bin/sh
# Install the ax remote MCP server as a systemd service on Linux (x86_64 or arm64, systemd).
# Run from the unpacked package, as root:
#   sudo sh install-server.sh --public-url https://ax.example.com --repo https://github.com/OWNER/REPO [--ref main]
# Installs the headless ax binary (pinned release), ax-serve-repo, a system user, /etc/ax-mcp/ax.env
# with a freshly generated API key, and the ax-mcp.service unit. It does not open firewall ports.
set -eu

AX_RELEASE="v10.1.2"
die() { printf 'install-server: %s\n' "$*" >&2; exit 1; }

public="" repo="" ref=""
while [ $# -gt 0 ]; do
  case "$1" in
    --public-url) [ $# -ge 2 ] || die "--public-url needs a value"; public="$2"; shift 2 ;;
    --repo) [ $# -ge 2 ] || die "--repo needs a value"; repo="$2"; shift 2 ;;
    --ref) [ $# -ge 2 ] || die "--ref needs a value"; ref="$2"; shift 2 ;;
    -h|--help) sed -n '2,6p' "$0"; exit 0 ;;
    *) die "unknown option: $1" ;;
  esac
done
[ "$(id -u)" -eq 0 ] || die "run as root (sudo)"
case "$public" in https://*) ;; *) die "--public-url must be an https:// origin" ;; esac
[ -n "$repo" ] || die "--repo is required"
command -v systemctl >/dev/null || die "systemd is required"
here="$(cd "$(dirname "$0")" && pwd)"
for f in ax-serve-repo ax-mcp.service; do [ -f "$here/$f" ] || die "missing $f next to this script"; done

for tool in git curl sha256sum openssl; do
  command -v "$tool" >/dev/null 2>&1 || missing="${missing:-} $tool"
done
if [ -n "${missing:-}" ]; then
  if command -v apt-get >/dev/null; then apt-get update -qq && apt-get install -y -qq git curl coreutils openssl ca-certificates
  elif command -v dnf >/dev/null; then dnf install -y -q git curl coreutils openssl ca-certificates
  else die "install:${missing}"; fi
fi

curl -fsSL https://getax.wenneker.io/install-slim.sh | sh -s -- --version "$AX_RELEASE" --bin-dir /usr/local/bin
install -d -m 0755 /usr/local/lib/ax-mcp
install -m 0755 "$here/ax-serve-repo" /usr/local/lib/ax-mcp/ax-serve-repo
id ax-mcp >/dev/null 2>&1 || useradd --system --home-dir /var/lib/ax-mcp --shell /usr/sbin/nologin ax-mcp

install -d -m 0750 -o root -g ax-mcp /etc/ax-mcp
if [ ! -s /etc/ax-mcp/ax.env ]; then
  umask 027
  {
    printf 'AX_PUBLIC_URL=%s\n' "$public"
    printf 'AX_REPO_URL=%s\n' "$repo"
    [ -z "$ref" ] || printf 'AX_REPO_REF=%s\n' "$ref"
    printf 'AX_API_KEY=%s\n' "$(openssl rand -hex 32)"
  } > /etc/ax-mcp/ax.env
  chgrp ax-mcp /etc/ax-mcp/ax.env
  chmod 0640 /etc/ax-mcp/ax.env
else
  echo "install-server: keeping existing /etc/ax-mcp/ax.env"
fi

install -m 0644 "$here/ax-mcp.service" /etc/systemd/system/ax-mcp.service
systemctl daemon-reload
systemctl enable --now ax-mcp.service
echo "install-server: started ax-mcp. Follow the first index with: journalctl -u ax-mcp -f"
echo "install-server: API key: sudo grep AX_API_KEY /etc/ax-mcp/ax.env"
echo "install-server: put HTTPS in front (Caddyfile in this package) and keep port 8080 firewalled."
