# AmanCode22/global-menu reference review

Date: 2026-12-01  
Source reviewed: upstream README on main: https://raw.githubusercontent.com/AmanCode22/global-menu/main/README.md  
Plugin directory entry: https://noctalia.dev/plugins/community/global-menu

## Upstream architecture and feature inventory (README-level review)

- Noctalia plugin API requirement stated as API 26+.
- Python companion daemon handles D-Bus and Wayland operations; plugin UI is Luau.
- Window tracking uses `wlr_foreign_toplevel_management_unstable_v1`, intended to be compositor-agnostic where that protocol is supported.
- Menu-source priority documented as: `com.canonical.dbusmenu` registrar, `org.gtk.Menus`, curated shortcut mappings, then window/session fallback actions.
- Requirements include `python3-dbus`, `python3-gi`, and optionally `wtype` for synthesized keystrokes.
- Plugin includes menubar widget and popup, app/window controls, overflow handling, HUD/menu-HUD launcher providers, custom shortcut mappings, and IPC events.
- The README states the daemon/plugin loopback communication is local and uses an ephemeral localhost port; this claim was read from the README and not independently audited against source code.

## Implications for our project

1. **Noctalia integration API is now better scoped:** the plugin directory documents a widget entry, panel entry, service entry, and requirements. A real integration still requires reviewing manifest, runtime API declarations, and shell API version.
2. **Window tracking can be protocol-based:** the upstream project uses `wlr_foreign_toplevel_management_unstable_v1` rather than compositor-specific IPC. We should evaluate this as a possible window identity adapter and inspect protocol limitations/versioning.
3. **Provider priority is a useful baseline, not a final answer:** native DBusMenu and GTK menu model are prioritized; curated mappings/keystrokes and shell fallback are distinct lower-confidence sources. Our canonical model must keep provenance and confidence separate so fallback items are never misrepresented as native app menus.
4. **Resource/runtime tradeoff:** Python + D-Bus + GI is a working precedent but not automatically the best lightweight design for our Rust target. Evaluate daemon startup, dependencies, IPC, and maintenance cost rather than copying the stack.
5. **Existing feature scope is substantial:** popup navigation, keyboard navigation, overflow, HUD search, custom mappings, app controls, and menu state rendering are potential comparison points for our UI feature requirements.

## Risks and gaps

- This was a README/plugin-directory review only; the implementation source, manifest, daemon, provider adapters, tests, and runtime behavior have not been audited.
- README claims of broad compositor compatibility need version-specific protocol verification and live tests.
- Shortcut injection (`wtype`) is not native menu activation and should remain clearly identified as a fallback.
- The plugin's compatibility with the current Noctalia shell API must be verified against current API docs and manifest; README/API level alone is insufficient.

## Sources
- README: https://github.com/AmanCode22/global-menu
- Plugin registry page: https://noctalia.dev/plugins/community/global-menu
