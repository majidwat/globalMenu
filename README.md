# Global Menu

A Linux/Wayland-first application menu service with a Noctalia Shell frontend. The backend is intended to extract real application menus and activate the originating application's actions; native menu data must never be silently replaced by guessed shortcuts.

## Project status

**Early development; not yet a usable end-user global menu.** The repository contains the provider-independent menu model, hardened Unix socket IPC, daemon dispatcher, GTK and DBusMenu provider adapters, and a Hyprland window tracker. The shipped daemon registers GTK and DBusMenu providers at startup and attempts to register the Hyprland tracker and reconnecting `.socket2.sock` event monitor when `XDG_RUNTIME_DIR` and `HYPRLAND_INSTANCE_SIGNATURE` identify a live session; `activewindowv2` and `closewindow` notifications feed the IPC event stream. The providers require verified bus-name/object-path endpoints. The daemon can load per-application mappings from its XDG JSON configuration. The daemon now resolves the active XWayland XID via the X11 root active-window property and verifies `_NET_WM_PID` against the focused Hyprland client before querying the canonical AppMenu Registrar. Verified registrar results are registered per window, monitored for live DBusMenu changes, and removed on window close. This XWayland path requires `xprop` and an available XWayland display. GTK discovery now reads PID-verified `_GTK_*` window properties for XWayland apps, including LibreOffice's `org.libreoffice` GTK VCL per-window menubar/action export and has a native-Wayland fallback that probes the standard GApplication bus-name/object-path convention when the compositor app ID matches the GTK bus name. The native-Wayland fallback discovers application-wide menus/actions only; it does not guess window-specific action paths. Wayland-native DBusMenu discovery remains unimplemented. DBusMenu endpoints still require a configured mapping or successful XWayland registrar lookup; GTK uses the discovery paths described above. The GTK adapter supports no-parameter actions, scalar GVariant targets (`s`, `b`, `i`, `u`, `x`, `t`, `d`), and common composite targets (primitive arrays including `an` / `aq`, `a{ss}` / `a{si}` / `a{sb}` dictionaries, and `(ss)` / `(ii)` / `(su)` tuples); mismatched values and unsupported signatures are rejected before D-Bus I/O. AT-SPI2 is now registered as a fallback menu provider: it matches the focused window PID against the accessibility registry, traverses bounded application trees, maps menu roles/state/shortcuts and native Action indices, and revalidates the owning PID, action index and machine-readable action name before invoking DoAction. It subscribes to AT-SPI Object and Cache events and refreshes the focused window's accessibility snapshot. These snapshots are always marked partial and are considered only after complete GTK/DBusMenu native snapshots; provider model conversion and action-safety guards have unit coverage; AT-SPI Object/Cache event monitoring now uses bounded burst coalescing and startup errors are surfaced; a real GTK AT-SPI fixture now exercises PID-matched discovery and native action activation in CI, while live desktop/compositor acceptance remains pending. Session-bus integration fixtures exercise DBusMenu transport methods (`GetLayout`, `AboutToShow`, `AboutToShowGroup`, `GetGroupProperties`, `Event`), update/activation signal decoders, and the canonical X11 AppMenu registrar lookup. GTK fixtures exercise `org.gtk.Menus` `Start` / `End`, `Changed` delta application and linked-group subscription, `org.gtk.Actions` `List` / `Describe` / `Activate` / `SetState`, dynamic `submenu-action` open/close, standard GApplication endpoint discovery, and scalar/composite action targets; they run under a dedicated `dbus-run-session` in CI. A separate CI job launches the real LibreOffice GTK VCL backend under Xvfb and verifies its exported menu and per-window action interfaces. These fixtures do not replace desktop/compositor runtime validation or end-to-end Noctalia runtime validation. The Unix IPC supports opt-in event subscriptions. Configured DBusMenu endpoints now have reconnecting signal monitors; every successful connection/reconnection forces a fresh root-layout resync to cover missed signals, and decoded changes update matching tracked-window snapshots and publish `MenuUpdated` / `ProviderStatus` events. DBusMenu `ItemActivationRequested` hotkey signals are forwarded as `MenuActivationRequested` events with the original timestamp. This path has CI/mock-service coverage but still needs validation against real desktop applications; GTK `org.gtk.Actions.Changed` signals refresh action metadata, while `org.gtk.Menus.Changed` item deltas update the provider cache incrementally (including newly linked groups) before matching-window snapshots and IPC events are published. GTK `org.gtk.Menus.Changed` item deltas are applied to a cached menu graph; malformed or out-of-range deltas invalidate the cache and force a full resynchronization. GTK dynamic `submenu-action` state is toggled on open/close and the graph is refreshed after the transition; the Noctalia service consumes the IPC event stream through a persistent reconnecting `runStream` client, refreshes open panels, and opens the menu panel for application hotkey requests. Live Noctalia/Hyprland runtime validation and non-Hyprland tracker integration remain open. Blocking provider calls are dispatched on Tokio's blocking pool, and unsupported capabilities return explicit errors rather than fabricated menus.

