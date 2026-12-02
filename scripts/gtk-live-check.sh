#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "Usage: $0 <X11_WINDOW_ID|--active>" >&2
  echo "Example: $0 --active" >&2
  exit 2
fi

if [[ "$1" == "--active" ]]; then
  command -v xprop >/dev/null 2>&1 || {
    echo "Missing required command: xprop" >&2
    exit 2
  }
  active="$(xprop -root _NET_ACTIVE_WINDOW)"
  xid="$(sed -nE 's/^_NET_ACTIVE_WINDOW\(WINDOW\): window id # (0x[[:xdigit:]]+)$/\1/p' <<<"$active")"
  [[ -n "$xid" ]] || {
    echo "Could not resolve the active X11/XWayland window." >&2
    exit 1
  }
else
  xid="$1"
fi
for command in xprop gdbus timeout; do
  command -v "$command" >/dev/null 2>&1 || {
    echo "Missing required command: $command" >&2
    exit 2
  }
done

properties="$(
  xprop -id "$xid" \
    _GTK_APPLICATION_ID \
    _GTK_UNIQUE_BUS_NAME \
    _GTK_APPLICATION_OBJECT_PATH \
    _GTK_APP_MENU_OBJECT_PATH \
    _GTK_MENUBAR_OBJECT_PATH \
    _GTK_WINDOW_OBJECT_PATH
)"

read_property() {
  local name="$1"
  sed -nE "s/^${name}\(STRING\) = \"(.*)\"$/\1/p" <<<"$properties" | head -n 1
}

application_id="$(read_property _GTK_APPLICATION_ID)"
destination="$(read_property _GTK_UNIQUE_BUS_NAME)"
application_path="$(read_property _GTK_APPLICATION_OBJECT_PATH)"
menu_path="$(read_property _GTK_MENUBAR_OBJECT_PATH)"
if [[ -z "$menu_path" ]]; then
  menu_path="$(read_property _GTK_APP_MENU_OBJECT_PATH)"
fi
window_path="$(read_property _GTK_WINDOW_OBJECT_PATH)"

if [[ -z "$application_id" || -z "$destination" || -z "$application_path" || -z "$menu_path" ]]; then
  echo "The window does not expose a complete GTK application/menu export." >&2
  printf '%s\n' "$properties" >&2
  exit 1
fi

printf 'X11 window: %s\nApplication ID: %s\nD-Bus destination: %s\nApplication actions: %s\nMenu object: %s\nWindow actions: %s\n' \
  "$xid" "$application_id" "$destination" "$application_path" "$menu_path" "${window_path:-not exported}"

if command -v libreoffice >/dev/null 2>&1; then
  libreoffice --version || true
fi
if command -v pkg-config >/dev/null 2>&1 && pkg-config --exists gtk+-3.0; then
  printf 'GTK 3 version: '
  pkg-config --modversion gtk+-3.0
fi

echo
echo "Checking org.gtk.Menus.Start..."
timeout 5s gdbus call --session --dest "$destination" --object-path "$menu_path" \
  --method org.gtk.Menus.Start '[uint32 0]'

if [[ "$application_id" == "org.libreoffice" ]]; then
  echo
  echo "LibreOffice exports its action group per window; checking that object path instead of /org/libreoffice."
elif [[ -n "$application_path" ]]; then
  echo
  echo "Checking application org.gtk.Actions.List and DescribeAll..."
  timeout 5s gdbus call --session --dest "$destination" --object-path "$application_path" \
    --method org.gtk.Actions.List
  timeout 5s gdbus call --session --dest "$destination" --object-path "$application_path" \
    --method org.gtk.Actions.DescribeAll
fi

if [[ -n "$window_path" ]]; then
  echo
  echo "Checking window org.gtk.Actions.List and DescribeAll..."
  timeout 5s gdbus call --session --dest "$destination" --object-path "$window_path" \
    --method org.gtk.Actions.List
  timeout 5s gdbus call --session --dest "$destination" --object-path "$window_path" \
    --method org.gtk.Actions.DescribeAll
fi

echo
echo "GTK live export checks passed. This verifies D-Bus export presence, not menu completeness or action correctness."
