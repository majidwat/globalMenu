# Global Menu

A Linux/Wayland-first application menu service with a Noctalia Shell frontend. The backend is intended to extract real application menus and activate the originating application's actions; native menu data must never be silently replaced by guessed shortcuts.

## Project status

**Integration preview — not yet certified for installation as a complete global-menu experience.** The Rust daemon, GTK/DBusMenu/AT-SPI providers, Hyprland tracker, IPC client, and Noctalia API 54 frontend are implemented and build in CI. CI also starts the optimized daemon and verifies `globalmenuctl status` and `focused` over its Unix socket. CI verifies GTK3 AT-SPI discovery/action/event behavior (including registry restart recovery), a real Qt5 DBusMenu exporter, and LibreOffice GTK VCL export presence. Automatic discovery remains capability-dependent: GTK XWayland properties, GTK GApplication application-wide fallback, and XWayland AppMenu Registrar are supported; native-Wayland DBusMenu requires explicit endpoint configuration. Only Hyprland has a window tracker. Noctalia/Hyprland end-to-end desktop acceptance has not yet been performed, so this repository must not be described as a finished, universally working global-menu application.

## Design principles

- Backend menu acquisition is independent from Noctalia.
- Menu providers are separate adapters (AT-SPI, GTK exported menus/actions, DBusMenu).
- Menu IDs and action references are opaque; UI never synthesizes provider action IDs.
- Every snapshot reports source/provenance and completeness.
- Fallback/curated actions are distinct from native application menus.
- Event-driven tracking, bounded traversal, timeouts, safe reconnection, and low overhead.
- Only tested applications/toolkit/compositor combinations are listed as verified.

## Current Rust workspace

The DBusMenu transport preserves the protocol's nested shortcut arrays (`aas`), icon-data bytes (`ay`), and 64-bit integer properties in addition to scalar string, boolean, and 32-bit values; shortcut arrays are normalized into accelerator labels. Raw icon bytes are retained at the transport boundary, but frontend icon rendering is not yet implemented. The DBusMenu provider also exposes a recursive property-delta applier and a revision-aware `DbusMenuCache`: it merges `ItemsPropertiesUpdated`, marks the snapshot partial when `LayoutUpdated` changes the revision, and accepts a fresh layout to restore completeness. Unknown node IDs are never synthesized. These cache primitives accept decoded `LayoutUpdated` and `ItemsPropertiesUpdated` messages directly, and the session-bus fixture verifies that real emitted messages invalidate/update the cache. The daemon has reconnecting per-endpoint DBusMenu signal monitors: layout/property signals trigger a full matching-window snapshot refresh and IPC event fan-out, while hotkey activation requests are forwarded with their native item ID/timestamp. The live DBusMenu monitor applies `ItemsPropertiesUpdated` directly to the endpoint cache and fetches/splices only the subtree named by `LayoutUpdated`; unknown item IDs, missing parents, malformed deltas, or revision mismatches invalidate the cache and trigger a full root-layout resynchronization. DBusMenu submenu open/close also sends native `opened` / `closed` events around `AboutToShow`.

The workspace includes `globalmenu-core` (menu model, identity, lifecycle, and versioned IPC contracts), `globalmenu-ipc` (bounded newline-delimited JSON over owner-only Unix sockets with opt-in event streaming), `globalmenu-daemon` (provider registry/request dispatcher, GTK, DBusMenu, and AT-SPI adapter registration, optional Hyprland tracker, and graceful signal cleanup), `globalmenu-atspi-probe`, `globalmenu-gtk-provider`, and `globalmenu-dbusmenu-provider` (GTK menu normalization plus a typed transport boundary and nested `org.gtk.Menus` graph decoder; zbus session-bus adapters cover `org.gtk.Menus` Start/End and `org.gtk.Actions` List/Describe/DescribeAll plus guarded Activate/SetState calls; action metadata is merged recursively by qualified `app.*` / `win.*` names. Mock Session Bus fixtures cover GTK menu/action calls; live discovery and runtime validation remain pending; `org.gtk.Actions.Changed` and `org.gtk.Menus.Changed` subscription/payload decoding and daemon refresh fan-out are implemented with mock Session Bus coverage). The AT-SPI probe connects to the registry and traverses live accessible objects with explicit depth/node limits, emitting JSON diagnostics. The daemon's AT-SPI fallback provider maps menu roles, state, shortcuts and Action references into the canonical menu model; it invokes only revalidated native AT-SPI actions. See [docs/providers/atspi.md](docs/providers/atspi.md).


