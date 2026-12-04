#!/usr/bin/env bash
set -Eeuo pipefail

: "${XDG_RUNTIME_DIR:?XDG_RUNTIME_DIR is not set}"

for attempt in $(seq 1 60); do
  if [[ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" &&
        -S "${XDG_RUNTIME_DIR}/hypr/${HYPRLAND_INSTANCE_SIGNATURE}/.socket.sock" ]]; then
    exec "${HOME}/.local/bin/globalmenu-daemon"
  fi

  for socket in "${XDG_RUNTIME_DIR}"/hypr/*/.socket.sock; do
    [[ -S "$socket" ]] || continue
    signature="${socket%/.socket.sock}"
    export HYPRLAND_INSTANCE_SIGNATURE="${signature##*/}"
    exec "${HOME}/.local/bin/globalmenu-daemon"
  done

  sleep 1
done

printf 'GlobalMenu: no active Hyprland IPC socket found after 60 seconds.\n' >&2
exit 1
