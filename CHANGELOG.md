# Changelog

All notable changes to Global Menu are recorded here. This project is still a
development preview; entries describe implemented code and CI coverage, not a
claim of broad desktop runtime compatibility.

## 0.1.0 — 2026-12-02 (development preview)

### Added
- Provider-independent Rust menu, window identity, lifecycle, provenance, and IPC models.
- GTK exported-menu and DBusMenu normalization and D-Bus transport adapters.
- GTK XWayland window-property discovery, native-Wayland GApplication application-wide discovery, and PID-verified X11 AppMenu Registrar lookup for DBusMenu.
- AT-SPI fallback provider with PID-matched bounded traversal, native action revalidation, Object/Cache monitoring, and reconnect-triggered snapshot refresh.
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
- GTK menu changes and DBusMenu property/layout notifications update provider
  caches incrementally with bounded invalidation and full-resync fallback.
- The Noctalia service consumes a reconnecting IPC event stream and refreshes
  the focused menu after focus, provider, or menu updates.
- The Noctalia panel shows disabled/check/radio states, accelerators, provider
  provenance/completeness, async submenu loading, and daemon errors.

### Known limitations
- The release is a development preview, not a fully certified desktop product.
- GTK automatic discovery supports PID-verified XWayland window properties and the native-Wayland GApplication application-wide convention. Native-Wayland DBusMenu has no standard registrar and needs explicit endpoint configuration.
- GTK action targets support common scalar and composite GVariant signatures; unsupported signatures fail explicitly rather than being coerced.
- AT-SPI is a partial fallback. Its live GTK fixture validates discovery, action activation, event delivery, registry restart recovery, and stale-action rejection; a live Qt AT-SPI fixture and broad application compatibility remain unverified.
- Hyprland is the only implemented compositor tracker. niri/Sway adapters are not included.
- End-to-end Noctalia/Hyprland focus switching, multi-window behavior, and interactive menu actions still require acceptance testing in a real desktop session.
- LibreOffice CI verifies GTK VCL export presence, not full menu completeness or Rust-provider activation.
