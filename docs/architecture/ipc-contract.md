# Global Menu IPC Contract

Status: **schema v1, Unix socket transport, opt-in event subscriptions, GTK XWayland/GApplication discovery, GTK dynamic submenu lifecycle and incremental menu cache, DBusMenu/GTK signal fan-out, provider adapters, and optional Hyprland tracker implemented; DBusMenu native-Wayland discovery and live desktop acceptance remain pending**

This document describes the typed request/event contract in `globalmenu-core::ipc`.
The backend must not expose provider-specific action IDs as UI-generated strings; the
UI only returns the opaque item/window identifiers supplied by snapshots.

## Envelope

All messages use a JSON envelope:

```json
{
  "schema_version": 1,
  "message": {
    "type": "request",
    "payload": { "command": "get_status" }
  }
}
```

The `message.type` is one of `request`, `response`, or `event`. The backend must
reject unknown schema versions and return a clear compatibility error instead of
silently interpreting the payload.

## Requests

- `get_status`: backend state, backend identifier, and available providers.
- `get_focused_window`: current focus/window association, if known.
- `get_menu { window_id }`: current menu snapshot for a window.
- `activate_item { window_id, item_id }`: request activation of a menu item.
- `open_submenu { window_id, item_id }`: request provider-specific expansion of a dynamic submenu.
- `close_submenu { window_id, item_id }`: notify a provider that a submenu was dismissed so stateful dynamic submenu actions can be reset.
- `subscribe_events`: opt in to an event stream on the current socket connection.

Activation/open/close-submenu responses indicate request acceptance, not proof that the
application completed the operation. Providers should return structured errors
for stale references, unavailable applications, unsupported operations, and
timeouts.

## Responses

Typed response variants currently cover status, focused window, menu snapshot,
action acceptance, `events_subscribed`, and structured errors (`code`, `message`, `retryable`).
Snapshot/window payloads are currently represented as JSON values to keep the IPC
contract decoupled from model evolution.

## Events

- `focus_changed`: focused window changed.
- `menu_updated`: menu snapshot changed.
- `window_closed`: tracked window closed.
- `provider_status`: provider availability changed.

Events are notifications; clients should tolerate missed events and re-query state
after reconnect. After a successful `subscribe_events` response, the server writes
event envelopes to the same connection. The daemon currently publishes
`focus_changed` when focus is queried and `menu_updated` when a snapshot is cached.
Configured DBusMenu endpoints now run reconnecting signal monitors with explicit
shutdown; decoded `LayoutUpdated` and `ItemsPropertiesUpdated` signals refresh
matching tracked windows through a full provider snapshot read, then publish
`menu_updated` and `provider_status`. `ItemActivationRequested` is forwarded as
`menu_activation_requested` with the matching window ID, item ID, and original
timestamp. GTK `org.gtk.Actions.Changed` and `org.gtk.Menus.Changed` signals now trigger
matching-window snapshot refresh and IPC `menu_updated` / `provider_status` fan-out.
GTK `org.gtk.Menus.Changed` deltas are applied incrementally to the provider's cached graph; malformed or out-of-range deltas invalidate the cache and trigger a full resynchronization. Real desktop application acceptance and frontend handling of `menu_activation_requested` remain pending. Event delivery uses Tokio broadcast
ordering; if a subscriber falls behind the bounded queue, the server closes that
connection so the client can reconnect and refresh state. Sequence numbers are not
yet part of schema v1.

## Unix-domain socket transport

The standalone `globalmenu-ipc` crate implements a Unix-domain socket server
around this contract:

- One newline-delimited JSON envelope per request and response.
- Maximum request and response payload: 1 MiB, excluding the newline. Oversized incoming frames close the client; oversized responses are replaced with a bounded `response_too_large` error.
- Socket permissions are set to owner read/write (`0600`).
- Existing regular files and symlinks are never removed. Existing sockets are
  probed first; active sockets are not unlinked, while refused/stale sockets can
  be recovered.
- On drop, the server removes the socket only if the path still identifies the
  same socket inode it created.
- Each accepted connection is handled independently. Synchronous provider dispatch runs on Tokio's blocking pool so blocking D-Bus calls do not stall socket tasks. Graceful shutdown stops accepting clients, aborts active connection tasks, and removes the socket inode it created. Unsupported schema versions,
  malformed JSON, and non-request client messages receive structured errors.
- Event delivery is opt-in via `subscribe_events`; handlers without an event receiver return `event_stream_unavailable`. Event envelopes share the 1 MiB frame limit; an oversized event or a lagged subscriber closes that stream connection.

The server accepts request envelopes and returns one response per request. After a
client subscribes, it also pushes event envelopes until the client disconnects,
the event source closes, or the bounded broadcast receiver falls behind.

Example integration:

```rust
use globalmenu_ipc::{IpcRequestHandler, UnixIpcServer};
use std::sync::Arc;

let server = UnixIpcServer::bind("/run/user/1000/globalmenu.sock")?;
server.run(Arc::new(handler)).await?;
```

The shipped executable registers GTK and DBusMenu adapters, loads optional per-application endpoint mappings from the XDG JSON configuration, and attempts to register the Hyprland tracker from session environment variables. Without a matching configuration entry, DBusMenu endpoint registries remain empty until XWayland registrar discovery succeeds. GTK discovery reads PID-verified `_GTK_*` properties for XWayland windows and probes the standard GApplication bus-name/object-path convention as a native-Wayland application-level fallback; the latter does not guess window-specific action paths. The Hyprland tracker reports compositor window identity/focus metadata and runs a reconnecting `.socket2.sock` monitor for `activewindowv2` / `closewindow`; these events publish `focus_changed` / `window_closed` to IPC. The tracker itself does not infer endpoints; the GTK adapter uses the verified XWayland-property and GApplication discovery paths described above. The globalmenuctl CLI uses the same bounded/versioned protocol and a request timeout; `globalmenuctl events` streams events until disconnect, while `globalmenuctl events --once` reads one event with a bounded wait for polling clients. The Noctalia API 54 service consumes this event stream through a persistent `runStream` process; a small shell reconnect loop restarts `globalmenuctl events` after daemon disconnects. It refreshes the snapshot on focus/menu/provider updates and opens the menu panel when an application hotkey emits `menu_activation_requested` (without toggling an already-open panel). DBusMenu and GTK action/menu signal-to-daemon fan-out, reconnect/backoff, and monitor shutdown are covered by mock Session Bus tests and full CI run 46861742742; the Hyprland event socket parser and mock Unix-socket delivery test are being verified in run 46864619668; non-Hyprland tracker integration, live application propagation, and DBusMenu fine-grained cache-delta wiring remain pending. The GitHub Actions workflow checks Rust format/Clippy/tests/docs, builds release binaries and uploads them as an artifact, validates plugin/config files, and compiles Luau scripts; none of those checks substitutes for a live desktop runtime test. Peer-credential policy remains future work.
