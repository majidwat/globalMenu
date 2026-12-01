# Qt 6 / Wayland AppMenu research

Date: 2026-12-01  
Status: Protocol documentation reviewed; implementation/runtime compatibility still untested.

## Findings

Qt Wayland documentation references the KDE Wayland DBus Menu Protocol ("appmenu.xml"). The KDE protocol connects a Wayland surface to an exported `com.canonical.dbusmenu` service/object path. The appmenu object receives a DBus service name and object path via `set_address`; this lets a compositor-side client locate the app's DBusMenu object without relying on X11 window properties.

The protocol is not universal Wayland core functionality. Its presence and implementation are compositor-specific, so runtime protocol discovery and version negotiation are required. The protocol is documented at version 2 in the Wayland Explorer, and upstream XML defines manager and appmenu interfaces.

The protocol directory's compatibility table lists several compositor implementations, including Hyprland and niri at the versions shown on the page. These are third-party compatibility listings and should be confirmed against the project's exact release and runtime protocol advertisement before being treated as guaranteed support.

## Implementation implications

- Qt menu acquisition on Wayland should first be tested through the KDE appmenu protocol path where advertised by the compositor.
- The appmenu Wayland protocol only provides an address to a DBus menu object; actual menu retrieval/action dispatch still uses DBusMenu.
- Do not use X11 window IDs or X properties as the Wayland window identity mechanism.
- Implement protocol discovery as a capability, not a hardcoded compositor-name check.
- If protocol is absent, mark Qt menubar extraction as unsupported for that window/provider path unless another verified source (such as AT-SPI) succeeds.
- Maintain per-window/menu-address association and handle address changes, focus changes, stale DBus owners, and app exits.
- No Qt application was launched and no live protocol handshake has been tested; this remains documentation-level evidence only.

## Sources

- Qt documentation, KDE Wayland DBus Menu Protocol: https://doc.qt.io/qt-6/qtwaylandcompositor-attribution-appmenu.html
- KDE protocol XML: https://github.com/KDE/plasma-wayland-protocols/blob/master/src/protocols/appmenu.xml
- Wayland Explorer protocol description and compositor support table: https://wayland.app/protocols/kde-appmenu
- Qt Wayland overview: https://doc.qt.io/qt-6/wayland-and-qt.html

## Verification still needed

- Inspect exact protocol XML and message lifecycle in detail.
- Check compositor versions installed by the target user and confirm advertised protocol availability.
- Test at least one Qt6 application under Hyprland and niri, recording protocol availability and menu data.
- Compare AT-SPI fallback behavior when KDE appmenu is unavailable.
