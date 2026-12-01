# Technology decisions

Date: 2026-12-01  
Status: **Proposed baseline — implementation validation required**

## Requirements
- Linux/Wayland first; initial integration target is Noctalia Shell on Hyprland.
- The acquisition engine must not depend on Noctalia's UI.
- Preserve real menu data, nested menus, actions, targets, state, and updates where a provider actually exports them.
- No fake or guessed items in the native-menu representation.
- Use small, focused components and justify dependencies.

## Decision 1 — Rust backend, separate shell plugin

**Proposed:** Rust backend/service with provider adapters; Noctalia plugin in Luau for presentation. Do not patch Noctalia core or fork the shell for initial integration.

**Rationale:** Backend should be independently testable and event-driven. Rust aligns with user's lightweight/performance goal and permits typed model/IPC. Noctalia plugin system supports widget, panel, launcher-provider and service entry types. This boundary is documented in `docs/architecture/architecture.md`.

**Validation required:** measure startup/memory and verify the exact Noctalia API/runtime version.

## Decision 2 — AT-SPI is the first prototype provider, not the locked universal source

**Proposed:** Start with AT-SPI2 because it is cross-toolkit and has a maintained pure-Rust asynchronous crate using zbus. Prototype the tree/action flow and test Qt6 + GTK. GTK `org.gtk.Menus`/`org.gtk.Actions` and DBusMenu remain separate provider adapters and may supersede AT-SPI for completeness or dynamic menus.

**Rationale:** Research and upstream implementation notes show AT-SPI can provide menubars/actions across toolkits, while DBusMenu registrar paths are compositor-dependent. But AT-SPI trees can be partial or lazy, so provider priority must be test-driven.

## Decision 3 — Capability-based window tracking

**Proposed:** First attempt `zwlr_foreign_toplevel_management_unstable_v1` when advertised. Implement optional Hyprland/niri/Sway adapters only where extra identity (PID or exact focused window) is needed and the generic protocol is insufficient.

**Rationale:** Avoid compositor-specific IPC as the default. Foreign-toplevel gives app_id/title/activated/state/output/lifecycle but does not directly give PID. The resolver must be ambiguity-aware and support multiple windows per app.

## Decision 4 — Versioned local IPC

**Proposed:** Local Unix-domain socket with protocol version, request/reply IDs, typed events, opaque menu/action IDs, and restrictive permissions/peer checks. Avoid local HTTP/TCP unless host/plugin constraints prove it necessary.

**Rationale:** Local IPC reduces exposure and supports daemon/UI separation. Transport remains to be validated against plugin host capabilities and service lifecycle.

## Candidate crates (not pinned yet)

- `atspi`: AT-SPI2 accessibility provider.
- `zbus`: D-Bus client/service and potential DBusMenu/IPC implementation.
- `wayland-client` and generated protocol bindings: generic foreign-toplevel client if needed.
- `serde` / `serde_json`: normalized model and IPC serialization.
- `tokio`: async runtime if compatible with selected atspi feature set.
- `tracing`: structured diagnostics, with sensitive content omitted by default.

No dependencies are pinned until a workspace prototype compiles and crate feature sets are reviewed.

## Decisions still pending
- Provider priority and exact discovery strategy.
- GTK interface version handling and subscriptions.
- DBusMenu protocol version/features and registrar discovery.
- AT-SPI traversal limits, timeouts, lazy menus, multi-window matching, and action semantics.
- Generic Wayland protocol availability and whether optional compositor adapters are necessary.
- Exact Noctalia plugin API and service lifecycle.
- IPC schema and daemon packaging.

## Decision rule
A decision becomes final only after primary-source review, a small prototype or test where practical, and documentation of trade-offs. Do not lock dependencies based solely on this proposed baseline.
