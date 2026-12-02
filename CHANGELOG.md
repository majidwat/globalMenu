# Changelog

All notable changes to Global Menu are recorded here. This project is still a
development preview; entries describe implemented code and CI coverage, not a
claim of broad desktop runtime compatibility.

## 0.1.0 — 2026-12-02 (development preview)

### Added
- Provider-independent Rust menu, window identity, lifecycle, provenance, and IPC models.
- GTK exported-menu and DBusMenu normalization and D-Bus transport adapters.
- Daemon dispatcher with provider registration, snapshot validation/caching,
  provider-scoped activation, submenu expansion, and complete-over-partial
  provider arbitration.
- Optional per-application GTK/DBusMenu endpoint configuration from a bounded
  XDG JSON file, with window-specific endpoint overrides.
- Hyprland active-window/window-list tracker with bounded replies, socket-path
  validation, and graceful SIGINT/SIGTERM shutdown.
- globalmenuctl CLI with bounded/versioned IPC frames, request timeouts, status,
  focused-window, snapshot, menu, activation, and submenu commands.
- Noctalia API 54 widget, recursive menu panel, and focus-event service.
- User systemd service unit, example endpoint config, GPL-3.0-or-later license,
  and Linux x86_64 CI release artifacts.

### Changed
- Provider activation and submenu expansion recheck current native item state
  before dispatch.
- The Noctalia panel shows disabled/check/radio states, accelerators, provider
  provenance/completeness, async submenu loading, and daemon errors.

### Known limitations
- Automatic GTK/DBusMenu endpoint discovery and registrar integration are not
  implemented; endpoint bus names and object paths must be configured manually.
- AT-SPI is a bounded diagnostic probe, not yet a menu provider.
- GTK actions requiring GVariant parameters are not activated.
- Provider signal-to-cache updates and daemon event broadcasting are not wired.
- Only Hyprland has a window tracker; niri/Sway and other compositors are not
  implemented.
- Live GTK/DBusMenu/Hyprland/Noctalia desktop testing has not yet been performed.
