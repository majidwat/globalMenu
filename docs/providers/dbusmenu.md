# DBusMenu provider

The DBusMenu adapter consumes the canonical `com.canonical.dbusmenu` interface and converts its native layout into the shared menu model. It does not infer bus names, object paths, item IDs, labels, or actions.

## Endpoint discovery

### X11 and XWayland

For a focused Hyprland XWayland client, the daemon:

1. Reads the mapped compositor client and its PID.
2. Resolves the X11 active-window ID and accepts it only when `_NET_WM_PID` matches that compositor PID.
3. Calls the canonical `com.canonical.AppMenu.Registrar.GetMenuForWindow(u)`.
4. Validates the returned D-Bus destination and object path before registering the endpoint against the tracked window.
5. Starts a reconnecting signal monitor and removes the dynamic endpoint/cache/monitor when the window closes.

The registrar result is authoritative. The implementation never derives an endpoint from a process name, desktop-file ID, window title, or guessed object path.

### Native Wayland limitation

The AppMenu Registrar API is keyed by an X11 `Window` ID; it does not accept a Wayland surface, foreign-toplevel handle, or application ID. DBusMenu itself does not define a universal Wayland endpoint-discovery or object-path-registration mechanism. Consequently, native Wayland DBusMenu endpoints must currently be supplied through the validated per-application configuration. A generic bus-name scan or guessed object path would not establish that a service belongs to the focused window and is deliberately not used.

## Protocol operations

- `GetLayout(0, -1, [], 0)` obtains the complete initial tree and revision.
- `AboutToShow(item_id)` asks the application to populate a lazy submenu.
- `Event(item_id, "opened"/"closed", ...)` reports submenu lifecycle; `Event(item_id, "clicked", ...)` activates an action.
- `GetGroupProperties` rechecks `enabled` and `visible` immediately before activation.
- `AboutToShowGroup` and `GetGroupProperties` batch operations are available in the transport.
- `LayoutUpdated`, `ItemsPropertiesUpdated`, and `ItemActivationRequested` are decoded by the reconnecting monitor.

No native input timestamp is available at the current IPC boundary, so events use the DBusMenu-defined unknown timestamp value `0`. Negative item IDs are rejected before D-Bus I/O.

## Live cache and incremental updates

The daemon keeps one decoded tree and revision per verified endpoint.

- `ItemsPropertiesUpdated` merges only the named properties into existing nodes. Removed properties are deleted. Unknown item IDs are never synthesized; an unknown ID marks the cache stale and triggers a full layout fetch.
- `LayoutUpdated(revision, parent_id)` requests only the invalidated subtree using `GetLayout(parent_id, -1, [], 0)`. The returned node must match the requested parent and revision. Only that parent's children are replaced in the cached tree.
- A missing parent, invalid parent ID, mismatched revision, failed subtree fetch, or malformed delta falls back to a full root-layout refresh. Stale data is exposed as partial until refresh succeeds.
- A valid property delta or subtree splice is normalized and published immediately through the daemon's `MenuUpdated` event without fetching the entire menu.
- Every successful signal-monitor connection/reconnection emits an internal resync request. The daemon marks the endpoint cache stale and fetches a fresh root layout, preventing changes missed during a bus disconnect from leaving a permanently stale menu. Window endpoint removal also releases its associated cache. Signal monitors reconnect with bounded backoff and are stopped/joined on endpoint or daemon shutdown.

The subtree operation updates only the children of the reported parent; it does not fabricate nodes or infer changes outside the subtree returned by the service.

## Model coverage and known gaps

Nested menus, separators, mnemonic labels, accelerators, toggle/radio state, enabled/visible flags, revision/provenance, shortcut arrays, icon-name strings, icon-data bytes, and 64-bit properties are decoded at the transport/normalization boundary. The shared frontend model does not yet expose/render DBusMenu icon payloads, so icon presentation remains a separate UI task. Unsupported property types are omitted rather than converted to misleading text.

## Validation

The Session Bus fixtures cover:

- `GetLayout`, `AboutToShow`, `AboutToShowGroup`, `GetGroupProperties`, and `Event`;
- canonical X11 AppMenu Registrar lookup;
- layout/property/activation signals and their decoders;
- cache property updates, revision invalidation, subtree replacement, unknown-node recovery, and endpoint cleanup.

Run the provider tests under a session bus:

```bash
dbus-run-session -- cargo test --locked -p globalmenu-dbusmenu-provider
dbus-run-session -- cargo test --locked -p globalmenu-daemon dbusmenu
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

These tests validate the D-Bus protocol and daemon cache integration against mock services. They do not substitute for testing a real Qt/KDE or other DBusMenu-exporting application in a live Wayland/XWayland desktop. Only XWayland registrar discovery is currently automated; native Wayland discovery and real-app acceptance remain open.
