# Upstream Noctalia AppMenu implementation review

Date: 2026-12-01  
Scope: Read-only review of the upstream project README and AT-SPI architecture notes. This is a reference, not a certification of the upstream claims.

Upstream repository: https://github.com/yolo-labz/noctalia-appmenu  
Reviewed README: https://raw.githubusercontent.com/yolo-labz/noctalia-appmenu/main/README.md  
AT-SPI architecture note: https://raw.githubusercontent.com/yolo-labz/noctalia-appmenu/main/docs/architecture/atspi.md

## Key architecture

The project separates three pieces:
- AT-SPI accessibility bus infrastructure.
- Rust bridge daemon, which tracks focus, resolves the application/window, extracts the accessible menubar and publishes an active snapshot.
- Quickshell/QML plugin that renders the snapshot and forwards activation requests.

The README states this plugin targets the Quickshell/QML Noctalia host and niri; it does not claim compatibility with the separate Rust Noctalia shell. This is a critical distinction for our target. Our frontend must be based on the actual Noctalia plugin API available for the user's target shell/version, not assume this project's QML plugin can be reused.

## Lessons worth testing in our own implementation

1. **AT-SPI can be a strong cross-toolkit menu source.** Upstream documents Qt accessibility startup with `QT_ACCESSIBILITY=1` and GTK accessibility export, but actual availability must be tested per application/version.
2. **Focused window matters.** PID-level association can select the wrong menubar when an application has multiple top-level windows. Window/frame identity and title are useful secondary selectors, but titles may not be unique; investigate stronger identifiers if available.
3. **Bounded traversal.** Upstream uses a maximum traversal depth and learned skip outcomes for apps without a menubar to avoid repeated expensive walks. Treat these as candidate optimization patterns, not copy-paste requirements.
4. **No native menu does not mean inventing one.** Upstream distinguishes native AT-SPI menus from desktop/window action fallback. Our model should distinguish source/provenance and never label fallback actions as an application's native menubar.
5. **DBusMenu limitations on Wayland are compositor-dependent.** The upstream historical document says its Qt6/niri registrar approach did not work because the compositor did not implement the KDE appmenu manager protocol. This reinforces capability discovery rather than a universal assumption.
6. **Bridge/UI separation.** A stable daemon snapshot/proxy allows the UI to remain a renderer and avoids toolkit/protocol acquisition logic in QML.

## Caveats from this review

- Upstream compatibility tables and runtime claims are based on their recorded app/toolkit versions. They are not independently reproduced here.
- Their fallback includes niri-specific window actions. Those are not automatically portable to Hyprland, Sway, or Noctalia.
- The upstream project and our intended project have different shell/host targets; do not assume plugin code or integration conventions match.
- No local Linux runtime test, compilation, or menu activation test was performed during this review.

## Architectural recommendation (still provisional)

Investigate AT-SPI as a primary cross-toolkit provider in the first prototype, while keeping GTK native export and DBusMenu as independently discoverable providers/alternatives. Do not select provider priority until tests establish real menu completeness, action behavior, focus/window association, performance, and failure recovery on target applications.

## Reviewed files
- README.md (project scope, compatibility, installation and caveats)
- docs/architecture/atspi.md (AT-SPI topology, tree walk, action activation, focus matching, bounded traversal)
- docs/architecture/dbusmenu.md (historical DBusMenu approach and limitations)
