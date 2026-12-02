#!/usr/bin/env bash
set -euo pipefail

for command in libreoffice xwininfo xprop gdbus timeout; do
  command -v "$command" >/dev/null 2>&1 || {
    echo "Missing required command: $command" >&2
    exit 2
  }
done

[[ -x /usr/bin/python3 ]] || {
  echo "Missing system Python 3 runtime: /usr/bin/python3" >&2
  exit 2
}

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
registrar_pid=""
office_pid=""

cleanup() {
  if [[ -n "$office_pid" ]]; then
    kill "$office_pid" 2>/dev/null || true
  fi
  pkill -f -- "$tmp/profile" 2>/dev/null || true
  if [[ -n "$registrar_pid" ]]; then
    kill "$registrar_pid" 2>/dev/null || true
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT

/usr/bin/python3 "$root/scripts/mock-appmenu-registrar.py" >"$tmp/registrar.log" 2>&1 &
registrar_pid=$!
sleep 1
if ! kill -0 "$registrar_pid" 2>/dev/null; then
  cat "$tmp/registrar.log" >&2
  exit 1
fi

export SAL_USE_VCLPLUGIN=gtk3
libreoffice "-env:UserInstallation=file://$tmp/profile" \
  --writer --norestore --nodefault --nofirststartwizard >"$tmp/libreoffice.log" 2>&1 &
office_pid=$!

xid=""
window_tree=""
for _ in $(seq 1 60); do
  window_tree="$(xwininfo -root -tree 2>/dev/null || true)"
  while IFS= read -r line; do
    [[ "$line" =~ ^[[:space:]]*(0x[[:xdigit:]]+) ]] || continue
    candidate="${BASH_REMATCH[1]}"
    grep -qi "libreoffice" <<<"$line" || continue
    app_property="$(xprop -id "$candidate" _GTK_APPLICATION_ID 2>/dev/null || true)"
    if grep -q '"org.libreoffice"' <<<"$app_property"; then
      xid="$candidate"
      break
    fi
  done <<<"$window_tree"
  [[ -n "$xid" ]] && break
  sleep 1
done

if [[ -z "$xid" ]]; then
  echo "LibreOffice did not publish its GTK application ID on an X11 window." >&2
  cat "$tmp/registrar.log" >&2 || true
  cat "$tmp/libreoffice.log" >&2 || true
  printf '%s\\n' "$window_tree" >&2
  exit 1
fi

echo "LibreOffice GTK-exporting X11 window discovered: $xid"
bash "$root/scripts/gtk-live-check.sh" "$xid"
