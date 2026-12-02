# Global Menu IPC Contract

Status: **schema v1 and standalone Unix socket transport implemented; daemon/provider integration pending**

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
after reconnect. A future transport implementation must define ordering, limits,
timeouts, reconnect behavior, and whether event sequence numbers are required.

## Transport decision (not yet implemented)

The contract is transport-independent. Unix-domain sockets are the initial candidate
for the daemon/client boundary, but socket permissions, ownership, path policy,
framing, message-size limits, and lifecycle behavior remain to be designed and
tested before implementation. This file must not be interpreted as evidence that
a working daemon or IPC socket exists.
