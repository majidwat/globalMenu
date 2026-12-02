# Global Menu

A Linux/Wayland-first application menu service with a Noctalia Shell frontend. The backend is intended to extract real application menus and activate the originating application's actions; native menu data must never be silently replaced by guessed shortcuts.

## Project status

**Early development.** The repository contains a provider-independent menu model, a CI-verified Unix socket transport, a bootstrap daemon executable, early GTK and DBusMenu D-Bus adapters (including manually bound daemon providers for both), and an AT-SPI diagnostic probe. The daemon includes a thread-safe provider registry and request dispatcher that validates/caches native snapshots and routes activation through each item's opaque provider reference. DBusMenu and GTK MenuProvider adapters can be bound to verified bus-name/object-path endpoints per tracked window. The GTK adapter resolves linked menu groups, merges app/window action metadata, and supports no-parameter action activation; parameterized actions, automatic discovery, signal-driven updates, and live D-Bus validation remain pending. Synchronous provider calls run on Tokio's blocking pool so blocking D-Bus adapters do not stall async socket handling. The shipped executable currently registers no concrete provider or window tracker, so it reports an empty provider list and returns explicit capability errors; it never fabricates menus. Concrete GTK/DBusMenu/AT-SPI registration, compositor tracking, live desktop tests, and the Noctalia frontend remain unimplemented.

- Project checklist and agent handoff: [TASKS.md](TASKS.md)
- Initial architecture: [docs/architecture/architecture.md](docs/architecture/architecture.md)
- Proposed technology decisions: [docs/architecture/technology-decisions.md](docs/architecture/technology-decisions.md)
- Research: [docs/research/](docs/research/)

## Design principles

- Backend menu acquisition is independent from Noctalia.
- Menu providers are separate adapters (AT-SPI, GTK exported menus/actions, DBusMenu).
- Menu IDs and action references are opaque; UI never synthesizes provider action IDs.
- Every snapshot reports source/provenance and completeness.
- Fallback/curated actions are distinct from native application menus.
- Event-driven tracking, bounded traversal, timeouts, safe reconnection, and low overhead.
- Only tested applications/toolkit/compositor combinations are listed as verified.

## Current Rust workspace

The DBusMenu provider also exposes a recursive property-delta applier and a revision-aware `DbusMenuCache`: it merges `ItemsPropertiesUpdated`, marks the snapshot partial when `LayoutUpdated` changes the revision, and accepts a fresh layout to restore completeness. Unknown node IDs are never synthesized. These cache primitives are CI-tested, but are not yet wired to a live D-Bus event loop; layout invalidations currently request a full refresh rather than attempting an unimplemented subtree splice.

The workspace includes `globalmenu-core` (menu model, identity, lifecycle, and versioned IPC contracts), `globalmenu-ipc` (bounded newline-delimited JSON over owner-only Unix sockets), `globalmenu-daemon` (provider registry/request dispatcher plus bootstrap executable with Ctrl-C cleanup; no concrete provider is registered by default), `globalmenu-atspi-probe`, `globalmenu-gtk-provider`, and `globalmenu-dbusmenu-provider` (GTK menu normalization plus a typed transport boundary and nested `org.gtk.Menus` graph decoder; zbus session-bus adapters cover `org.gtk.Menus` Start/End and `org.gtk.Actions` List/Describe/DescribeAll plus guarded Activate/SetState calls; action metadata is merged recursively by qualified `app.*` / `win.*` names. Live discovery, D-Bus fixture tests, menu update propagation, and runtime validation remain pending; `org.gtk.Actions.Changed` subscription and payload decoding are implemented and covered by unit tests). The AT-SPI probe connects to the registry and traverses live accessible objects with explicit depth/node limits, emitting JSON diagnostics. The reusable `tree` module includes action-free traversal fixtures and a normalized menu-role classifier; mapping live objects into the canonical menu model and invoking real AT-SPI actions remain unimplemented.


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

### Bootstrap daemon

Run on a Linux session:

```bash
cargo run -p globalmenu-daemon
```

By default it binds `$XDG_RUNTIME_DIR/globalmenu.sock`; pass a socket path as
the first argument to override it. The socket is owner-only (`0600`) and is
removed on graceful Ctrl-C shutdown. The current executable responds to `get_status` with an empty provider list and
explicitly rejects menu/focus/activation requests because it registers no concrete
provider or compositor tracker. The library's `DaemonHandler` can register adapters,
validate and cache their native snapshots, route action activation by provider ID,
and request submenu expansion. It is a running daemon foundation, not yet a usable
global-menu service.

### AT-SPI probe (Linux desktop)

On a Linux session with the AT-SPI registry and Rust installed, run:


```bash
cargo run -p globalmenu-atspi-probe
```

This connects to the AT-SPI registry, traverses accessible objects with depth/node limits, and prints JSON diagnostics. It does not yet convert live objects into native menu snapshots or expose action invocation.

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
