#!/usr/bin/env bash
set -Eeuo pipefail

REPO="majidwat/globalMenu"
ASSET="globalmenu-linux-x86_64.zip"
BIN_DIR="${HOME}/.local/bin"
UNIT_DIR="${HOME}/.config/systemd/user"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

fail() {
  printf 'GlobalMenu installer: %s\n' "$1" >&2
  exit 1
}

for cmd in curl python3 systemctl; do
  command -v "$cmd" >/dev/null 2>&1 || fail "Missing dependency: $cmd"
done

[[ "$(uname -m)" == "x86_64" ]] || fail "This build currently supports x86_64 only."
[[ -n "${XDG_RUNTIME_DIR:-}" ]] || fail "XDG_RUNTIME_DIR is missing. Run this from your logged-in desktop session."

printf 'Finding the latest public GlobalMenu release...\n'
ASSET_URL="$(
  curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" |
    python3 -c 'import json,sys; d=json.load(sys.stdin); a=[x for x in d.get("assets",[]) if x.get("name")=="globalmenu-linux-x86_64.zip"]; print(a[0]["browser_download_url"] if a else "")'
)"
[[ -n "$ASSET_URL" ]] || fail "No public Linux release asset found. Please retry after the latest GitHub build finishes."

printf 'Downloading GlobalMenu...\n'
curl -fL --retry 3 --retry-delay 2 "$ASSET_URL" -o "$TMP_DIR/globalmenu.zip"
python3 -m zipfile -e "$TMP_DIR/globalmenu.zip" "$TMP_DIR/unpacked"

DAEMON="$(find "$TMP_DIR/unpacked" -type f -name globalmenu-daemon -print -quit)"
CTL="$(find "$TMP_DIR/unpacked" -type f -name globalmenuctl -print -quit)"
[[ -n "$DAEMON" && -n "$CTL" ]] || fail "The downloaded release does not contain both executables."

mkdir -p "$BIN_DIR" "$UNIT_DIR"
cp "$DAEMON" "$BIN_DIR/globalmenu-daemon"
cp "$CTL" "$BIN_DIR/globalmenuctl"
chmod 755 "$BIN_DIR/globalmenu-daemon" "$BIN_DIR/globalmenuctl"

printf 'Installing the Hyprland startup helper...\n'
curl -fsSL "https://raw.githubusercontent.com/$REPO/main/packaging/globalmenu-start.sh" \
  -o "$BIN_DIR/globalmenu-start"
chmod 755 "$BIN_DIR/globalmenu-start"

printf 'Installing the user service...\n'
curl -fsSL "https://raw.githubusercontent.com/$REPO/main/packaging/systemd/user/globalmenu-daemon.service" \
  -o "$UNIT_DIR/globalmenu-daemon.service"

systemctl --user daemon-reload
systemctl --user import-environment XDG_RUNTIME_DIR
if [[ -n "${WAYLAND_DISPLAY:-}" ]]; then
  systemctl --user import-environment WAYLAND_DISPLAY
fi
if [[ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]]; then
  systemctl --user import-environment HYPRLAND_INSTANCE_SIGNATURE
fi
systemctl --user enable globalmenu-daemon.service
systemctl --user restart globalmenu-daemon.service

printf '\nGlobalMenu binaries and user service installed.\n'
printf 'Checking daemon status...\n'
"$BIN_DIR/globalmenuctl" status
