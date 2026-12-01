
## AT-SPI — initial primary-source review

AT-SPI2 is a D-Bus accessibility protocol. Accessible objects expose tree navigation (child count/child lookup, parent, role, name, state, attributes) and may implement interfaces such as Action, Component, Selection, Text, and Value. Action supports enumerating actions and invoking a selected action; the accessible tree is not a guarantee of native menu completeness. The AT-SPI event system provides notifications, so a client should subscribe to relevant events and use bounded traversal rather than repeatedly scanning the full tree.

The Rust `atspi` crate (current docs surfaced as 0.30) includes typed interface representations and event modules; its APIs are asynchronous and should be evaluated alongside `zbus` and the crate's compatibility/maintenance status. No code prototype has yet been run.

**Design implication:** AT-SPI provider should filter by menu/menu-item roles and action capability, retain accessibility-derived provenance, support event-driven invalidation, apply traversal/time budgets, and avoid treating the accessibility tree as a complete authoritative menubar when GTK/DBusMenu data exists.

**Verified references:**
- AT-SPI2 official docs/index: https://docs.gtk.org/atspi2/index.html
- Accessible object and supported interfaces: https://docs.gtk.org/atspi2/class.Accessible.html
- AT-SPI2 protocol overview: https://wiki.freedesktop.org/Accessibility/AT-SPI2/
- Rust `atspi` interface enum: https://docs.rs/atspi/latest/atspi/enum.Interface.html
- Rust `atspi` events module: https://docs.rs/atspi/latest/atspi/events/index.html
- AT-SPI stack architecture: https://gnome.pages.gitlab.gnome.org/at-spi2-core/devel-docs/architecture.html
