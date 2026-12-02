#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
tmp="$(mktemp -d)"
fixture_pid=""

cleanup() {
  if [[ -n "$fixture_pid" ]]; then
    kill "$fixture_pid" 2>/dev/null || true
    wait "$fixture_pid" 2>/dev/null || true
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT

gcc "$root/tests/fixtures/atspi-gtk-menu.c" -o "$tmp/atspi-gtk-menu" \
  $(pkg-config --cflags --libs gtk+-3.0)

export GLOBALMENU_ATSPI_MARKER="$tmp/activated"
export GTK_MODULES="gail:atk-bridge"
export NO_AT_BRIDGE=0
"$tmp/atspi-gtk-menu" >"$tmp/fixture.log" 2>&1 &
fixture_pid=$!
export GLOBALMENU_ATSPI_FIXTURE_PID="$fixture_pid"

# Force activation of the accessibility bus and wait until it answers.
for _ in $(seq 1 80); do
  if gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
      --method org.a11y.Bus.GetAddress >/dev/null 2>&1; then
    break
  fi
  if ! kill -0 "$fixture_pid" 2>/dev/null; then
    cat "$tmp/fixture.log" >&2 || true
    echo "GTK AT-SPI fixture exited before registering." >&2
    exit 1
  fi
  sleep 0.1
done

cargo test --locked -p globalmenu-daemon --test atspi_live -- --nocapture
