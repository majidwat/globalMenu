# Global Menu for Noctalia

This plugin is a thin presentation client. It does not invent menu entries or
perform native application actions itself; all menu data and activation requests
go through the Global Menu daemon using the `globalmenuctl` executable.

## Requirements

- Noctalia v5.6.0 or newer (`plugin_api = 54`, as declared by the current package).
- `globalmenuctl` installed and available in the Noctalia process `PATH`.
- `globalmenu-daemon` running in the same user graphical session.
- A GTK export discoverable through PID-verified XWayland window properties or the documented native-Wayland GApplication application-wide convention; or a DBusMenu endpoint discoverable through the X11 AppMenu Registrar / explicit configuration. Native-Wayland DBusMenu endpoints still require explicit mapping. See [the configuration example](../config/globalmenu.example.json).

## Install

1. Build and install both Rust binaries as described in the repository README.
2. Start and enable the user daemon service.
3. Add this directory as a local plugin source in Noctalia's plugin manager.
4. Enable `majidwat/globalmenu`.

The service refreshes the focused-window snapshot on startup and after resume.
It consumes daemon IPC events through a persistent `globalmenuctl events` stream:
focus/menu/provider updates refresh the shared snapshot, and window changes clear
stale menu navigation. The bar widget renders the focused application's native
top-level menu labels directly in the bar. Selecting a submenu drills into its
children in the same bar row; no separate menu panel is used.

## Current limitations

- Automatic discovery is capability-limited: GTK XWayland properties and GTK GApplication application-wide fallback are implemented; DBusMenu XWayland discovery uses the canonical AppMenu Registrar. Native-Wayland DBusMenu has no standard registrar and requires explicit configuration.
- The daemon currently has a Hyprland window tracker only; niri/Sway adapters are not included.
- GTK parameterized actions support scalar signatures `s`, `b`, `i`, `u`, `x`, `t`, and `d`, common primitive arrays, selected dictionaries, and tuples. Unsupported GVariant signatures are rejected explicitly.
- GTK menu `Changed` deltas and DBusMenu property/subtree updates are applied to provider caches with invalidation/full-resync fallback. The Noctalia service refreshes the matching-window snapshot through IPC events; the AT-SPI fallback intentionally refreshes a bounded full tree.
- The plugin has not yet been exercised in a live Noctalia/Hyprland desktop session. CI validates Luau syntax and the manifest, not runtime host API behavior.
