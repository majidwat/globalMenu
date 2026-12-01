# Technology decisions (draft)

Date: 2026-12-01  
Status: **Draft — no implementation decision approved yet**

## Requirements
- Linux/Wayland first; initial integration target is Noctalia Shell on Hyprland.
- The acquisition engine must not depend on Noctalia's UI.
- Preserve real menu data, nested menus, actions, targets, state, and updates where a provider actually exports them.
- No fake or guessed items in the native-menu representation.
- Use small, focused components and justify dependencies.

## Candidate boundaries
- **Provider adapters:** GTK exported menu model/actions, DBusMenu, AT-SPI.
- **Window/application identity:** abstract interface; compositor adapters supply active-window information and capability gaps.
- **Core model:** normalized menu nodes and action references while retaining provider-specific metadata.
- **IPC:** versioned contract between daemon and shell plugin.
- **Frontend:** Noctalia plugin only renders and sends requests; it does not discover application menus.

## Tentative exploration
Rust is the likely implementation language. Candidate tools include zbus for D-Bus, the atspi Rust crate for accessibility, Wayland protocol bindings for compositor-specific needs, serde for IPC/model serialization, and tracing for diagnostics. These are candidates, not locked dependencies; API maintenance, version compatibility, and resource overhead must be evaluated before workspace initialization.

## Decisions pending
- Provider priority and exact discovery strategy.
- GTK interface version handling and subscriptions.
- DBusMenu protocol version/features and registrar discovery.
- AT-SPI scope, timeout/budget, and duplicate-source resolution.
- Window identity strategy for Hyprland and whether niri/Sway are in initial scope.
- IPC transport and versioning.
- Daemon packaging/service model.

## Decision rule
A decision becomes final only after primary-source review, a small prototype or test where practical, and documentation of trade-offs. Do not lock dependencies based solely on this draft.
