# Global Menu IPC Contract

Status: **schema v1, Unix socket transport, GTK/DBusMenu adapter registration, and optional Hyprland tracker implemented; automatic endpoint discovery and event broadcasting pending**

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

Activation/open-submenu responses indicate request acceptance, not proof that the
application completed the operation. Providers should return structured errors
for stale references, unavailable applications, unsupported operations, and
timeouts.

## Responses

Typed response variants currently cover status, focused window, menu snapshot,
action acceptance, and structured errors (`code`, `message`, `retryable`).
Snapshot/window payloads are currently represented as JSON values to keep the IPC
contract decoupled from model evolution.

## Events

- `focus_changed`: focused window changed.
- `menu_updated`: menu snapshot changed.
- `window_closed`: tracked window closed.
- `provider_status`: provider availability changed.

Events are notifications; clients should tolerate missed events and re-query state
after reconnect. The current Unix socket server does not yet broadcast these event
envelopes; event subscriptions, ordering, reconnect behavior, and sequence numbers
remain to be designed.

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

The server accepts request envelopes and returns one response per request. It does
not yet push event envelopes to connected clients.

Example integration:

```rust
use globalmenu_ipc::{IpcRequestHandler, UnixIpcServer};
use std::sync::Arc;

let server = UnixIpcServer::bind("/run/user/1000/globalmenu.sock")?;
server.run(Arc::new(handler)).await?;
```

The shipped executable registers GTK and DBusMenu adapters, loads optional per-application endpoint mappings from the XDG JSON configuration, and attempts to register the Hyprland tracker from session environment variables. Without a matching configuration entry, provider endpoint registries remain empty; automatic registrar/GTK discovery is not yet implemented. The Hyprland tracker reports compositor window identity/focus metadata only; it does not infer D-Bus endpoints from app IDs or PIDs. The globalmenuctl CLI uses the same bounded/versioned protocol and a request timeout. The Noctalia API 54 plugin uses this CLI and refreshes on Hyprland focus events, but the server still does not broadcast event envelopes or stream provider changes. The GitHub Actions workflow checks Rust format/Clippy/tests/docs, builds release binaries and uploads them as an artifact, validates plugin/config files, and compiles Luau scripts; none of those checks substitutes for a live desktop runtime test. Peer-credential policy remains future work.
