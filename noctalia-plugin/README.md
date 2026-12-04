# Global Menu for Noctalia

This plugin renders the focused application's real native menu tree in the Noctalia bar (plugin version 0.2.0).

## Behavior

- The bar shows the actual top-level menu labels supplied by the Global Menu daemon.
- Clicking a label opens a native-style dropdown attached to that bar item.
- Submenus are navigated inside the dropdown; actions are sent to the daemon using the original menu item IDs.
- The dropdown preserves separators, disabled states, check/radio indicators, accelerators, and nested menu structure where the provider supplies them.

## Architecture

The Rust daemon and its DBusMenu, GTK, and AT-SPI providers remain the source of truth. The Noctalia service publishes the daemon snapshot through plugin state. The bar widget only renders top-level labels, while the attached panel renders the selected menu's real child tree.

No synthetic or hard-coded application menu entries are used by the dropdown.

## Requirements

- Noctalia v5.6.0 or newer (plugin API 54).
- globalmenuctl installed and available in the Noctalia process PATH.
- globalmenu-daemon running in the same user graphical session.

## Install

1. Build and install both Rust binaries as described in the repository README.
2. Start and enable the user daemon service.
3. Add this directory as a local plugin source in Noctalia's plugin manager.
4. Enable majidwat/globalmenu and add majidwat/globalmenu:menubar to the bar.
5. Reload the plugin source so Noctalia registers its attached dropdown panel.
