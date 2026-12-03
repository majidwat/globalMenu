#!/usr/bin/env bash
set -Eeuo pipefail

REPO="majidwat/globalMenu"
ARTIFACT="globalmenu-linux-x86_64"
BIN_DIR="${HOME}/.local/bin"
UNIT_DIR="${HOME}/.config/systemd/user"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

fail() {
  printf 'GlobalMenu installer: %s\n' "$1" >&2
  exit 1
}

for cmd in curl python3 unzip systemctl; do
  command -v "$cmd" >/dev/null 2>&1 || fail "Missing dependency: $cmd"
done

[[ "$(uname -m)" == "x86_64" ]] || fail "This build currently supports x86_64 only."
[[ -n "${XDG_RUNTIME_DIR:-}" ]] || fail "XDG_RUNTIME_DIR is missing. Run this from your logged-in desktop session."

printf 'Finding the latest GlobalMenu build...\n'
ARTIFACT_ID="$(
  curl -fsSL "https://api.github.com/repos/$REPO/actions/artifacts?name=$ARTIFACT&per_page=1" |
    python3 -c 'import json,sys; d=json.load(sys.stdin); a=[x for x in d.get("artifacts",[]) if not x.get("expired")]; print(a[0]["id"] if a else "")'
)"
[[ -n "$ARTIFACT_ID" ]] || fail "No unexpired build artifact found. Check the GitHub Actions page."

printf 'Downloading GlobalMenu...\n'
curl -fLsS -H "Accept: application/vnd.github+json" \
  "https://api.github.com/repos/$REPO/actions/artifacts/$ARTIFACT_ID/zip" \
  -o "$TMP_DIR/globalmenu.zip"
unzip -q "$TMP_DIR/globalmenu.zip" -d "$TMP_DIR/unpacked"

DAEMON="$(find "$TMP_DIR/unpacked" -type f -name globalmenu-daemon -print -quit)"
CTL="$(find "$TMP_DIR/unpacked" -type f -name globalmenuctl -print -quit)"
[[ -n "$DAEMON" && -n "$CTL" ]] || fail "The downloaded build does not contain both executables."

mkdir -p "$BIN_DIR" "$UNIT_DIR"
cp "$DAEMON" "$BIN_DIR/globalmenu-daemon"
cp "$CTL" "$BIN_DIR/globalmenuctl"
chmod 755 "$BIN_DIR/globalmenu-daemon" "$BIN_DIR/globalmenuctl"

printf 'Installing the user service...\n'
curl -fsSL "https://raw.githubusercontent.com/$REPO/main/packaging/systemd/user/globalmenu-daemon.service" \
  -o "$UNIT_DIR/globalmenu-daemon.service"

systemctl --user daemon-reload
if [[ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ]]; then
  systemctl --user import-environment HYPRLAND_INSTANCE_SIGNATURE
fi
systemctl --user enable --now globalmenu-daemon.service

printf '\nGlobalMenu binaries and user service installed.\n'
printf 'Checking daemon status...\n'
"$BIN_DIR/globalmenuctl" status
