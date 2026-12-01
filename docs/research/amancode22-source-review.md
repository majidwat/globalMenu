# AmanCode22 Global Menu — source-level review (initial)

Date: 2026-12-01  
Source branch inspected: `main` (tree SHA `d2ffa1c109552b7f31b85deb3f74ff23de922757`). This is a limited source review, not a full security or runtime audit.

## Repository shape

- Python daemon modules: `globalmenu_daemon.py`, `menureader.py`, `resolver.py`, `waybridge.py`, `fallback.py`, `shortcuts.py`, `menu_item.py`.
- Noctalia UI/launcher/service entries are Luau files under `entries/`.
- Plugin metadata and dependencies are in `plugin.toml`.
- Test harness exists as `daemon/test_daemon.py` and uses fake D-Bus objects; it ends with assertions and a success message. Tests were read but not executed.

## Technical observations

### Menu readers
- Separate DBusMenu and GTK menu readers normalize data into a shared tree model.
- DBusMenu reader connects to item/layout update signals and calls `GetLayout`; dynamic menu handling includes `AboutToShow`, `opened`, layout refresh, and `closed` events, with a documented Qt-specific caveat.
- GTK reader subscribes to `org.gtk.Menus.Changed`, tracks linked subscription groups using `Start`/`End`, recursively handles sections/submenus, and separately reads action-group state from `org.gtk.Actions`.
- Reader uses a two-second client timeout for DBus calls.
- Menu actions are mapped through keys/path and dispatched by the provider. The normalized model includes labels, enabled/visible, toggle state/type, accelerators, and children/separators.

### Window tracker
- `waybridge.py` implements a Wayland client for `zwlr_foreign_toplevel_management_unstable_v1` directly over a UNIX socket rather than calling compositor-specific CLI commands.
- It handles manager/toplevel events, activated state, titles/app IDs, and window states. The reader thread queues events and wakes the GLib main loop via a nonblocking pipe.
- It tracks activated windows, but the protocol does not provide PID; app/window matching therefore remains a separate resolver problem.

### Resolver
- Owns or adopts the `com.canonical.AppMenu.Registrar` and tracks registrations.
- Matches menu registrations to focused toplevel metadata using process identity tokens and `/proc` paths/cmdline. It can probe unregistered menubars on app DBus connections for certain apps.
- Includes negative-probe and discovered-menu caches with TTLs to reduce repeated bus work.
- The source contains fallback matching when only one registration exists and no toplevel tracking is available; this is a heuristic and should be treated as potentially ambiguous, not copied blindly.

### Daemon communication/security notes
- Companion daemon exposes a local HTTP command endpoint. The inspected handler requires a private token in `X-GlobalMenu-Token` and a loopback Host header, uses constant-time token comparison, and restricts POST to JSON at `/cmd`.
- The source-level review did not evaluate the full bind configuration, token lifecycle, input-size handling, filesystem permissions, process cleanup races, or dependency vulnerabilities. These need a dedicated audit if we adopt a similar IPC pattern.
- The daemon owns D-Bus and Wayland operations; UI entries communicate with it and render the normalized tree.
- The plugin relies on Python, `python3-dbus`, `python3-gi`; optional `wtype` is used for shortcut/key-synthesis fallback.

## Lessons and risks for our design

1. Reusing the same canonical menu tree across multiple provider adapters is practical.
2. Keep provider actions in typed source-specific payloads rather than storing only path strings that may collide or become stale.
3. GTK menu changes and action changes are separate signal streams; both need synchronization and subscriptions cleaned up.
4. A hand-written Wayland protocol client can reduce dependencies, but protocol parsing, version negotiation, socket/thread lifecycle, and malformed-message handling create maintenance risk. Prefer a maintained Rust Wayland binding unless a minimal client is justified and tested.
5. The foreign-toplevel protocol provides focus/window metadata but not PID. PID-to-app and app-to-window correlation needs an explicit strategy and ambiguity safeguards.
6. Curated shortcut mappings and injected keystrokes are not equivalent to native menu retrieval/activation. Keep them clearly separate from the native source and optionally disabled by default.
7. For our Rust-first project, compare native Rust D-Bus/Wayland dependencies against this Python+GI stack on startup cost, memory, dependency burden, maintainability, and feature coverage before deciding.

## Files inspected

- `daemon/menureader.py`
- `daemon/waybridge.py`
- `daemon/resolver.py`
- `daemon/globalmenu_daemon.py` (selected request handling, resolver flow, lifecycle)
- `daemon/fallback.py`
- `daemon/shortcuts.py`
- `daemon/menu_item.py`
- `daemon/test_daemon.py` (read, not run)
- `plugin.toml`
- `README.md`

## Upstream links

- Source: https://github.com/AmanCode22/global-menu
- Menu reader: https://github.com/AmanCode22/global-menu/blob/main/daemon/menureader.py
- Wayland bridge: https://github.com/AmanCode22/global-menu/blob/main/daemon/waybridge.py
- Resolver: https://github.com/AmanCode22/global-menu/blob/main/daemon/resolver.py
- Plugin manifest: https://github.com/AmanCode22/global-menu/blob/main/plugin.toml
