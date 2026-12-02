# Global Menu for Noctalia

This plugin is a thin presentation client. It does not invent menu entries or
perform native application actions itself; all menu data and activation requests
go through the Global Menu daemon using the `globalmenuctl` executable.

## Requirements

- Noctalia v5.6.0 or newer (`plugin_api = 54`, as declared by the current package).
- `globalmenuctl` installed and available in the Noctalia process `PATH`.
- `globalmenu-daemon` running in the same user graphical session.
- A configured GTK or DBusMenu endpoint for the active application's reported
  application key. See [the configuration example](../config/globalmenu.example.json).

## Install

1. Build and install both Rust binaries as described in the repository README.
2. Start and enable the user daemon service.
3. Add this directory as a local plugin source in Noctalia's plugin manager.
4. Enable `majidwat/globalmenu`.

The service refreshes the focused-window snapshot on startup and after resume.
The daemon's Hyprland event-socket monitor publishes focus/window-close events to
IPC, which the Noctalia service consumes through a persistent reconnecting stream. It also consumes daemon IPC events through a
persistent `globalmenuctl events` stream with automatic reconnect after daemon
disconnect: focus/menu/provider updates refresh the shared snapshot, and an
application `menu_activation_requested` event opens the panel unless it is already
open. The bar widget opens the menu
panel. The panel supports native actions and submenu expansion where the
configured provider supports them.

## Current limitations

- Endpoint configuration is explicit; automatic GTK/DBusMenu registrar discovery
  is not implemented.
- The daemon currently has a Hyprland window tracker only.
- GTK scalar parameterized actions support GVariant signatures `s`, `b`, `i`,
  `u`, `x`, `t`, and `d`; complex variants remain unsupported.
- DBusMenu layout/property and GTK action/menu structure signals trigger full
  matching-window snapshot refresh and IPC event broadcasting. Fine-grained cache
  delta application is not implemented yet.
- The plugin has not yet been exercised in a live Noctalia/Hyprland desktop
  session. Rust CI does not validate the Noctalia host API at runtime.
