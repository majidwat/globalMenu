# AT-SPI2 provider

The daemon registers an AT-SPI2 provider as a **fallback** after GTK exported
menus and DBusMenu. This is intentional: accessibility trees can expose useful
menu structure and actions, but they are not guaranteed to preserve every
native menu detail or even expose a complete menubar.

## Discovery and identity

The provider connects to the AT-SPI registry, enumerates registered application
roots, and resolves each application's D-Bus unique name to its Unix process ID
using `GetConnectionUnixProcessID`. It only accepts the root whose PID matches
the compositor's focused-window PID. A missing PID, unavailable registry, or
non-matching application produces no menu rather than a guessed match.

Traversal is bounded to 750 accessible objects and 10 levels. Null objects and
objects that disappear during traversal are skipped. The normalizer recognizes
menu bars, menus, menu items, check/radio items, and separators; unrelated
container roles are traversed without being exposed as fabricated menu entries.

## Model and activation

Snapshots use provider ID `atspi`, accessibility provenance, and **partial**
completeness. Labels, enabled/sensitive and showing state, check/radio state,
and exposed action keybindings are retained. Items without a verified AT-SPI
Action interface remain non-activatable. Action references contain the
application's unique AT-SPI bus name, object path, and native action index.

Before activation, the provider reconnects to AT-SPI, re-resolves the D-Bus
peer PID, re-reads the action list, checks the index, and invokes `DoAction`.
A stale object, PID mismatch, missing action, or provider refusal is returned
as an explicit error. Submenu opening uses a verified `open`/`show` action
when exposed and then refreshes the tree. Closing uses a verified `close`/`hide`/`collapse`
action when exposed; the close action reference is retained as opaque provider metadata.

## Arbitration and limitations

The daemon orders complete native GTK/DBusMenu snapshots ahead of AT-SPI.
AT-SPI snapshots are always partial so they cannot suppress a complete native
menu. This avoids presenting duplicate accessibility reconstructions when a
native provider is available.

AT-SPI event subscriptions and incremental cache updates are not yet enabled;
the daemon obtains a fresh accessibility tree on menu requests and submenu
expansion. Some toolkits omit menu roles, action interfaces, visibility state,
or keyboard bindings. No generic claim of full application menu coverage is
made. Live desktop validation against GTK and Qt applications still requires
a Linux session with an active accessibility bus.
