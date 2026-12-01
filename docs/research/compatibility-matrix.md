# Compatibility matrix (research baseline)

Date: 2026-12-01  
This matrix is **research-only**. No target applications were launched and no menu action was tested. “Potential” means a documented source path exists, not verified compatibility.

## Menu source/provider matrix

| Source/provider | GTK | Qt6 | Electron/Chromium | Firefox | Wayland caveats | Status |
|---|---|---|---|---|---|
| `org.gtk.Menus` + `org.gtk.Actions` | Potential native path when app exports GMenu and action groups | Not the typical Qt source | Not typical | Not typical | GTK export/path properties may require window/app metadata; protocol needs fixtures | Documentation reviewed; no tests |
| `com.canonical.dbusmenu` | Possible when app/module exports | Possible if app exports/registers | Possible only if built/configured to export | Possible only if app exports | Registrar and appmenu Wayland support are not universal; X11 window IDs cannot be assumed on Wayland | Initial research; details unverified |
| KDE `org_kde_kwin_appmenu` Wayland protocol | Not a GTK export path | Qt Wayland can expose DBusMenu address | N/A unless app uses integration | N/A | Compositor capability/version-dependent; protocol object only points to DBusMenu service/path | Protocol docs reviewed; no live tests |
| AT-SPI2 | Potential accessibility tree/actions | Potential accessibility tree/actions (Qt accessibility setup may be needed) | Conditional, depends on accessibility flags and exposed tree | Conditional and may be lazy/reveal-dependent | Cross-toolkit, but tree may be incomplete or menus lazy; never infer native completeness | Docs/upstream review; no tests |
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

## Application test plan (not yet run)

| Application | Toolkit/source hypothesis | Result |
|---|---|---|
| LibreOffice | GTK/Qt/AT-SPI/DBusMenu varies by build | Not tested |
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