- Identity API: [crates/globalmenu-core/src/identity.rs](crates/globalmenu-core/src/identity.rs)
- IPC types: [crates/globalmenu-core/src/ipc.rs](crates/globalmenu-core/src/ipc.rs)
- Provider errors: [crates/globalmenu-core/src/provider_error.rs](crates/globalmenu-core/src/provider_error.rs)
- Provider lifecycle: [crates/globalmenu-core/src/lifecycle.rs](crates/globalmenu-core/src/lifecycle.rs)
- IPC contract: [docs/architecture/ipc-contract.md](docs/architecture/ipc-contract.md)
- Unix socket transport library: [crates/globalmenu-ipc](crates/globalmenu-ipc)
- Bootstrap daemon: [crates/globalmenu-daemon](crates/globalmenu-daemon)
- AT-SPI probe: [crates/globalmenu-atspi-probe](crates/globalmenu-atspi-probe)
- GTK provider: [crates/globalmenu-gtk-provider](crates/globalmenu-gtk-provider)
- DBusMenu provider: [crates/globalmenu-dbusmenu-provider](crates/globalmenu-dbusmenu-provider)
- Daemon GTK adapter: [crates/globalmenu-daemon/src/gtk.rs](crates/globalmenu-daemon/src/gtk.rs)
- Daemon DBusMenu adapter: [crates/globalmenu-daemon/src/dbusmenu.rs](crates/globalmenu-daemon/src/dbusmenu.rs)
- Hyprland window tracker: [crates/globalmenu-daemon/src/hyprland.rs](crates/globalmenu-daemon/src/hyprland.rs)
- Example configuration: [config/globalmenu.example.json](config/globalmenu.example.json)
- User systemd unit: [packaging/systemd/user/globalmenu-daemon.service](packaging/systemd/user/globalmenu-daemon.service)
- Noctalia plugin: [noctalia-plugin/](noctalia-plugin/)

### Bootstrap daemon

Run on a Linux session:

```bash
cargo run -p globalmenu-daemon
```

By default it binds `$XDG_RUNTIME_DIR/globalmenu.sock`; pass a socket path as
the first argument to override it. The socket is owner-only (`0600`) and is
removed on graceful Ctrl-C shutdown. The executable registers the GTK and DBusMenu provider adapters at startup and
attempts to attach the Hyprland tracker from `XDG_RUNTIME_DIR` and
`HYPRLAND_INSTANCE_SIGNATURE`. The provider endpoint tables are populated from optional per-application JSON
mappings; without a matching verified entry they remain empty. Automatic discovery is currently limited to PID-verified XWayland AppMenu Registrar and GTK `_GTK_*` window-property exports, plus the documented GTK GApplication application-wide fallback. Native-Wayland DBusMenu has no standardized registrar; applications on that path require explicit per-application endpoint configuration. Thus the daemon can report provider capabilities and focus metadata when Hyprland is available, but it does not yet support niri/Sway trackers or generic Wayland-native DBusMenu discovery.
It remains an integration-stage backend, not a complete global-menu experience.

### Install (Linux x86_64)

The recommended installation is a single command from the logged-in desktop session:

```bash
curl -fsSL https://raw.githubusercontent.com/majidwat/globalMenu/main/install.sh | bash
```

The installer downloads the latest unexpired Linux x86_64 CI artifact, installs
both executables under `~/.local/bin`, installs the user systemd unit, imports
the current Hyprland instance signature when available, and enables the daemon.
It does not require root privileges. It requires `curl`, `python3`, `unzip`,
and `systemctl`.

To verify the installation:

```bash
~/.local/bin/globalmenuctl status
~/.local/bin/globalmenuctl focused
~/.local/bin/globalmenuctl snapshot
systemctl --user status globalmenu-daemon.service --no-pager
```

