# GTK menu provider

The GTK provider reads menus and actions exported through the documented
`org.gtk.Menus` and `org.gtk.Actions` session-bus interfaces. It does not
invent fallback menus.

## Endpoint discovery

Discovery uses two verified paths:

1. **X11/XWayland:** the daemon first resolves the focused Hyprland XWayland
   window and checks its PID against the X11 active-window PID. It then reads
   GTK's `_GTK_APPLICATION_ID`, `_GTK_UNIQUE_BUS_NAME`,
   `_GTK_APPLICATION_OBJECT_PATH`, `_GTK_MENUBAR_OBJECT_PATH`,
   `_GTK_APP_MENU_OBJECT_PATH`, and `_GTK_WINDOW_OBJECT_PATH` properties.
   The menubar is preferred; the app menu is used when no menubar is exported.
   LibreOffice's GTK VCL backend exports the same verified `_GTK_*` properties
   with application ID `org.libreoffice` and per-window paths under
   `/org/libreoffice/window/<xid>`. Hyprland desktop IDs such as
   `libreoffice-writer.desktop` are explicitly matched to that application ID
   only after the X11 window ID and PID have been verified. LibreOffice
   publishes its action group at the per-window path (not `/org/libreoffice`);
   the provider uses that same verified path for both `app.*` and `win.*`
   namespaces when handling LibreOffice endpoints.
2. **Native Wayland fallback:** when no verified X11 properties are available,
   the daemon tries the compositor application ID as a GApplication session-bus
   name, resolves its current unique owner, derives the documented application
   object path, and probes the standard `/menus/MenuBar` and
   `/menus/AppMenu` exports. The application ID is converted to an object path
   by replacing dots with slashes and hyphens with underscores, matching GLib. This fallback can discover application-wide
   actions and menus. It does not guess a window-action object path; snapshots
   remain partial when window-specific action metadata is unavailable.

The native Wayland fallback is conditional: the app ID must match the GTK
application's well-known D-Bus name and the application must export a standard
GApplication menu. GTK applications that do not export a GMenuModel are not
supported by this provider.

## Dynamic submenus

A menu item may export a `submenu-action` attribute. When present, the provider
requires a namespace-qualified action (`app.*` or `win.*`) whose state is exactly
one boolean and has no parameter. Opening the submenu sends
`org.gtk.Actions.SetState` with `true`; closing it sends `false`. The provider
then invalidates the cached menu graph and retrieves a fresh graph so
application-populated lazy children are reflected. Static submenus without a
`submenu-action` are simply refreshed; malformed or non-boolean actions are
reported instead of being treated as valid dynamic actions.

The IPC protocol exposes both `OpenSubmenu` and `CloseSubmenu`. The CLI
commands are:

```sh
globalmenuctl submenu WINDOW_ID ITEM_ID
globalmenuctl close-submenu WINDOW_ID ITEM_ID
```

## Incremental updates and cache recovery

The daemon holds `org.gtk.Menus.Start` subscriptions for linked menu groups
while signal monitors are active. Each `org.gtk.Menus.Changed` signal is
decoded and applied to the cached graph using its group, menu, position,
removed-count, and added-item records. If a delta introduces a link to a new
subscription group, the monitor starts that group and recursively follows its
new links before publishing the updated graph. Out-of-range edits, unknown menu IDs,
or malformed link attributes invalidate the cache; the next read performs a
full `Start`/graph fetch. Reconnection also replaces the cache from a fresh
subscription snapshot. `org.gtk.Actions.Changed` refreshes action metadata
without discarding a valid menu graph.

## Action targets

Scalar signatures `s`, `b`, `i`, `u`, `x`, `t`, and `d` are supported.
Common composite targets are also supported: arrays `as`, `ab`, `an`, `aq`,
`ai`, `au`, `ax`, `at`, `ad`, `ay`; dictionaries `a{ss}`, `a{si}`, and
`a{sb}`; and tuples `(ss)`, `(ii)`, and `(su)`. JSON values are type-checked against the
advertised GVariant signature before a D-Bus activation call. Unsupported
signatures and mismatched values are rejected before D-Bus I/O; this is not a
claim of support for every possible GVariant type.

## Live verification

With LibreOffice Writer (or another GTK-exporting app) focused under X11/XWayland,
run the diagnostic against the active window:

```sh
bash scripts/gtk-live-check.sh --active
```

To inspect a specific window, pass its XID instead:

```sh
bash scripts/gtk-live-check.sh 0x04600007
```

The script records the LibreOffice version and GTK version when available.

The diagnostic checks the GTK window properties and calls `Start`,
`List`, and `DescribeAll` with bounded timeouts. It verifies that the
application exports the relevant D-Bus interfaces; it does not prove menu
completeness or that every action behaves correctly.

Automated tests use mock session-bus services to verify discovery, menu/action
transport, submenu state transitions, and incremental menu deltas. The GTK
Provider Validation workflow also installs the distribution's real LibreOffice
GTK VCL backend, owns the canonical AppMenu registrar name, launches Writer under
Xvfb, discovers its real X11 window, and checks the exported `org.gtk.Menus`
`Start` and per-window `org.gtk.Actions` `List` / `DescribeAll` methods. Run the
same check on a user's interactive desktop with `bash scripts/gtk-live-check.sh
--active` to validate the installed compositor/session combination as well.
