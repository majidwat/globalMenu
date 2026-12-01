# Wayland window/focus tracking research

Date: 2026-12-01  
Status: Protocol survey; runtime support and identity correlation still need validation.

## wlr-foreign-toplevel-management

The unstable `zwlr_foreign_toplevel_manager_v1` protocol is designed for taskbars/docks and enumerates toplevel windows. A handle can report title, app_id, state, outputs, close lifecycle, and parent relationships (version 3). The state array includes the activated state; that can identify the currently activated/focused toplevel as exposed by the compositor. The protocol is not Wayland core, so a client must discover it and handle absence/version differences.

This protocol can provide:
- compositor-visible toplevel handles (one per window, not one per application);
- title and app_id changes;
- activated/maximized/minimized/fullscreen state;
- output enter/leave and parent changes;
- closed lifecycle;
- requests such as activate/close/minimize/maximize/fullscreen (requests are not guaranteed to succeed).

It does **not** directly provide an application PID in the described protocol. If AT-SPI association needs a PID, correlation must use another verified source or matching strategy, with ambiguity and failure represented explicitly.

## Implications

- Prefer a generic Wayland protocol adapter when `wlr_foreign_toplevel_management` is advertised; do not hardcode `hyprctl`, `niri msg`, or `swaymsg` as the only mechanism.
- Store window handles separately from application identity; multiple windows can belong to one application and share app_id.
- Treat activated-state updates as the focus signal and process them promptly; compositor state and event delivery should be validated in tests.
- Preserve title/app_id as metadata but do not assume either is globally unique.
- Handle protocol absence, version mismatch, compositor restarts, stale handles, and window closure.
- Menu extraction and window tracking must remain separate interfaces so another adapter can be added if a compositor lacks this protocol.

## Sources

- wlr protocol XML: https://github.com/swaywm/wlr-protocols/blob/master/unstable/wlr-foreign-toplevel-management-unstable-v1.xml
- Wayland Explorer: https://wayland.app/protocols/wlr-foreign-toplevel-management-unstable-v1
- niri focused-vs-active semantics (focus may be lost to layer-shell surfaces): https://niri-wm.github.io/niri/Configuration%3A-Window-Rules.html

## Remaining verification

- Check protocol advertisement/version on Hyprland, niri, and Sway releases relevant to target users.
- Verify whether activated state maps to keyboard focus consistently on each compositor.
- Prototype app/window identity correlation with AT-SPI bus PID and multiple windows sharing PID.
- Compare optional compositor IPC adapters only where protocol information is insufficient.
