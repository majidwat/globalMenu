# Protocol survey (initial research)

Date: 2026-12-01  
Status: Initial evidence-based survey; further primary-source verification and implementation experiments required.

## GTK menus and actions

GTK applications may expose menu models using `org.gtk.Menus` and action groups through `org.gtk.Actions`. Menus contain references to actions by name (commonly `app.` and `win.` prefixes); action names themselves are resolved through the corresponding exported action group. The GTK menu interface supports menu discovery, linking menus/submenus, and change notification. Subscription groups exist because menus can be large or dynamic.

**Design implication:** Keep GTK menu-model retrieval and action dispatch as separate provider operations. Preserve action namespace (application vs window) and targets. Treat menu IDs and action names as source-scoped rather than globally unique.

## DBusMenu

DBusMenu is a distinct protocol from GTK's `org.gtk.Menus`. Its common global-menu path uses a registrar (`com.canonical.AppMenu.Registrar`) and per-application exported menu objects. Research references describe layout/property retrieval, `AboutToShow` for dynamic menu preparation, `Event` for activation, and layout/property update signals. This initial survey has not verified current protocol version details or Wayland registration conditions; these remain open tasks.

**Design implication:** Implement DBusMenu as a separate provider. Do not treat registrar/window IDs as portable Wayland identities without validating the registration source and PID/bus ownership.

## AT-SPI

AT-SPI provides an accessibility tree and interfaces for accessible roles, actions, state, and event notifications. It can provide menus when a dedicated menu-export protocol is absent, but accessible trees are not guaranteed to expose every lazy or popover menu. Accessibility fallback should be bounded and event-driven where possible; avoid indiscriminate full-tree polling.

## AT-SPI — initial primary-source review

AT-SPI2 is a D-Bus accessibility protocol. Accessible objects expose tree navigation (child count/child lookup, parent, role, name, state, attributes) and may implement interfaces such as Action, Component, Selection, Text, and Value. Action supports enumerating actions and invoking a selected action; the accessible tree is not a guarantee of native menu completeness. The AT-SPI event system provides notifications, so a client should subscribe to relevant events and use bounded traversal rather than repeatedly scanning the full tree.

The Rust `atspi` crate (current docs surfaced as 0.30) includes typed interface representations and event modules; its APIs are asynchronous and should be evaluated alongside `zbus` and the crate's compatibility/maintenance status. No code prototype has yet been run.

**Design implication:** AT-SPI provider should filter by menu/menu-item roles and action capability, retain accessibility-derived provenance, support event-driven invalidation, apply traversal/time budgets, and avoid treating the accessibility tree as a complete authoritative menubar when GTK/DBusMenu data exists.

## Qt / compositor / shell compatibility

Initial sources show historical Qt global-menu integration using DBusMenu and window properties on X11. A modern Wayland-only implementation cannot assume those X11 window IDs or properties exist. Compositor-specific window tracking must be adapter-based, with capabilities explicitly documented. Hyprland, niri, and Sway IPC and protocol availability are not yet verified in this survey.

## Initial provider strategy (not yet a final ADR)

1. Probe for native exported menu models where supported (GTK `org.gtk.Menus`).
2. Probe DBusMenu independently and use it only when a valid registration/object path is discovered.
3. Consider AT-SPI as a separately bounded fallback for accessible menu objects/actions.
4. Never fabricate a native menu tree from guessed action names or generic keyboard shortcuts. Any heuristic/shortcut fallback must be labeled as a fallback and kept out of the verified native-menu model.
5. Keep acquisition providers, app/window identity, IPC, and shell UI separate.

## Research references

- GLib/GApplication D-Bus API and `org.gtk.Menus` / `org.gtk.Actions`: https://wiki.gnome.org/Projects/GLib/GApplication/DBusAPI
- GTK4 `set_menubar`: https://gnome.pages.gitlab.gnome.org/gtk/gtk4/method.Application.set_menubar.html
- Waydriver Rust GAction module (reference implementation/API context): https://docs.rs/waydriver/latest/waydriver/gaction/index.html
- helloSystem global menu notes (protocol distinction and legacy integration): https://hellosystem.github.io/docs/developer/menu
- Noctalia appmenu DBusMenu architecture (explicitly marked historical; AT-SPI substrate noted in upstream doc): https://github.com/yolo-labz/noctalia-appmenu/blob/main/docs/architecture/dbusmenu.md
- Debian Plasma gmenu-dbusmenu-proxy implementation reference: https://sources.debian.org/src/plasma-workspace/4%3A5.20.5-6%2Bdeb11u1/gmenu-dbusmenu-proxy/window.cpp
- AT-SPI2 official docs/index: https://docs.gtk.org/atspi2/index.html
- Accessible object and supported interfaces: https://docs.gtk.org/atspi2/class.Accessible.html
- AT-SPI2 protocol overview: https://wiki.freedesktop.org/Accessibility/AT-SPI2/
- Rust `atspi` interface enum: https://docs.rs/atspi/latest/atspi/enum.Interface.html
- Rust `atspi` events module: https://docs.rs/atspi/latest/atspi/events/index.html
- AT-SPI stack architecture: https://gnome.pages.gitlab.gnome.org/at-spi2-core/devel-docs/architecture.html

## Confidence / gaps

- GTK protocol separation and action namespaces: supported by cited GLib/GTK references; still needs protocol fixtures.
- DBusMenu distinctness and its global-menu registrar use: supported by cited documentation; exact protocol details/version compatibility remain to be checked.
- AT-SPI role/action/event model: supported by official docs; crate-level API and prototype remain unverified.
- Qt 6 on Wayland: not established.
- Hyprland/niri/Sway active-window adapter details: not established.
- Noctalia current plugin API and AmanCode22 source comparison: not yet performed.