The binaries are also available directly from the **Artifacts** section of the
latest successful [GitHub Actions run](https://github.com/majidwat/globalMenu/actions).
Artifacts expire after 14 days. The installer always selects the latest
unexpired artifact named `globalmenu-linux-x86_64`.

To build from source instead, run:

```bash
cargo build --locked --release -p globalmenu-daemon
install -Dm755 target/release/globalmenu-daemon ~/.local/bin/globalmenu-daemon
install -Dm755 target/release/globalmenuctl ~/.local/bin/globalmenuctl
install -Dm644 packaging/systemd/user/globalmenu-daemon.service ~/.config/systemd/user/globalmenu-daemon.service
systemctl --user daemon-reload
systemctl --user enable --now globalmenu-daemon.service
```

### DBusMenu registrar lookup

The DBusMenu transport exposes `ZbusDbusMenuTransport::discover_x11_window(xid)`,
which calls `com.canonical.AppMenu.Registrar.GetMenuForWindow(u)` and returns
the registered bus destination and object path. This is a genuine registrar
lookup, but the registrar contract is keyed by **X11 window IDs**. Hyprland
Wayland window addresses/app IDs are not X11 IDs, so the daemon does not pass
Wayland identifiers to this API or claim automatic Wayland discovery. Wiring
this lookup into an X11 tracker and implementing a Wayland-native discovery
mechanism are separate tasks.

### Application endpoint configuration

The daemon reads `$XDG_CONFIG_HOME/globalmenu/config.json`, or
`~/.config/globalmenu/config.json` when `XDG_CONFIG_HOME` is unset. Set
`GLOBALMENU_CONFIG` to use an explicit file. The file is limited to 1 MiB and
rejects unknown keys. Start from [config/globalmenu.example.json](config/globalmenu.example.json).

The top-level `gtk` and `dbusmenu` maps are keyed by the exact application key
value reported by the window tracker (for Hyprland this is the window class/app_id). Values contain verified
D-Bus destination names and object paths. The example uses reserved
`org.example.*` names and is **illustrative only**: replace every value with the
actual application's exported bus name, object path, and GTK root group/menu.
Application-level mappings apply to every matching window; a window-specific
mapping takes precedence inside the provider registry. The daemon does not guess
endpoints from titles or process names. See [config/globalmenu.example.json](config/globalmenu.example.json).

### Noctalia Shell frontend

The plugin lives in [noctalia-plugin/](noctalia-plugin/) and declares
`plugin_api = 54` because it subscribes to compositor focus events. Install
`globalmenuctl` in the shell's `PATH`, add the `noctalia-plugin` directory as
a local Noctalia plugin source, and enable `majidwat/globalmenu` from the plugin
manager. After updating the local plugin source, reload the plugin (or restart Noctalia) so the new widget script is loaded. The bar widget renders the focused application's native top-level menu
labels using `barWidget.render()`. Selecting a label opens a compact attached
menu panel. Hovering a submenu opens a separate plugin-owned layer surface beside
the hovered row; deeper submenus open further independent surfaces, with edge
flipping and vertical clamping against the active output. Nested popup heights are content-sized up to the scroll limit; AT-SPI menu-container nodes are flattened into their owning menu item, and collapsed submenus are expanded before rendering. The attached root
dropdown is capped at 280 logical pixels and scrolls longer menus. The renderer preserves enabled/disabled,
check/radio, separator, and accelerator metadata, supports keyboard navigation,
and requests lazy GTK, DBusMenu, and AT-SPI submenus from the daemon. All panel and popup surfaces
are declared by this plugin and use Noctalia's public layer API; Noctalia core
files are never patched. Hyprland IPC is used only to read the attached panel's
geometry and cursor position so submenu surfaces can align with the hovered row.
The plugin API version is cumulative; API 54 is supported by Noctalia v5.6.0 and
newer. See the [official declarative UI docs](https://docs.noctalia.dev/noctalia/v5.6.0/plugins/development/declarative-ui/) and [entry lifecycle docs](https://docs.noctalia.dev/noctalia/v5.6.0/plugins/development/entries/).

The end-to-end UI is an integration preview, not a claim of broad app support:
when the focused application has no native menu, the bar widget hides itself
rather than retaining the previous application's menu. GTK supports common
scalar/composite parameterized action targets; unsupported GVariant signatures
are rejected explicitly. Live testing against a running Noctalia/Hyprland desktop
is still required.

### Troubleshooting

- Run `globalmenuctl status` to confirm the daemon is reachable and the provider adapters are registered. This does not prove that an app endpoint is configured.
- Run `globalmenuctl focused` and use the reported application value/class as the exact JSON map key.
- Run `globalmenuctl snapshot` to inspect the focused-window and provider response. A missing menu usually means the application has no matching verified endpoint mapping, or the configured bus name/object path is wrong.
- After editing the endpoint file, restart the daemon with `systemctl --user restart globalmenu-daemon.service`.
- Follow daemon diagnostics with `journalctl --user -u globalmenu-daemon -f`.
- If Hyprland tracking is unavailable, verify `XDG_RUNTIME_DIR`, `HYPRLAND_INSTANCE_SIGNATURE`, and the existence of the matching `.socket.sock` file under `$XDG_RUNTIME_DIR/hypr/`.

### Window tracking

The daemon auto-detects Hyprland from `XDG_RUNTIME_DIR` and `HYPRLAND_INSTANCE_SIGNATURE`, queries `j/clients` and `j/activewindow`, and uses bounded JSON responses/timeouts. Other compositors are not yet wired into the daemon.

### AT-SPI probe (Linux desktop)

On a Linux session with the AT-SPI registry and Rust installed, run:


```bash
cargo run -p globalmenu-atspi-probe
```

This connects to the AT-SPI registry, traverses accessible objects with depth/node limits, and prints JSON diagnostics. The daemon separately registers the AT-SPI menu fallback provider; see [docs/providers/atspi.md](docs/providers/atspi.md).

## Build and test

Install Rust stable with Cargo, then run:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo doc --workspace --no-deps
```

These checks are also configured in GitHub Actions. Local execution has not yet been performed in the development environment; CI results must be checked before declaring this crate verified.

## Contributing / agent workflow

Every agent must read [TASKS.md](TASKS.md), inspect recent commits and current repository state, claim/update tasks before work, run relevant tests, update documentation and task checkboxes with evidence, and push focused commits to `main`. Do not create branches or mark tasks complete without owner approval and evidence.

## License and changelog

Global Menu is licensed under [GPL-3.0-or-later](LICENSE). See [CHANGELOG.md](CHANGELOG.md) for the development-preview history and known limitations.


### AT-SPI compatibility

The AT-SPI provider flattens popup-container nodes under their owning menu item and assigns unique IDs when an accessibility bridge repeats the same accessible object in its tree.
