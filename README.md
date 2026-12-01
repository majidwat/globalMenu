# Global Menu

A Linux/Wayland-first application menu service with a Noctalia Shell frontend. The backend is intended to extract real application menus and activate the originating application's actions; native menu data must never be silently replaced by guessed shortcuts.

## Project status

**Early development.** The repository currently contains research documents and a first provider-independent Rust menu-model crate. No live application provider or Noctalia UI is implemented yet.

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

The first crate is `globalmenu-core`, a provider-independent serialized menu model and basic invariant validator. It does not connect to D-Bus, AT-SPI, Wayland, or Noctalia yet.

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
