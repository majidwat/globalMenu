# Global Menu architecture (initial design)

Date: 2026-12-01  
Status: **Proposed baseline with an implemented backend/Noctalia preview; live desktop integration and automatic endpoint discovery remain open.**

## Current implementation snapshot (2026-12-02)

- Rust workspace contains the canonical model, versioned Unix-socket IPC, daemon dispatcher, GTK exported-menu adapter, DBusMenu adapter, and bounded AT-SPI diagnostic probe.
- The daemon registers GTK and DBusMenu providers, loads optional per-application endpoint mappings from XDG JSON configuration, and registers a Hyprland tracker when its session socket is available.
- Provider endpoints are keyed by exact application ID/window class; window-specific registrations override application defaults. When multiple providers match, a complete snapshot is preferred over a partial one.
- GTK and DBusMenu activation/submenu requests recheck current native item/action availability before dispatch. GTK parameterized GVariant targets are intentionally rejected until conversion is verified.
- The Rust CLI client is named globalmenuctl. The Noctalia API 54 plugin contains a bar widget, recursive menu panel, and focus-event service; it uses the CLI rather than connecting to D-Bus itself.
- Automatic registrar/GTK endpoint discovery, daemon event broadcasting, live cache updates from provider signals, a native AT-SPI menu provider, niri/Sway trackers, and live Noctalia/Hyprland/application tests are not implemented. CI checks Rust format/Clippy/tests/docs, release builds, manifest/config validity, and Luau syntax; CI is not a desktop runtime test.

## Goals and boundaries

- Independent backend engine that does not require Noctalia to perform menu acquisition.
- Noctalia plugin is presentation and user interaction only.
- Real application menu data/action references are preserved and provenance-tagged.
- Wayland-first window tracking; capability-based rather than compositor-name assumptions.
- Async event-driven work, bounded traversal and request timeouts; no busy polling.
- Optional providers can fail or be absent without taking down the service.

## Component boundaries

```mermaid
flowchart TD
  A[Applications] --> B[Menu provider adapters]
  B --> C[Normalized menu model]
  D[Wayland compositor] --> E[Window tracker adapters]
  E --> F[Focused window identity]
  F --> C
  C --> G[Backend daemon / IPC]
  G --> H[Noctalia plugin]
  H --> I[Bar widget]
  H --> J[Recursive menu panel]
  H --> K[Optional launcher HUD]
```

### Backend daemon

Responsibilities:
- connect to AT-SPI accessibility bus;
- discover accessible application/frame objects;
- traverse and normalize menu roles;
- resolve focused window to accessible frame, accounting for multi-window apps;
- invoke advertised accessible actions;
- later host independent GTK and DBusMenu providers;
- monitor window focus and menu changes;
- expose a versioned IPC contract to the plugin;
- manage caches, timeouts, subscriptions, reconnection, and logs.

The daemon should be headless, testable without shell UI, and start/stop independently.

### Provider adapter interface

Each provider should expose capability discovery, snapshot retrieval, change/event subscriptions where available, and typed activation. Providers must return source/provenance and confidence/completeness metadata. No provider should silently fabricate app-native menu entries.

Initial prototype provider: **AT-SPI2** (pure-Rust crate candidate) to validate cross-toolkit traversal/action and focus association. GTK GMenu and DBusMenu remain separately scoped providers to implement after prototype results and source-specific semantics are established.

### Window tracker

- Generic Wayland `zwlr_foreign_toplevel_management_unstable_v1` adapter when advertised.
- Optional compositor adapters (Hyprland, niri, Sway) only if generic metadata is insufficient for exact window-to-accessibility association.
- Focus events and snapshots are normalized into opaque window identities with app_id/title/state.
- Do not depend on PID from the foreign-toplevel protocol (it does not provide one).
- AT-SPI application/frame matching is a separate resolver and must detect ambiguity rather than select a random frame.

### Canonical menu model (draft)

Every item carries:
- source/provider identifier and provider-scoped stable item ID;
- kind: submenu, action item, separator, section/link (as supported);
- display label and optional description/icon;
- enabled/visible;
- check/radio state and group/target metadata;
- accelerator(s);
- children (recursive);
- typed action reference that is provider-specific and opaque to UI;
- provenance (native export/accessibility/fallback) and completeness flags.

Model serialization should be versioned. Avoid using display-label paths as action keys because labels can duplicate, change, localize, or be empty.

### IPC

Initial design direction: local user-session IPC with explicit protocol version, request IDs, typed request/reply/event messages, and no unauthenticated TCP. Prefer a local Unix socket with restrictive permissions and peer identity checks; assess Noctalia plugin's available IPC API and service lifecycle before choosing transport. Payloads should include snapshots and incremental updates, plus activation requests keyed by opaque IDs.

The UI must not receive direct D-Bus or Wayland provider details except display metadata and opaque action IDs.

### Noctalia plugin

Possible entries:
- bar widget to show application name and top-level menus;
- panel to render recursive menu and keyboard navigation;
- optional launcher provider for menu search/HUD;
- service entry to connect to backend and share state.

Use official plugin API. The plugin API version is selected after checking the exact target Noctalia version. A separate service process is likely required for D-Bus/Wayland operations; shell UI stays non-blocking.

### Provider discovery (not locked)

Candidate probe order for first prototype:
1. AT-SPI menubar (validate completeness and action semantics).
2. GTK exported `org.gtk.Menus` + `org.gtk.Actions` if it provides better dynamic/native data.
3. DBusMenu when a valid registered object is discovered.
4. Fallback actions, if explicitly enabled, kept in a distinct source and clearly labeled.

The order may change based on test results. A menu source should not be considered “complete” merely because it returns some items.

## Nonfunctional requirements

- Bound menu traversal depth and item count; use timeout and cancellation.
- No unbounded polling; events plus periodic reconciliation only where necessary.
- Cleanly unregister event listeners and close sockets on shutdown.
- Reconnect on accessibility bus or compositor disconnect with backoff.
- Keep provider-specific actions typed and stale-safe.
- Support Unicode, RTL labels, mnemonic normalization, duplicate labels, separators, toggle/radio items.
- Log enough for diagnostics but avoid logging menu item targets or sensitive app content by default.
- Unit-test normalized model and resolver; mock D-Bus and Wayland protocol at adapter boundaries.
- CI on main: fmt, Clippy, tests, docs, dependency/security checks.

## First implementation milestone

Build a Rust workspace with a dependency-light canonical model and tests first. Add AT-SPI prototype as the next milestone, rather than starting with the shell UI. No actual provider integration is claimed until runtime tests pass.
