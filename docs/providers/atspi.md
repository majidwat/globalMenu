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

Each focused-window tree snapshot has a 10-second deadline and each action
activation a 5-second deadline. Event-monitor connection and registration attempts
are cancellable during shutdown; stale-subscription cleanup is bounded to one
second per event family so an unresponsive registry cannot pin the daemon.

## Arbitration and limitations

The daemon orders complete native GTK/DBusMenu snapshots ahead of AT-SPI.
AT-SPI snapshots are always partial so they cannot suppress a complete native
menu. This avoids presenting duplicate accessibility reconstructions when a
native provider is available.

The daemon subscribes to AT-SPI Object and Cache event families. The monitor reconnects with bounded backoff, re-registers both event families, requests a fresh focused-window snapshot after every successful connection/reconnection, coalesces event bursts until 120 ms of quiet (with a 500 ms maximum flush window), and stops/joins during daemon shutdown. Its worker-thread creation failure is propagated during daemon startup instead of silently disabling event refresh. Event notifications currently trigger a bounded full-tree re-read rather than a fine-grained accessibility-cache delta merge; this avoids treating incomplete or toolkit-specific event payloads as authoritative menu mutations. Unit coverage exercises role normalization, tree flattening, traversal budgets, action identity/PID/index validation, toggle state, event-burst bounds, and cache arbitration. A live GTK3 fixture runs under a real session D-Bus and Xvfb in CI: it publishes a menubar, is discovered through the AT-SPI registry using its verified PID, exposes an Action interface, receives `DoAction`, writes an activation marker, and emits an accessible state event observed by the Object/Cache monitor. The strengthened fixture also terminates the application and verifies stale-action rejection; the latest fixture additionally restarts `at-spi2-registryd` and verifies that the monitor reconnects and rediscovers the GTK menu. CI evidence is recorded in the GTK Provider Validation workflow. This fixture validates GTK/AT-SPI on the CI runtime, not every GTK application or a user's compositor session. A live Qt accessibility fixture and interactive desktop acceptance remain open. Some toolkits omit menu roles, action interfaces, visibility state, or keyboard bindings. No generic claim of full application menu coverage is made.
