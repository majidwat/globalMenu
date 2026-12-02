# Compatibility matrix (research baseline)

Date: 2026-12-02  
This matrix combines research with the automated integration evidence listed below. “Fixture verified” means a controlled protocol/accessibility fixture passed; it does not imply broad compatibility with all applications using that toolkit.

## Menu source/provider matrix

| Source/provider | GTK | Qt6 | Electron/Chromium | Firefox | Wayland caveats | Status |
|---|---|---|---|---|---|
| `org.gtk.Menus` + `org.gtk.Actions` | GTK3/GTK4 native path when app exports GMenu and action groups | Not the typical Qt source | Not typical | Not typical | GTK export/path properties may require window/app metadata | Session-bus mock services and LibreOffice GTK VCL export-presence smoke passed; full menu/action semantics still app-specific |
| `com.canonical.dbusmenu` | Possible when app/module exports | Qt DBusMenu exporter fixture verified against Rust transport (Qt5); other app support varies | Possible only if built/configured to export | Possible only if app exports | Registrar and appmenu Wayland support are not universal; X11 window IDs cannot be assumed on Wayland | Session-bus mocks and a real Qt DBusMenu exporter fixture pass; automatic discovery is currently XWayland registrar-only |
| KDE `org_kde_kwin_appmenu` Wayland protocol | Not a GTK export path | Qt Wayland can expose DBusMenu address | N/A unless app uses integration | N/A | Compositor capability/version-dependent; protocol object only points to DBusMenu service/path | Protocol docs reviewed; no live tests |
| AT-SPI2 | GTK3 accessible menubar discovery, action activation, and Object/Cache event delivery verified in a controlled CI fixture | Potential accessibility tree/actions (Qt accessibility setup may be needed; no live Qt fixture yet) | Conditional, depends on accessibility flags and exposed tree | Conditional and may be lazy/reveal-dependent | Cross-toolkit, but tree may be incomplete or menus lazy; never infer native completeness | Live GTK3 fixture verifies PID-matched discovery, DoAction, event delivery, and safe action rejection after app exit; Qt/Electron/Firefox remain untested |
| Curated shortcuts / key synthesis | Not native menu extraction | Not native menu extraction | Not native menu extraction | Not native menu extraction | Requires deliberate opt-in; injection can be unreliable and security-sensitive | Existing plugin reference only; not planned as native provider |
| Window/session fallback actions | Shell/compositor actions | Shell/compositor actions | Shell/compositor actions | Shell/compositor actions | Compositor-specific action API; clearly separate from app menu | Feature design not yet defined |

## Window/focus tracking

| Tracker | Metadata/focus path | PID? | Target status |
|---|---|---|---|
| `zwlr_foreign_toplevel_management_unstable_v1` | title, app_id, activated/state, output, lifecycle | No PID in protocol | Preferred optional generic protocol; runtime advertisement/version unknown |
| Hyprland IPC | active-window events + window address and query data | Can be available in query/event payloads; confirm exact fields/version | Official docs reviewed; no runtime test |
| niri IPC | FocusedWindow/Windows and full-state event stream | Official IPC exposes window data; confirm PID fields/version | Official docs reviewed; no runtime test |
| Sway IPC | window focus/lifecycle event and query tree | Data availability depends on query/event shape; verify app identity mapping | Official docs reviewed; no runtime test |

## Shell integration

| Host/UI | Integration shape | Status |
|---|---|---|
| Noctalia plugin system | Luau entries: bar widget, panel, launcher provider, service, settings/manifest | Official plugin docs reviewed; API/runtime compatibility not tested |
| AmanCode22/global-menu | Existing Noctalia plugin API 26; Python D-Bus/Wayland daemon and Luau UI | README/manifest/source reviewed; not tested in our shell |
| yolo-labz/noctalia-appmenu | Rust AT-SPI bridge + Quickshell/QML plugin, niri-focused and explicitly not the separate Rust Noctalia shell | Architecture review; not a compatible drop-in |

## Automated integration evidence (2026-12-02)

- **GTK3 / AT-SPI:** `scripts/atspi-gtk-smoke.sh` launches a real GTK3 menubar under Xvfb and a session D-Bus. The Rust live test resolves the application by its verified PID, discovers an Action-capable menu item, invokes `DoAction`, checks an activation marker, observes a subsequent Object/Cache event, terminates the application, and verifies that a stale action is rejected. GTK Provider Validation run 46952433706 passed the initial live fixture. The follow-up assertions for post-activation event delivery and process-exit rejection passed in GTK Provider Validation run 46957175571.
- **Qt DBusMenu:** a real Qt5 `dbusmenu-qt` exporter fixture is compiled and queried by the Rust DBusMenu transport in CI. This validates the exporter/transport protocol path, not a complete desktop Qt application's menu UX.
- **LibreOffice GTK VCL:** CI launches LibreOffice Writer with GTK3 VCL and verifies that its GTK menu and per-window action interfaces are exported. This is export-presence evidence only; menu completeness, submenu behavior, state changes, and actual Rust-provider activation are not yet certified.
- **CI:** GTK Provider Validation run 46957175571 passed all four jobs: formatting/Clippy/workspace tests/docs, Qt exporter integration, LibreOffice GTK smoke, and the strengthened live GTK AT-SPI fixture. Rust CI run 46957175736 also passed formatting, Clippy, tests, docs, release build, artifact upload, Noctalia manifest/config validation, and Luau compilation.

## Application test plan (not yet fully run)

| Application | Toolkit/source hypothesis | Result |
|---|---|---|
| LibreOffice | GTK VCL menu/action export presence verified in CI; full menu completeness, submenus, state changes, and Rust-provider activation not tested | Export presence only; build-specific Qt path not tested |
| VSCodium | Electron/Chromium accessibility; menubar availability varies | Not tested |
| Firefox | Accessibility menus may be lazy/reveal-dependent; fallback may be required | Not tested |
| Anki | Qt6 AT-SPI likely path (verify) | Not tested |
| GIMP | GTK action/menu export path (verify) | Not tested |
| Okular | Qt6 AT-SPI likely path (verify) | Not tested |
| Telegram Desktop | Qt6/AT-SPI and app-specific menus (verify) | Not tested |
| Chromium/Chrome | Hamburger menu is not necessarily a native menubar | Not tested |

## Release policy for compatibility claims

Only upgrade an application/provider cell from “Potential” to “Verified” after recording:
- app name/version, toolkit/version, compositor/version, and session details;
- menu source actually selected and its provenance;
- full menu tree capture and a known activation test;
- focus/window matching result, including multi-window case;
- dynamic submenu and state-change result if supported;
- exact test procedure and logs (redact private data).

