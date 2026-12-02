# Compositor IPC survey: Hyprland, niri, Sway

Date: 2026-12-01  
Status: Initial comparison. Primary docs reviewed for all three compositor IPCs; protocol/runtime/version compatibility and target release testing remain.

## Cross-compositor baseline

First preference is capability discovery for `zwlr_foreign_toplevel_management_unstable_v1`, which can expose toplevel title, app_id, activated state, lifecycle, and outputs across supported compositors. It does not expose a PID in the described protocol, so it may be insufficient alone to associate AT-SPI application roots with focused windows. Keep this as an optional generic adapter; do not assume every compositor advertises it.

## Hyprland

Official IPC documentation describes two UNIX sockets:
- command/request socket: `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock`
- event socket: `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket2.sock`

The event stream emits newline-delimited `EVENT>>DATA`. Events include `activewindow` / `activewindowv2`, open/close window, title changes, workspace/monitor events, and more. The daemon now has a reconnecting `.socket2.sock` monitor for `activewindowv2` and `closewindow`; focus queries are side-effect free, and events are published through IPC. CI includes a mock Unix-socket delivery test (run 46864619668). For XWayland clients only, the daemon optionally reads `_NET_ACTIVE_WINDOW` with `xprop`, verifies `_NET_WM_PID` against the focused Hyprland client, then asks the canonical AppMenu Registrar for the DBusMenu service/path. Discovered endpoints are monitored and removed on window close. This optional XWayland path requires `xprop`; native Wayland endpoint discovery is still open.

## Sway

Sway IPC uses a UNIX socket whose path is exposed by `SWAYSOCK` (or `sway --get-socketpath`). Clients can query state and subscribe to events. The `window` event covers window lifecycle/focus/reparenting; workspace and output events are also available. Messages use an i3-compatible framed protocol and replies contain JSON.

## niri

Official niri IPC provides JSON requests/replies over the UNIX socket in `$NIRI_SOCKET`. Requests are newline-delimited JSON; replies are JSON `Ok` or `Err). The `--json event-stream` request continuously emits events and provides the complete current state up-front, followed by updates, which is intended to avoid desynchronization and polling. Official IPC includes `FocusedWindow`, `Windows`, and `EventStream` requests. Existing upstream Noctalia AppMenu uses niri event stream and window list to associate focused window with PID/app_id/title; this is reference implementation evidence, not our runtime test.

## Architecture recommendation

- Define a `WindowTracker` trait/interface with snapshots and a focused-window event stream.
- Generic Wayland protocol adapter: capability-based, no compositor-name assumptions.
- Optional Hyprland, Sway, and niri adapters: only implement when required metadata (especially PID/window identity) cannot be reliably obtained from the generic protocol.
- Normalize window IDs into opaque adapter-scoped IDs; don't treat IDs as portable across compositor restart.
- Prefer compositor event streams; Hyprland now follows this model, while Sway/niri adapters and a generic foreign-toplevel event adapter remain pending. Periodically reconcile snapshots at a modest rate only for recovery.
- On adapter disconnect/restart, clear stale focus and reinitialize without crashing the menu backend.
- Preserve unknown/partial metadata. Focus selection should be explicit and confidence-aware; never silently choose the wrong menu when multiple windows share app identity.

## Sources

- Hyprland official IPC: https://wiki.hypr.land/ipc/
- Hyprland official event list: https://wiki.hypr.land/0.52.0/plugins/development/event-list/
- Sway official IPC manual: https://github.com/swaywm/sway/blob/master/sway/sway-ipc.7.scd
- niri official IPC docs: https://niri-wm.github.io/niri/IPC.html
- niri IPC request types: https://niri-wm.github.io/niri/niri_ipc/enum.Request.html
- wlr foreign-toplevel protocol: https://wayland.app/protocols/wlr-foreign-toplevel-management-unstable-v1

## Remaining

- Confirm protocol advertisement and version in target compositor releases.
- Determine if the generic foreign-toplevel protocol supplies sufficient focused-window identity; if not, prototype optional adapter data.
- Validate the selected approach on Hyprland, niri, and Sway.
