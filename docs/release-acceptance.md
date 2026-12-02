# Release acceptance — real Hyprland / Noctalia session

This checklist is intentionally separate from CI. CI validates protocol fixtures and Linux binaries, but it cannot certify the user's actual Hyprland, Noctalia, Qt, GTK, and application versions. Do not publish a stable release until this checklist has been completed on a real desktop session.

## Environment record

Record these values with the test result:

- Distribution and version
- Kernel and architecture
- Hyprland version
- Noctalia Shell version and plugin API version
- GTK 3 / GTK 4 versions
- Qt 5 / Qt 6 versions
- Application names and exact versions tested
- Whether each test application runs on native Wayland or XWayland

## Daemon and IPC

1. Install the preview daemon and user service using the instructions in [the installation guide](../README.md#build-and-install-the-daemon).
2. Start the user service and confirm it stays active:
   `systemctl --user enable --now globalmenu-daemon.service`
   `systemctl --user status globalmenu-daemon.service`
3. Run `globalmenuctl status` and `globalmenuctl focused`; confirm valid JSON responses and that the focused window matches Hyprland.
4. Run `globalmenuctl snapshot`; confirm no menu is fabricated when the focused application exports no supported menu.
5. Switch focus between two windows, close the focused application, and restart the daemon. Confirm focus/menu events update and stale actions are rejected.

## GTK

### XWayland

1. Launch a GTK application with an exported application menu.
2. Run `scripts/gtk-live-check.sh --active`.
3. Run `globalmenuctl snapshot` and verify the menu belongs to the focused window PID.
4. Activate a harmless menu item, open/close a dynamic submenu, and change a check/radio item.
5. Repeat with at least one GTK 3 and one GTK 4 application where available.

The live check confirms D-Bus export presence only; menu correctness and action behavior must be checked through the daemon and Noctalia UI.

### Native Wayland

1. Launch a GTK application that exports its GApplication menu and action group.
2. Confirm application-wide menu discovery works.
3. Confirm the UI does not claim per-window actions where the native export does not provide them.

## Qt / DBusMenu

1. Launch a Qt application known to export DBusMenu through the X11 AppMenu Registrar.
2. Confirm focused XWayland window discovery resolves the expected service and object path.
3. Verify root layout, lazy submenu population, QAction activation, enabled/visible state, and check/radio state.
4. Close the application and confirm its endpoint, signal monitor, and cached menu are removed.
5. Record native-Wayland Qt behavior separately; do not infer support from XWayland tests.

## AT-SPI fallback

1. Use an application that exposes an accessible menubar and Action interface.
2. Confirm PID-matched discovery and partial-completeness arbitration: a native GTK/DBusMenu export must win when present.
3. Activate an accessible item and verify the real application action.
4. Restart the accessibility registry while the application remains open; confirm the monitor reconnects and the menu is rediscovered.
5. Close the application and confirm stale AT-SPI action references are rejected.

## Noctalia UI acceptance

1. Load the plugin through the supported Noctalia plugin manager/local plugin mechanism.
2. Confirm the panel opens through the Noctalia menu activation request.
3. Confirm the active application's real menu is rendered with nested sections, enabled/disabled states, icons, shortcuts, and toggles as provided by the source.
4. Verify mouse and keyboard navigation, action activation, submenu open/close, and focus switching between applications.
5. Verify menu updates appear while the panel is open and that no stale menu remains after the application exits.
6. Check Noctalia logs for plugin API errors, Luau runtime errors, and IPC reconnect loops.

## Resource and lifecycle acceptance

- Leave the daemon idle for at least 10 minutes with no menu open; record resident memory and CPU.
- Switch focus repeatedly and open/close menus; check that D-Bus subscriptions and worker threads do not accumulate.
- Restart the daemon and Noctalia independently; confirm clean recovery.
- Confirm the daemon does not spawn persistent polling processes and that event subscriptions are released on shutdown.

## Release gate

A stable release is blocked until all of the following are true:

- [ ] Daemon/IPC commands work in the real user session.
- [ ] GTK XWayland and native-Wayland cases have been tested and limitations recorded.
- [ ] At least one real Qt DBusMenu application has passed the interactive checks.
- [ ] AT-SPI fallback has passed the live accessibility checks.
- [ ] Noctalia UI behavior, focus changes, and action activation have passed.
- [ ] Resource/lifecycle checks have been recorded.
- [ ] Exact versions, test logs, and any remaining compatibility limitations are attached to the release record.

Do not mark a provider or application as supported based only on a mock fixture, exporter-presence check, or successful compilation.