- Project checklist and agent handoff: [TASKS.md](TASKS.md)
- Initial architecture: [docs/architecture/architecture.md](docs/architecture/architecture.md)
- Proposed technology decisions: [docs/architecture/technology-decisions.md](docs/architecture/technology-decisions.md)
- Research: [docs/research/](docs/research/)
- GTK provider discovery, dynamic submenu lifecycle, delta cache, and live diagnostics: [docs/providers/gtk.md](docs/providers/gtk.md), [scripts/gtk-live-check.sh](scripts/gtk-live-check.sh)
- DBusMenu X11 registrar discovery, protocol lifecycle, incremental subtree/property cache, and native Wayland limitations: [docs/providers/dbusmenu.md](docs/providers/dbusmenu.md)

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

### Build and install the daemon

```bash
cargo build --locked --release -p globalmenu-daemon
install -Dm755 target/release/globalmenu-daemon ~/.local/bin/globalmenu-daemon
install -Dm755 target/release/globalmenuctl ~/.local/bin/globalmenuctl
install -Dm644 packaging/systemd/user/globalmenu-daemon.service ~/.config/systemd/user/globalmenu-daemon.service
systemctl --user daemon-reload
systemctl --user enable --now globalmenu-daemon.service
```

Run the daemon from the same graphical session environment. If the user systemd
manager does not inherit `HYPRLAND_INSTANCE_SIGNATURE`, import it from the compositor
session before starting the service:

```bash
systemctl --user import-environment HYPRLAND_INSTANCE_SIGNATURE
systemctl --user restart globalmenu-daemon.service
```

Check the daemon and focused-window bridge:

```bash
globalmenuctl status
globalmenuctl focused
globalmenuctl snapshot
```

Every successful main-branch CI run publishes a `globalmenu-linux-x86_64`
artifact containing both binaries and the resolved Cargo.lock for 14 days. Open the corresponding
[GitHub Actions run](https://github.com/majidwat/globalMenu/actions) and download
the artifact from its **Artifacts** section. This is a Linux x86_64 build, not a
multi-distribution package.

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
manager. The bar widget opens the menu panel; the panel displays only provider
snapshots returned by the daemon and sends item activation/submenu requests back
through the CLI. The plugin API version is cumulative; API 54 is supported by Noctalia v5.6.0
and newer. See the [official plugin API history](https://docs.noctalia.dev/noctalia/v5.6.0/plugins/development/plugin-api/) and [entry lifecycle docs](https://docs.noctalia.dev/noctalia/v5.6.0/plugins/development/entries/).

The end-to-end UI is an integration preview, not a claim of broad app support:
without correct endpoint mappings the panel reports that no native menu is
available. GTK parameterized actions remain unsupported, and live testing against
a running Noctalia/Hyprland desktop has not yet been performed.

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
