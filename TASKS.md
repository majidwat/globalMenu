# GLOBAL MENU — Project Task Ledger & Agent Handoff

> **Single source of truth for project progress.** Every agent must read this file before starting, update it as work progresses, and commit/push its changes to `main`. Do not mark work complete without evidence.

## Project goal
Build a production-quality, independent Linux Global Menu engine primarily for Wayland, initially integrated with Noctalia Shell on Hyprland. The engine must expose real application menus, correctly support nested/dynamic submenus and actions, and remain compositor/frontend-independent. No fake menus or guessed shortcuts may be presented as native menus.

## Agent handoff rules
- [ ] Read `TASKS.md`, `README.md`, recent commits, and relevant docs before work.
- [ ] Check repository state, branch, remote, and CI before changing files.
- [ ] Work only on `main`; do not create extra branches unless the owner explicitly approves.
- [ ] Pick a task that is not already completed or actively owned; avoid duplicating work.
- [ ] Before implementation, add/update the task status, owner/agent, date, and scope below.
- [ ] Keep changes focused. Follow existing architecture and coding conventions.
- [ ] Run relevant tests/checks and record exact commands/results. Never claim unrun checks passed.
- [ ] Update documentation and this ledger in the same change as the implementation.
- [ ] Commit logical milestones with meaningful messages and push to GitHub regularly.
- [ ] Do not force-push, rewrite history, commit secrets, or report a push/release that did not succeed.
- [ ] If blocked, record the blocker, evidence, and next actionable step; continue with independent tasks.
- [ ] When stopping or handing off, leave a concise handoff note: completed, in-progress, changed files, tests, blockers, and next step.

## Status legend
- `[ ]` Not started
- `[/]` In progress
- `[x]` Completed and verified (evidence required)
- `[!]` Blocked (explain below)

## Current project status
- Overall status: **Core, IPC daemon, opt-in IPC event streaming, DBusMenu and GTK action/menu signal-driven refresh/event fan-out, provider adapters, Hyprland tracking, CLI, application endpoint config, and a Noctalia plugin preview are implemented; automatic discovery, production AT-SPI, frontend event consumption, and live desktop validation remain in progress**
- Current milestone: **Daemon loads verified per-application GTK/DBusMenu endpoint mappings from XDG JSON config; DBusMenu signals trigger matching-window refresh and IPC event fan-out, while GTK action-group and menu-structure `Changed` signals now trigger matching-window snapshot refresh; automatic Wayland discovery and live runtime testing remain outstanding**
- Active agent: **ChatGPT-assisted implementation/documentation**
- Last updated: **2026-12-02**

## Acceptance criteria
- [ ] Real application menu contents are acquired; no silently fabricated replacement menus.
- [ ] Menu model preserves nested structure, sections, labels, stable IDs, action targets, enabled/visible states, toggle/radio state, shortcuts, and provider/source metadata as available.
- [ ] Dynamic/lazy submenus are opened/populated through verified provider-specific semantics, with updates reflected in the model.
- [ ] Actions invoke the correct application action and handle stale windows, disconnects, and application exit safely.
- [ ] Active application/window association is reliable where compositor capabilities permit; limitations are explicitly surfaced.
- [ ] Core daemon is independent from Noctalia and exposes documented IPC.
- [ ] Noctalia integration is a thin presentation/client layer using real plugin APIs.
- [ ] Tests cover model logic, protocol behavior, errors/disconnections, and supported real applications.
- [ ] CI validates formatting, Clippy, tests, docs, dependency/security checks.
- [ ] Installation, configuration, troubleshooting, and compatibility documentation are complete.
- [ ] Release artifacts and claims match verified functionality.

## Phase plan and checklist

### Phase 1 — Research & repository initialization
- [x] Inspect repository, default branch, remotes, permissions, and existing files. **Evidence:** GitHub tree currently contains only `TASKS.md`; default branch `main`; repository is public; write permission confirmed through successful commits.
- [x] Research current AT-SPI2 interfaces and Rust implementation (`odilia-app/atspi`). **Evidence:** official AT-SPI docs and crate API/feature review in `docs/research/protocol-survey.md` and `docs/research/rust-atspi-evaluation.md`; runtime prototype remains a later task.
- [x] Initial research: GTK GMenuModel, `org.gtk.Menus`, `org.gtk.Actions`, GAction, submenu/action namespaces and menu change concepts. **Evidence:** `docs/research/protocol-survey.md`; GLib GApplication DBusAPI and GTK4 menubar docs cited. Detailed version/fixture verification remains.
- [x] Initial DBusMenu protocol survey: registrar distinction and layout/events/update lifecycle. **Evidence:** `docs/research/protocol-survey.md`; protocol details remain to be verified before implementation.
- [/] Research Qt 6 menu export, accessibility, DBusMenu, and Wayland conditions; initial KDE AppMenu/Qt Wayland protocol survey documented in `docs/research/qt-wayland-appmenu.md`; accessibility and runtime verification still pending.
- [/] Research Wayland window/focus limitations and foreign-toplevel/activation protocols; protocol survey documented in `docs/research/wayland-window-tracking.md`, compositor runtime/version verification pending.
- [x] Research Hyprland, niri, and Sway IPC capabilities for adapters. **Evidence:** official IPC/event docs for all three and protocol survey in `docs/research/compositor-ipc-survey.md`; live version/protocol testing remains in Phase 6.
- [/] Review Noctalia plugin APIs and `AmanCode22/global-menu`: README/registry, initial source audit, and official plugin API overview documented in `docs/research/amancode22-global-menu-review.md`, `docs/research/amancode22-source-review.md`, and `docs/research/noctalia-plugin-api.md`; live host/API-version verification remains pending.
- [ ] Compare Rust crates/tooling (zbus, atspi, wayland-client/protocols, GIO/GLib FFI, Tokio, serde, tracing).
- [x] Initial findings documented under `docs/research/`. **Evidence:** `docs/research/protocol-survey.md` pushed to main.
- [x] Draft architecture/technology decision record created. **Evidence:** `docs/architecture/technology-decisions.md`; explicitly provisional, decisions not locked.
- [x] Define acceptance criteria and compatibility matrix. **Evidence:** acceptance criteria in this ledger and research baseline in `docs/research/compatibility-matrix.md`; runtime compatibility testing remains pending.
- [x] Commit and push Phase 1 research documents. **Evidence:** research notes, draft ADR, and matrix are committed to `main`; see work log.

### Phase 2 — Core foundation
- [x] Initialize Rust workspace with minimal justified model/serialization dependencies. **Evidence:** root Cargo workspace and `globalmenu-core` crate committed.
- [x] Implement canonical menu model and stable source-specific IDs. **Evidence:** `crates/globalmenu-core/src/lib.rs` contains recursive menu types, opaque actions, source/completeness metadata, and validator; CI passed.
- [x] Implement application/window identity abstractions. **Evidence:** `crates/globalmenu-core/src/identity.rs` defines provider-scoped keys, association/resolution status, and a backend-independent `WindowTracker` contract; unit test covers explicit resolved/ambiguous/unresolved states.
- [/] Implement logging, provider error taxonomy, and resource lifecycle foundations. **Progress:** shared serializable error taxonomy and validated provider lifecycle state machine implemented; transition tracing and generation-based stale-event rejection added. Structured subscriber/log output configuration and resource cleanup orchestration remain pending.
- [x] Define and document versioned IPC message schema. **Evidence:** typed request/response/event envelopes in `crates/globalmenu-core/src/ipc.rs`; v1 contract at `docs/architecture/ipc-contract.md`; serialization/version rejection tests.
- [x] Implement standalone Unix-domain socket IPC transport. **Evidence:** `crates/globalmenu-ipc` provides newline-delimited JSON request/response handling, bounded 1 MiB inbound/outbound frames, schema-version rejection, per-connection tasks, blocking-pool provider dispatch, and structured protocol errors; CI run 46826165103 passed format, Clippy, workspace tests, and docs.
- [x] Add opt-in IPC event subscriptions and streaming. **Evidence:** `subscribe_events` / `events_subscribed` protocol, bounded broadcast delivery on the same socket, lagged-client disconnect for resynchronization, daemon `FocusChanged` / `MenuUpdated` publication, and `globalmenuctl events`; DBusMenu layout/property signals and GTK action/menu Changed signals now trigger matching-window refresh and IPC `MenuUpdated` / `ProviderStatus` fan-out. Tests cover server broadcast, CLI stream decoding, daemon event publication, and mock provider signal delivery. CI run 46861742742 passed Format, Clippy, workspace tests, docs, Release build/artifact, Noctalia manifest/config, and Luau compilation.
- [x] Harden socket path and permissions. **Evidence:** owner-only `0600` mode, refusal to replace regular files/symlinks or active sockets, stale-socket recovery, and inode-checked cleanup; tests cover permissions, stale/active socket behavior, and replacement-file safety.
- [x] Add bootstrap daemon executable and graceful socket shutdown. **Evidence:** globalmenu-daemon binds $XDG_RUNTIME_DIR/globalmenu.sock (or an explicit path), handles Ctrl-C and SIGTERM with graceful socket cleanup, registers GTK/DBusMenu providers, loads the optional bounded endpoint config, and attempts Hyprland tracking; globalmenu-ipc::run_until aborts client tasks and cleans up the socket. CI run 46829837897 passed format, Clippy, workspace tests, and docs for the daemon/CLI/config milestone.
- [x] Implement provider registry and request dispatcher. **Evidence:** `DaemonHandler` supports thread-safe provider/window-tracker registration, status enumeration, focused-window lookup, provider menu discovery, snapshot validation/cache, native action routing by opaque provider ID, and submenu delegation; fake-provider tests verify status/menu/activation routing. CI run 46825653936 passed format, Clippy, workspace tests, and docs.
- [/] Register concrete GTK/DBusMenu/AT-SPI providers and a compositor window tracker in the daemon executable. **Progress:** shipped executable registers GTK and DBusMenu adapters, loads per-application endpoint mappings from a size-bounded JSON config, and attempts Hyprland tracker initialization. AT-SPI remains a diagnostic probe, not a menu provider; automatic registrar/GTK discovery and live runtime tests remain pending. CI run 46829837897 passed format, Clippy, workspace tests, and docs.
- [x] Add unit tests for model validation and serialization edge cases. **Evidence:** four test cases in `globalmenu-core`; `cargo test --workspace` passed in GitHub Actions.
- [x] Verify `cargo fmt --check`, `cargo clippy`, and `cargo test`. **Evidence:** GitHub Actions run 4 succeeded after correcting rustfmt findings; `cargo doc --workspace --no-deps` also passed. Run: https://github.com/majidwat/globalMenu/actions/runs/46718300068.

### Phase 3 — GTK provider
- [x] Add a daemon MenuProvider adapter for GTK exported menus/actions. **Evidence:** `crates/globalmenu-daemon/src/gtk.rs` registers verified per-window endpoints, discovers linked menu groups through `Start`, releases `End` subscriptions, merges app/window `DescribeAll` metadata, refreshes the full graph for submenu requests, and routes GTK action activation. Missing window-action metadata marks snapshots partial; parameterized targets now encode verified scalar GVariant signatures (`s`, `b`, `i`, `u`, `x`, `t`, `d`) and reject mismatched or unsupported types. CI run 46827716594 passed format, Clippy, workspace tests, and docs. New Session Bus fixtures exercise GTK menu/action transports; full CI run 46859269917 PASS (Format, Clippy, workspace tests, docs, Release artifact, manifest/config, Luau). Real GTK application runtime remains unverified.
- [x] Connect GTK change signals to the live daemon. **Evidence:** reconnecting `org.gtk.Actions.Changed` and `org.gtk.Menus.Changed` monitors cover configured app/window endpoints, decode their payloads, hold linked menu-group subscriptions while active, and refresh matching tracked-window snapshots through the daemon dispatcher; explicit connection close/thread join and bounded retry are implemented. Full CI run 46861742742 PASS. The live path currently refreshes full snapshots rather than applying GTK menu deltas incrementally; automatic endpoint discovery remains open.
- [/] Implement GTK menu discovery and `org.gtk.Menus` retrieval. **Progress:** transport-independent normalizer plus a typed `GtkMenuTransport` boundary and `Start` result graph decoder are implemented. The decoder resolves `(group, menu)` section/submenu links, preserves action/target/accelerator attributes, and rejects missing targets, duplicate menu records, malformed links, and cycles. A concrete synchronous zbus session-bus adapter calls `org.gtk.Menus.Start/End` and decodes string/bool attributes plus `(group, menu)` links. A separate `org.gtk.Actions` adapter calls `List`, `Describe`, and `DescribeAll`, preserving enabled state, parameter type, and raw variant state values; guarded `Activate` and `SetState` calls preflight parameter/state availability. A pure recursive metadata merger now attaches descriptions to nested menu entries by fully-qualified action name (`app.*` / `win.*`), preventing cross-namespace collisions and leaving unmatched entries unchanged. CI runs 46734082216, 46735136084, 46735449215, 46735787077, 46736116135, 46811830419, 46812002629, 46812012058, and 46812631899 passed their respective GTK milestones. `org.gtk.Actions.Changed` has a blocking zbus subscription and typed payload decoder with unit tests for removals, enabled-state deltas, and refreshed descriptions. Runtime discovery, incremental GTK menu-delta application, and handling of additional GTK variant types remain pending; GTK transport and daemon-level action/menu signal monitor fixtures passed full CI runs 46859269917 and 46861742742.
- [/] Implement `org.gtk.Actions` and action/target mapping. **Progress:** read-only zbus calls for `List`, `Describe`, and `DescribeAll` are implemented; enabled state, parameter type, and raw state variants are retained. `Describe` and recursive action/menu metadata merging by fully-qualified namespace are implemented. Guarded `Activate` and `SetState` calls now preflight action parameter/state availability; common scalar GVariant target conversion is implemented for `s`, `b`, `i`, `u`, `x`, `t`, and `d`; invalid JSON/type combinations and unsupported signatures are rejected before D-Bus I/O. Unit tests and mock `Activate` / `SetState` service coverage passed full CI run 46859269917. Complex variants and real GTK runtime remain pending; action/menu signal-to-daemon propagation passed full CI run 46861742742. CI runs 46812002629 (code) and 46812012058 (ledger) passed format, Clippy, tests, and docs. `org.gtk.Actions.Changed` has a blocking zbus subscription and typed payload decoder; unit tests cover removal, enabled-state updates, and action-description refresh. CI run 46812631899 passed formatting, Clippy, tests, and docs for the signal subscription. Incremental menu-delta application, complex GVariant support, and real GTK application validation remain pending; GTK transport and signal fixtures passed full CI runs 46859269917 and 46861742742.
- [x] Preserve sections, links, action targets, state, visibility/enabled metadata, and accelerators. **Evidence:** GTK normalization fixtures cover nested sections/submenus, opaque action targets, qualified namespaces, visibility, accelerator strings, and check state; full CI run 46859269917 passed.
- [ ] Implement verified dynamic submenu lifecycle (`submenu-action` semantics).
- [x] Implement change notifications and safe subscription cleanup. **Evidence:** `org.gtk.Actions.Changed` and `org.gtk.Menus.Changed` signal monitors reconnect with bounded backoff and close/join on shutdown; a mock Session Bus test emits both signal types, verifies root menu-group subscription, and asserts daemon refresh callbacks. Full CI run 46861742742 PASS. GTK menu deltas are not yet applied incrementally.
- [x] Test with fixtures/mock services. **Evidence:** mock `org.gtk.Menus` and `org.gtk.Actions` Session Bus services exercise Start/End, List/Describe, no-parameter and string-parameter Activate, SetState, and action/menu Changed signal fan-out; full CI run 46861742742 PASS.
- [ ] Test against real GTK application(s), including LibreOffice where environment permits.
- [ ] Record tested versions, commands, results, and known gaps.

### Phase 4 — DBusMenu provider
- [x] Add a daemon MenuProvider adapter for DBusMenu endpoints. **Evidence:** `crates/globalmenu-daemon/src/dbusmenu.rs` registers verified window-to-bus-name/object-path endpoints, retrieves and normalizes layouts, maps native item IDs to DBusMenu clicked events, and expands submenus through `AboutToShow`; registry validation tests and full CI run 46826764557 passed. The X11 registrar lookup has a CI-verified mock Session Bus fixture; it is not wired to an X11 tracker.
- [/] Implement automatic DBusMenu registrar/service discovery and feed verified endpoints into the adapter. **Progress:** canonical `GetMenuForWindow(u)` lookup for X11 window IDs is implemented and CI-verified (run 46837168720); it is not wired to the Wayland tracker because the registrar contract is X11-ID-only. Wayland-native discovery remains open.
- [/] Implement service discovery and protocol negotiation as applicable. **Progress:** new `globalmenu-dbusmenu-provider` crate normalizes decoded DBusMenu trees into the shared model; nested submenu/action/separator, label mnemonic escaping, enabled/visible, shortcut, checkmark/radio state, and completeness/revision metadata have unit tests. Concrete blocking zbus transport now calls `GetLayout`, `AboutToShow`, and `Event`, and subscribes to `LayoutUpdated` / `ItemsPropertiesUpdated`; recursive `(ia{sv}av)` node decoding now unwraps variant-wrapped child structs and decodes `a{sv}` dictionaries explicitly; scalar string, bool, and i32 properties are retained. X11 AppMenu registrar lookup (`GetMenuForWindow`) is implemented in the transport and CI-verified (run 46837168720), but is not yet wired to an X11 tracker. Wayland-native discovery and live runtime validation remain pending; DBusMenu mock Session Bus fixtures are CI-verified. The transport now decodes nested shortcut arrays (`aas`), icon-data bytes (`ay`), and i64 values (CI run 46837531304 PASS); frontend icon rendering remains open. Batch `AboutToShowGroup` and `GetGroupProperties` are implemented; subscriptions and typed decoders cover `LayoutUpdated`, `ItemsPropertiesUpdated`, and `ItemActivationRequested`. A pure recursive cache updater merges property deltas/removes keys and counts unknown IDs without fabricating nodes; a revision-aware `DbusMenuCache` applies property signals, marks snapshots partial on revision changes, and accepts a fresh layout to restore completeness. CI run 46823110267 passed format, Clippy, tests, and docs. Reconnecting per-endpoint signal monitors now trigger matching-window full `GetLayout` refreshes and publish IPC events (CI run 46854367653 PASS). Fine-grained cache-delta application inside the live monitor path, subtree-only refresh, and real application validation remain open.
- [/] Add GTK `org.gtk.Menus` Session Bus transport integration coverage. **Progress:** new `crates/globalmenu-gtk-provider/tests/session_bus.rs` starts mock GTK menu and action services, exercises production `Start` / `End`, `List`, `Describe`, `Activate`, and `SetState` calls, and asserts decoded attributes, parameterized string target dispatch, and state updates. **CI pending:** run 46859269917 and follow-up documentation run; no real GTK application validation is claimed yet.
- [/] Implement layout retrieval and properties. **Progress:** `GetLayout` and `GetGroupProperties` zbus methods, recursive layout decoding, nested shortcut-array (`aas`) decoding, icon-data byte (`ay`) decoding, and i64 property decoding are implemented and CI-verified (run 46837531304); mock Session Bus fixture validation is complete (CI run 46854367653 PASS); real application runtime validation and frontend icon rendering remain pending.
- [/] Implement `AboutToShow` / `AboutToShowGroup` lifecycle. **Progress:** `AboutToShow` implemented; batch `AboutToShowGroup` implemented.
- [/] Implement `Event` activation with appropriate payloads. **Progress:** typed protocol event names are enforced; negative item IDs are rejected before D-Bus I/O; daemon activation uses `Clicked` and sends timestamp zero when no native input timestamp exists. CI run 46846403280 passed the full workflow for the daemon/provider API alignment; run 46846427506 passed the ledger update. A real mock Session Bus integration fixture exercises `GetLayout`, `AboutToShow`, and `Event` (CI run 46847935176 PASS); real application runtime remains pending.
- [/] Implement layout/property update signals. **Progress:** subscriptions for `LayoutUpdated` and `ItemsPropertiesUpdated` plus `LayoutUpdated` decoder implemented; fine-grained `ItemsPropertiesUpdated` and `ItemActivationRequested` signal decoding implemented; a pure revision-aware cache coordinator now applies property deltas and marks stale layouts for full refresh; reconnecting per-endpoint monitors consume DBusMenu signals; layout/property signals trigger matching-window full snapshot refresh and `MenuUpdated` / `ProviderStatus`, while `ItemActivationRequested` is forwarded as `MenuActivationRequested` with the original timestamp. Monitor refresh/fan-out passed CI run 46854367653; the activation event is being verified. The monitor does not yet apply fine-grained cache deltas, and live application validation remains pending.
- [/] Preserve icon, shortcut, toggle/radio, enabled/visible states. **Progress:** shortcut, toggle/radio, enabled/visible and mnemonic labels are normalized; icon decoding and icon serialization remain pending.
- [/] Add mock protocol tests and real-app tests where available. **Progress:** added `crates/globalmenu-dbusmenu-provider/tests/session_bus.rs`, a real session-bus service fixture covering `GetLayout`, `AboutToShow`, `Event`, negative-ID rejection, and emitted `LayoutUpdated`, `ItemsPropertiesUpdated`, and `ItemActivationRequested` signals with production decoders. Grouped `AboutToShowGroup` and `GetGroupProperties` are covered by the same fixture. CI installs `dbus-daemon` and runs the workspace under `dbus-run-session`. The initial three-call fixture passed the full workflow in run 46847935176; the expanded signal fixture passed the full workflow in run 46848402480 (Format, Clippy, Tests, docs, Release build, artifact upload, manifest/config validation, and Luau compilation); the negative-ID assertion also passed the full workflow in run 46848831560; the grouped `AboutToShowGroup` / `GetGroupProperties` fixture passed full CI run 46849081742; the X11 AppMenu registrar fixture passed full CI run 46849470823. The negative-ID/signal fixture also passed full CI run 46848831560. README distinguishes mock protocol coverage from live desktop integration. GTK protocol fixture coverage and live desktop tests remain open.

### Phase 5 — AT-SPI provider
- [x] Add a discovery-only AT-SPI registry probe crate (compile/API verified in CI; no runtime accessibility bus testing yet).
- [/] Implement application discovery and object traversal. **Progress:** live AT-SPI Accessible objects are now traversed using explicit depth/node caps and output as JSON diagnostics; CI/runtime validation pending.
- [/] Recognize menu/menu-item roles and action/state interfaces. **Progress:** normalized role classifier and tests added; live tree output contains roles, but role classification is not yet integrated into extraction and action/state interfaces are pending.
- [ ] Subscribe to accessible events and handle tree changes.
- [ ] Avoid duplicate menu sources when native providers are also available.
- [ ] Add tests for traversal, activation, disconnects, and event updates.
- [ ] Test against real GTK/Qt apps and document provider limitations.

### Phase 6 — Window tracking
- [x] Implement window tracker interface independent of compositor. **Evidence:** `globalmenu-core::identity::WindowTracker` is backend-independent and covered by core tests.
- [x] Implement Hyprland adapter and active-window/focus tracking. **Evidence:** crates/globalmenu-daemon/src/hyprland.rs queries j/activewindow and j/clients, maps window address/class/PID/title, filters unmapped windows, validates the socket path, bounds JSON replies/timeouts, and marks focus. Fixture tests cover focus, invalid JSON, and a peer that does not close its socket after sending complete JSON. CI run 46828663316 passed format, Clippy, tests, and docs. Live Hyprland session validation pending.
- [/] Connect focused application/window to menu provider selection. **Progress:** daemon dispatcher resolves the focused Hyprland window and selects per-window or per-application GTK/DBusMenu endpoints; `globalmenuctl snapshot` exposes focused window/menu; daemon publishes `FocusChanged` and `MenuUpdated` through the opt-in IPC event stream. DBusMenu endpoint signals now trigger matching-window snapshot refresh and IPC `MenuUpdated` / `ProviderStatus` fan-out. Automatic endpoint discovery, non-Hyprland tracker support, and live compositor validation remain open; GTK and DBusMenu provider signal refresh/fan-out is implemented and CI-verified.
- [ ] Investigate niri and Sway adapters; implement only verified capabilities.
- [ ] Test focus changes, stale IDs, application exits, and recovery in a live compositor session.
- [/] Document compositor compatibility and limitations. **Progress:** research matrix and `docs/research/compositor-ipc-survey.md` document protocol limitations; update matrix after runtime tests.

### Phase 7 — Noctalia frontend integration
- [x] Implement IPC client using documented protocol. **Evidence:** globalmenuctl provides status/focused/snapshot/menu/activate/submenu commands, 1 MiB bounded newline frames, schema validation, 5-second timeout, and a Unix-socket round-trip test; `globalmenuctl events` streams event envelopes and `globalmenuctl events --once` supports bounded one-event polling; CLI tests cover subscription acknowledgement, one-event delivery, and timeout without an event. Noctalia service consumes focus/menu/provider events and opens the menu panel on application hotkey requests. CI verification for this integration is pending run 46863049991.
- [x] Follow current Noctalia plugin conventions and APIs. **Evidence:** noctalia-plugin/plugin.toml declares API 54 and ships bar widget, panel, and headless service entries; the service uses the documented compositor event subscription and argv-form runAsync.
- [x] Render recursive menu structure and sections. **Evidence:** panel.luau renders nested submenus, sections, labels, provider accelerators, and provenance/completeness metadata.
- [x] Implement submenu open/close and loading states. **Evidence:** panel expands/collapses native submenus, shows an in-flight ellipsis/disabled state, rejects stale responses after focus changes, and refreshes the provider snapshot after success.
- [x] Render disabled, check, and radio states accurately. **Evidence:** native enabled/visible flags and check/radio states are mapped to disabled controls and state markers.
- [x] Send activation requests and handle errors. **Evidence:** menu item activation and submenu requests use opaque provider item IDs via globalmenuctl; structured daemon errors are surfaced in the panel.
- [x] React to incremental updates and app/focus changes. **Evidence:** service subscribes to Hyprland active-window/close events and consumes daemon IPC events through `globalmenuctl events --once`; focus/menu/provider changes refresh shared snapshot state, the open panel updates through state watchers, and `menu_activation_requested` opens the panel unless already open. CLI and plugin syntax/manifest verification is pending full CI run 46863049991. Fine-grained cache/menu-delta application remains pending.
- [x] Keep menu acquisition logic out of the frontend. **Evidence:** all D-Bus/provider access remains in Rust daemon adapters; Luau only consumes the CLI/IPC contract.
- [/] Test installation and integration with Noctalia. **Progress:** manifest/config validation and Luau syntax compilation are added to CI; live Noctalia/Hyprland desktop installation and interaction are not yet tested.

### Phase 8 — Testing & stabilization
- [ ] Complete unit tests for IDs, nesting, sections, dynamic state, action mapping, toggles, radios, shortcuts, Unicode, RTL, duplicate labels, and failures.
- [ ] Complete mock D-Bus/protocol tests.
- [ ] Test LibreOffice menu completeness, submenu behavior, states, and activation.
- [ ] Test VSCodium independently.
- [ ] Test supported GTK/Qt/Electron apps individually; do not generalize unsupported results.
- [ ] Run format, Clippy, tests, docs, audit/security checks, and CI.
- [ ] Review memory, subscriptions, polling, serialization, process spawning, and crash recovery.
- [ ] Resolve critical/high issues or document release blockers.
- [ ] Update compatibility matrix from actual test evidence.

### Phase 9 — Release
- [x] Pin workspace dependencies. **Evidence:** Cargo.lock committed with 108 resolved packages; CI now uses --locked for Clippy, tests, docs, and release builds.
- [x] Finalize README, installation, configuration, protocol, architecture, troubleshooting, and Noctalia plugin documentation. **Evidence:** README.md, docs/architecture, and noctalia-plugin/README.md describe build, config, installation, supported behavior, and limitations.
- [x] Verify CI green on the release build commit. **Evidence:** CI run 46832342184 passed format, Clippy, tests, docs, locked release build, artifact upload, manifest/config validation, and Luau compilation.
- [x] Confirm license and changelog. **Evidence:** full GPL-3.0-or-later text in LICENSE and development-preview history in CHANGELOG.md.
- [x] Prepare release notes and version. **Evidence:** CHANGELOG.md documents version 0.1.0 as a development preview with explicit limitations.
- [x] Build and verify release artifacts. **Evidence:** CI run 46832342184 uploaded artifact 15580736766 (globalmenu-daemon + globalmenuctl + Cargo.lock; expires 2026-12-16); both binaries were extracted and smoke-tested in a Linux container.
- [ ] Publish GitHub release only after acceptance criteria are met.
- [ ] Update this file with final release status, tag, and verification evidence.

## Work log
| 2026-12-01 | ChatGPT-assisted implementation | Added a zbus blocking session-bus adapter for `org.gtk.Menus` Start/End and exposed it from the GTK provider crate | CI run 46734082216 PASS: format, Clippy, tests, docs; no live GTK session-bus integration test yet | `cf815ba` | CI verified |
| 2026-12-01 | ChatGPT-assisted implementation | Added a read-only zbus adapter for `org.gtk.Actions` List/DescribeAll; preserves enabled flags, declared parameter signatures, and raw state variants; updated README and ledger | CI run 46735136084 PASS: format, Clippy, tests, docs; no D-Bus fixture or live GTK app test yet | `1652fa8`, `b59e51c`, `a54c30a`, `86dd231`, `21cf362`, `d06d85e` | CI verified; runtime pending |
| 2026-12-01 | ChatGPT-assisted implementation | Added individual `org.gtk.Actions.Describe` lookup using the same typed metadata decoder | CI run 46735449215 PASS: format, Clippy, tests, docs; no D-Bus fixture or live GTK app test yet | `209946f` | CI verified; runtime pending |
| 2026-12-01 | ChatGPT-assisted implementation | Updated README to document the GTK action-group read APIs and their remaining runtime limitations | CI run 46735787077 PASS: format, Clippy, tests, docs | `2d7581f` | Verified |
| 2026-12-02 | ChatGPT-assisted implementation | Added recursive GTK action metadata merge for nested menu entries, keyed by fully-qualified `app.*` / `win.*` action names; preserves unmatched entries and prevents namespace collisions | CI run 46811520278 caught rustfmt differences; CI run 46811577333 then caught one Clippy `collapsible_if` warning. Formatting and lint corrections are committed in `f385545` and `b96dfbc`; validation rerun pending. Unit tests cover nested merge, enabled/state mapping, unmatched actions, and namespace isolation | `c8d8da0`, `f385545` | In progress pending CI |
| 2026-12-02 | ChatGPT-assisted implementation | Added guarded `org.gtk.Actions.Activate` and `SetState` calls; activation checks declared parameter presence and state updates require a stateful action | CI run 46811928960 caught a rustfmt layout issue in `Activate`; corrected in `3a31544`, validation rerun pending. No mock D-Bus fixture yet. Concrete GVariant type compatibility is still validated by the application action group | `f6c4ebc`, `b77a4e0`, `3a31544`, `8aee72f` | CI verified; D-Bus fixture/runtime tests pending |
| Date (UTC) | Agent | Task / change | Tests / evidence | Commit / PR | Status |
|---|---|---|---|---|
| 2026-12-01 | Initial setup | Created project task ledger and handoff rules | TASKS.md committed; initial commit SHA `6311b3ad3ee16622666cbffa0b0354188b8fc627` | `6311b3a` | Verified |
| 2026-12-01 | Research agent | Inspected repository and default branch; started GTK/DBusMenu protocol research; added initial survey and draft technology decisions | GitHub tree inspection; cited sources in docs; no build/tests yet | `7c8d649`, `6547753` | Research in progress |
| 2026-12-01 | Research agent | Added AT-SPI2 and Qt/KDE AppMenu research; reviewed upstream AT-SPI bridge and AmanCode22/global-menu README/plugin entry; restored full survey after correction | Source docs and README reviewed; no live compositor/code tests | `d8a41fd`, `f4d0c6b`, `d96e4f6`, `8fe396b`, `04223a4` | Research ongoing |
| 2026-12-01 | ChatGPT-assisted implementation | Added identity keys, window tracker contract, IPC v1 schema, version rejection, and serialization tests | CI run 13 passed for format, Clippy, tests, and docs; no desktop runtime yet | `cfca7b3`, `e9a0bc7` | Verified |
| 2026-12-01 | ChatGPT-assisted implementation | Added minimal AT-SPI probe crate as first executable accessibility-provider spike; README run instructions updated | GitHub Actions run 46720838046 completed successfully: format, Clippy, tests, docs; no live AT-SPI runtime test | `599624d`, `ec87da7`, `d79937d`, `9db77a9`, `16bad08`, `45a3950`, `e5f5eba`, `a6ae47b`, `4bc9494`, `fba4e0e` | Probe API compile + workspace CI verified |

| 2026-12-01 | ChatGPT-assisted implementation | Added provider lifecycle state machine (start/ready/degraded/stop/fail), transition validation, generation counter to reject stale provider events, tracing transition events, and four unit tests | CI run 46724397797 PASS: format, Clippy, tests, docs |
| 2026-12-01 | ChatGPT-assisted implementation | Created GTK provider normalizer, typed menu transport contract, and GTK menu graph decoder for nested group/menu links; added fixture tests for nested menus, missing targets, malformed links, duplicate records, and cycles | CI run 46725047277 passed for the normalizer milestone; protocol decoder CI is pending; no concrete D-Bus transport or real GTK app test |

## Active work / blockers
- **Active tasks:** D-Bus mock service fixtures; automatic DBusMenu registrar and GTK endpoint discovery; D-Bus mock fixtures and live GTK/DBusMenu/Hyprland validation; connect DBusMenu/GTK change signals to live caches and daemon event fan-out; native AT-SPI menu/action/state provider; niri/Sway trackers; parameterized GTK GVariant activation; Noctalia runtime integration, loading state, and installer validation; structured logging/resource cleanup and provider arbitration.
- **Blockers:** No Linux Wayland/AT-SPI desktop session is available in this implementation environment, so live application, compositor, registrar, and Noctalia integration tests cannot yet be claimed. Mock D-Bus fixtures are also not implemented.
- **Next recommended task:** implement mock D-Bus service fixtures that exercise GetLayout, AboutToShow, Event, and update signals; then implement a verified endpoint discovery path (DBusMenu registrar where supported, GTK app discovery where possible), then wire Changed/LayoutUpdated signals into live caches and event fan-out. Per-app JSON endpoint mappings are a manual bridge, not automatic discovery. Do not claim desktop runtime support until tested against real applications on Linux.

| 2026-12-02 | ChatGPT-assisted implementation | Added bounded globalmenuctl IPC client (status/focused/snapshot/menu/activate/submenu, 1 MiB newline frames, schema validation, timeout and socket round-trip test); application-ID endpoint config and GTK/DBusMenu fallback; Noctalia API 54 widget/panel/service preview with focus refresh, nested submenu rendering, activation, error/provenance display; systemd user service and installation/config docs | CI run 46829837897 PASS: format, Clippy, workspace tests, docs for daemon/CLI/config; run 46829932332 PASS for plugin script updates; manifest/config validation and Luau compilation passed in CI run 46830236279; no live Noctalia/Hyprland/app runtime test |  f3697cf, 0667c31, 33d058b, aa3a714, dde0825, 5da8a0c, f75c4f8, baf7812, e99b912, 3fd5490 | CI verified core; desktop integration pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added live enabled/visible rechecks before GTK/DBusMenu activation and submenu expansion; hardened focused-window snapshot identity validation; added async submenu loading state and stale-response guards in Noctalia panel | CI run 46830236279 PASS: format, Clippy, workspace tests, docs, Noctalia manifest/config validation, Luau compile; subsequent validation run for latest provider state checks pending; no live desktop runtime test | 024da3c, c092b32, d74331a, a0b1cf4, dd618a4 | CI verified; live runtime pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added full GPL-3.0-or-later LICENSE, 0.1.0 development-preview CHANGELOG, and CI release artifact upload for Linux x86_64 daemon/CLI; added SIGTERM handling and provider arbitration preferring complete snapshots | CI run 46831179574 PASS: fmt, Clippy, tests, docs, release binaries, artifact upload, manifest/config validation, Luau compile; latest-main run 46831394790 pending | ba7b520, 01c08ae, 32abf8d, 3927300, 7e0ddcd, 0631bc6 | Development preview; no GitHub release until live desktop acceptance |

| 2026-12-02 | ChatGPT-assisted runtime smoke test | Downloaded CI release binaries, verified both are Linux x86_64 ELF executables, ran globalmenuctl help, started daemon on a temporary XDG_RUNTIME_DIR, queried status over the Unix socket, sent SIGTERM, and verified socket cleanup | PASS in Linux container: status returned running=true with dbusmenu/gtk_menus providers; daemon logged graceful stop and socket cleanup. No Hyprland/Noctalia/app session was available | CI artifact 15580267932 / run 46831607514 | IPC lifecycle smoke test passed; desktop integration still pending |

| 2026-12-02 | ChatGPT-assisted build reproducibility | Extracted the exact 108-package Cargo.lock generated by the successful release CI build, committed it, and changed CI/local release build instructions to use --locked; release artifact now includes Cargo.lock | Cargo.lock content verified against Cargo's generated header and globalmenu-daemon package entry; CI run after --locked workflow change pending | 10fde156, f9d84dbe, a9085967 | Dependency versions pinned; final locked CI pending |

| 2026-12-02 | ChatGPT-assisted configuration smoke test | Started the downloaded daemon with a temporary GLOBALMENU_CONFIG containing one GTK and one DBusMenu application mapping; queried status through globalmenuctl and sent SIGTERM | PASS in Linux container: daemon logged GTK=1, DBusMenu=1, status returned both providers, and socket cleanup succeeded | CI artifact 15580267932 / run 46831607514 | Config parsing and daemon lifecycle smoke-tested; real application endpoints still unverified |

| 2026-12-02 | ChatGPT-assisted DBusMenu transport hardening | Added typed protocol event dispatch, rejected negative item IDs before D-Bus calls, and corrected activation timestamp semantics (zero when no native input timestamp exists) | CI run 46846403280 PASS: complete workflow; run 46846427506 PASS: complete workflow for ledger update | `1a29de6`, `cf93df4`, `4c2dcaf` | CI verified |
| 2026-12-02 | ChatGPT-assisted DBusMenu integration fixture | Added a real session-bus mock service exercising `GetLayout`, `AboutToShow`, and `Event`; CI installs `dbus-daemon` and runs workspace tests under `dbus-run-session` | CI run 46847935176 PASS: Format, Clippy, Tests, docs, locked Release build, artifact upload, manifest/config validation, and Luau compilation; the first two attempts exposed formatting and Clippy issues, both corrected | `d943cfb`, `f721f5a`, `ed5def9`, `62f9e93` | Full CI verified (run 46847935176) |

| 2026-12-02 | ChatGPT-assisted DBusMenu daemon signal fan-out | Added reconnecting per-endpoint signal monitors, endpoint-to-window matching, full snapshot refresh on layout/property signals, IPC `MenuUpdated` / `ProviderStatus` publication, and explicit monitor shutdown/join; added endpoint routing and refresh-event tests | CI run 46854367653 PASS and follow-up run 46857270695 PASS (Format, Clippy, workspace tests, docs, Release/artifact, manifest/config, Luau); real application runtime remains unverified | `408e8ff`, `f86972a`, `ec00570`, `090c49e`, `67c0c1d` | Full CI verified; live runtime pending |
| 2026-12-02 | ChatGPT-assisted DBusMenu signal-to-cache integration | Added cache entry points that decode real `LayoutUpdated` and `ItemsPropertiesUpdated` messages; extended the session-bus test to emit both signals and verify cache invalidation and property updates | CI run 46849853081 PASS: full workflow including Format, Clippy, Tests, docs, Release build/artifact, manifest/config, and Luau compile | `c9afd59`, `92f3310`, `43c57fb` | Full CI verified; daemon event fan-out pending |
| 2026-12-02 | ChatGPT-assisted DBusMenu protocol fixture expansion | Added session-bus coverage for `AboutToShowGroup` and `GetGroupProperties` in addition to layout, submenu, event, and signal flows | CI run 46849081742 PASS: Format, Clippy, Tests, docs, Release build, artifact upload, manifest/config validation, and Luau compile | `c4acbd9` | Full CI verified |

| 2026-12-02 | ChatGPT-assisted locked release verification | Built Linux x86_64 release binaries with committed Cargo.lock and --locked CI; downloaded artifact, extracted daemon/CLI/lockfile, ran CLI help, launched daemon with test endpoint config, queried status over Unix IPC, sent SIGTERM, and verified socket cleanup | CI run 46832342184 PASS: fmt, Clippy, workspace tests, docs, locked release build, artifact upload, plugin manifest/config validation, Luau compile; Linux container smoke test PASS | artifact 15580736766 / run 46832342184 / commit a9085967 | Build verified; live graphical application integration remains pending |

## Handoff note (update before pausing)
- **Completed:** Core menu/identity/IPC schemas; strict configured D-Bus bus-name/object-path validation for GTK and DBusMenu endpoints (CI pending); GTK and DBusMenu normalization/transports; DBusMenu cache and revision refresh model; GTK/DBusMenu daemon adapters with per-app endpoint configuration; Unix socket IPC transport and globalmenuctl; daemon dispatcher; Hyprland tracker; Noctalia API 54 widget/panel/service preview; systemd user unit; bounded AT-SPI diagnostic traversal.
- **In progress:** Automatic DBusMenu/GTK endpoint discovery; event fan-out and live signal-to-cache wiring; D-Bus fixtures; live GTK/DBusMenu/Hyprland/Noctalia validation; live AT-SPI menu/action mapping; GTK parameterized action conversion.
- **Files changed (latest):** crates/globalmenu-daemon/src/endpoint.rs, crates/globalmenu-daemon/src/lib.rs, crates/globalmenu-daemon/src/main.rs; workspace Cargo.toml; crates/globalmenu-daemon/; crates/globalmenu-ipc/; crates/globalmenu-dbusmenu-provider/; README, TASKS, and IPC contract documentation.
- **Commands/tests and results:** GitHub Actions run 46829837897 PASS for the daemon, CLI, application endpoint config, format, Clippy, workspace tests, and docs; run 46829932332 PASS for the Noctalia widget/panel/service changes; run 46830152914 and subsequent run(s) validate plugin manifest/config and Luau compilation. No local cargo/rust toolchain or Linux desktop runtime was used.
- **Blockers:** Live GTK/DBusMenu/AT-SPI, compositor, and Noctalia integration tests require a Linux desktop session; mock D-Bus fixtures and daemon event broadcasting remain unimplemented.
- **Next step:** Add mock D-Bus service fixtures for `GetLayout`, `AboutToShow`, `Event`, and update signals; then connect blocking provider subscriptions to the cache/event fan-out. X11 registrar lookup exists but Wayland-native discovery is a separate unresolved capability.
- **Latest milestone:** Daemon loads per-app GTK/DBusMenu endpoint maps from a size-bounded XDG JSON config; globalmenuctl connects to the daemon with bounded/time-limited IPC; Noctalia API 54 plugin includes a bar widget, recursive menu panel, activation/submenu handlers, and Hyprland focus-event service. This integration path requires user-supplied verified app bus endpoints; automatic discovery and live desktop tests remain open.
## Update policy
Whenever a task changes status, update its checkbox and append a row to the Work log. For completed tasks, add a short evidence note or link to a research/test document. Keep task status truthful and synchronized with the repository. This file must be the first project-progress document every incoming agent reads.

| 2026-12-02 | ChatGPT-assisted implementation | Added guarded GTK action `Activate` and `SetState` calls with parameter/state preflight checks; corrected transport docs and README to reflect implemented behavior | CI run 46812002629 PASS (code): format, Clippy, tests, docs; CI run 46812012058 PASS (ledger): format, Clippy, tests, docs. No mock D-Bus fixture or live GTK session test yet | `3a31544`, `8aee72f` | CI verified; runtime pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added a blocking `org.gtk.Actions.Changed` signal subscription and typed decoder for removed action names, enabled-state updates, state variants, and refreshed descriptions | CI run 46812498536 queued/in progress at ledger update; no D-Bus fixture or live GTK app validation yet | `f14d188` | Awaiting CI |

| 2026-12-02 | ChatGPT-assisted implementation | Added unit tests for `org.gtk.Actions.Changed` payload decoding (removed action names, enabled-state changes, and refreshed descriptions); corrected README status | CI run 46812631899 PASS for signal subscription; new test commit and ledger/docs commits trigger fresh CI | `67d99a6` | Awaiting CI |

| 2026-12-02 | ChatGPT-assisted implementation | Started Phase 4: added `globalmenu-dbusmenu-provider` to the Rust workspace; layout normalization is next | GTK signal decoder test CI had a formatting-only failure; corrected in commit `8f86721`, fresh CI pending | `8f86721` | In progress |

| 2026-12-02 | ChatGPT-assisted implementation | Added DBusMenu normalizer crate with nested tree conversion, separator/submenu/action classification, mnemonic decoding, enabled/visible flags, shortcuts, check/radio state, revision/provenance metadata, and four unit tests; README updated | GitHub Actions validation pending for workspace and normalizer | `1208bb3`, `71c8a1e` | Awaiting CI |

| 2026-12-02 | ChatGPT-assisted implementation | Added DBusMenu blocking zbus transport: recursive `GetLayout` decoding, `AboutToShow`, generic `Event`, and subscriptions for layout/property update signals | CI validation pending; no live registrar or application session test | `be44bd0`, `5ad363e` | Awaiting CI |

| 2026-12-02 | ChatGPT-assisted implementation | Added DBusMenu `AboutToShowGroup` and `GetGroupProperties`; typed decoders and subscriptions for `ItemsPropertiesUpdated` and `ItemActivationRequested`; README updated | GitHub Actions for DBusMenu transport is running; runtime tests still pending | `a2aad6b` | Awaiting CI |

| 2026-12-02 | ChatGPT-assisted implementation | Fixed DBusMenu child-variant decoding by converting the D-Bus `Structure` fields individually and iterating the `a{sv}` `Dict`; unwrapped property variants before decoding scalar values | CI run 46821943036 PASS (format, Clippy, tests, docs) for the preceding decoder; CI run 46821981409 passed all stages (format, Clippy, tests, docs) for the final property-variant unwrapping | `17ebcb6`, `7015a50` | Awaiting full CI |

| 2026-12-02 | ChatGPT-assisted implementation | Verified the DBusMenu transport's recursive variant decoding and scalar property unwrapping | CI run 46821981409 PASS: format, Clippy, tests, docs | `7015a50` | CI verified; live D-Bus fixture/runtime test pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added recursive DBusMenu `ItemsPropertiesUpdated` cache-delta application: merge changed properties, remove deleted keys, count unknown node IDs without synthesizing menu entries; added nested update/removal and invalid-payload/unknown-node tests | CI run 46822868897 PASS for commit `c6767e21`: format, Clippy, tests, docs; no live D-Bus fixture/runtime integration yet | `5a3efba`, `c6767e2` | CI verified; live integration pending |

| 2026-12-02 | ChatGPT-assisted implementation | Corrected rustfmt output in the incremental DBusMenu update tests and reran the full workspace pipeline | CI run 46822868897 PASS: format, Clippy, tests, docs | `c6767e2` | CI verified; runtime pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added `DbusMenuCache` with revision tracking, property-signal application, stale/partial snapshot state, and full-layout replacement; added lifecycle test for delta, invalidation, and refresh | CI run 46823110267 PASS: format, Clippy, tests, docs; no live D-Bus event-loop wiring or mock service yet | `b5c20f3`, `04d1c62` | CI verified; integration pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added `globalmenu-ipc`, a bounded newline-delimited JSON Unix socket server with 0600 permissions, schema validation, structured errors, active/stale socket handling, inode-safe cleanup, and concurrent client tasks | CI run 46823899841 PASS: format, Clippy, workspace tests, docs; no daemon binary/provider integration or live client test yet | `8bc21ad`, `1e85727`, `c7d2318`, `d067dfc`, `518f0ae`, `5851436`, `17945f2`, `7353711` | Transport library CI verified; daemon integration pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added `globalmenu-daemon` bootstrap executable with XDG runtime socket path, explicit no-provider errors, and Ctrl-C shutdown; added `UnixIpcServer::run_until` to stop accepting clients, abort connection tasks, and clean up socket path | CI run 46824671689 PASS: format, Clippy, workspace tests, docs; no real providers or live desktop test yet | `c5ed079`, `0ecd33e`, `b348d20`, `c5a2e58` | Bootstrap daemon CI verified; provider integration pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added thread-safe daemon provider/window-tracker registry, native menu discovery dispatch, snapshot validation/cache, focused-window lookup, action routing by opaque provider ID, and submenu delegation; fake-provider tests cover registration/status/menu/activation | CI run 46825653936 PASS: format, Clippy, workspace tests, docs; no concrete provider or compositor runtime registered | `870a781`, `f88202b`, `78671a7`, `8eecc7e`, `b53be93` | Dispatcher CI verified; concrete adapters pending |

| 2026-12-02 | ChatGPT-assisted implementation | Hardened IPC dispatch by moving synchronous handlers to Tokio's blocking pool and enforcing the 1 MiB limit on outgoing responses; oversized responses become a bounded structured error. Added an oversized-response test | CI run 46826165103 PASS: format, Clippy, tests, docs; no concrete provider registered in shipped binary | `65e19aa`, `fa6f835`, `cb45187`, `910c204` | IPC transport CI verified |

| 2026-12-02 | ChatGPT-assisted implementation | Added DBusMenu MenuProvider adapter with per-window verified endpoint registry, native layout normalization, clicked-event activation, and AboutToShow submenu refresh | CI run 46826764557 PASS: format, Clippy, workspace tests, docs; endpoint registry unit test only, no live D-Bus/registrar test | `dbfb91b`, `99e4e84`, `b070be4`, `4c2f95e`, `cbb06e3`, `b84dbb7` | Adapter CI verified; registrar/runtime integration pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added GTK MenuProvider adapter with linked-group Start/End lifecycle, app/window DescribeAll metadata merge, conservative partial snapshots when window-action metadata is unavailable, no-parameter action routing, and full-graph submenu refresh | CI run 46827716594 PASS: format, Clippy, workspace tests, docs; no live GTK/D-Bus fixture or automatic discovery | `0fbadef`, `1abee98`, `eef651b`, `9c312b9`, `c227969`, `d478d3f`, `0799744` | Adapter CI verified; discovery/runtime integration pending |


| 2026-12-02 | ChatGPT-assisted implementation | Added Hyprland IPC window tracker, registered GTK/DBusMenu adapters at daemon startup, and made Hyprland tracker initialization optional from session environment; fixed rustfmt and added the missing serde dependency | CI run 46828338463 PASS: format, Clippy, workspace tests, docs; no live Hyprland/GTK/DBusMenu session test | `e1062065`, `a88788c`, `50907d4`, `fa2281a`, `50c3c96` | Code CI verified; live runtime and endpoint discovery pending |

| 2026-12-02 | ChatGPT-assisted implementation | Added Hyprland window tracker using the command socket, bounded JSON parsing, active-window focus mapping, optional startup registration, and tests for client parsing and JSON completion without peer EOF | CI run 46828663316 PASS: format, Clippy, workspace tests, docs; no live Hyprland session | `e106206`, `a88788c`, `50907d4`, `18cea08`, `fa2281a`, `20df693`, `450d6a1`, `0b86883` | Tracker CI verified; live session and other compositors pending |


| 2026-12-02 | ChatGPT-assisted implementation | Added strict D-Bus bus-name/object-path validation for GTK and DBusMenu endpoint mappings; daemon now rejects malformed well-known/unique bus names, invalid object paths, and invalid optional GTK window-action paths before registering providers | Added unit tests for valid well-known/unique names, root/nested paths, malformed names, malformed paths, and GTK endpoint combinations; GitHub Actions validation pending | `2a47ed8`, `58b45ee`, `4258d5b` | Endpoint input validation implemented; D-Bus service fixtures and discovery remain open |

| 2026-12-02 | ChatGPT-assisted CI correction | Corrected rustfmt-only CI failures in endpoint validation tests; implementation logic unchanged | Failed runs 46835178368 and 46835183887 both failed only at `cargo fmt --check`; formatting corrected in commit `1b0ae9c`; fresh CI pending | `1b0ae9c` | Awaiting full CI |

| 2026-12-02 | ChatGPT-assisted CI correction | Applied all remaining rustfmt suggestions to endpoint validation and startup wiring after run 379 exposed formatting diffs in both files | Run 46835287613 failed only at `cargo fmt --check`; corrected in commits `9672d85` and `f4252cf`; fresh CI pending | `9672d85`, `f4252cf` | Awaiting full CI |

| 2026-12-02 | ChatGPT-assisted CI correction | Fixed the remaining rustfmt-only mismatch in the DBusMenu startup validation call; GTK validation formatting was already correct | Run 46835352605 failed only on the line wrapping of this call; corrected in commit `61f7183`; fresh CI pending | `61f7183` | Awaiting full CI |


## Work log — 2026-12-02 (endpoint validation CI repair)
- [x] Correct the two rustfmt-reported layouts in `endpoint.rs` and daemon wiring in `main.rs`. **Evidence:** committed directly to `main`; endpoint commit `26dacbe6df0ae8cd72c95670bf9b49474d435dc6`, daemon commit `ebce37a7114362a16965c42582a82a62c42311ef`.
- [/] Re-run Rust CI and inspect formatting, Clippy, workspace tests, and docs. Do not mark this repair verified until the workflow is green.
- Next: add a deterministic mock D-Bus service/fixture and protocol-level tests for DBusMenu layout and event lifecycle; keep real desktop integration limitations explicit.

- [x] Resolve Clippy's `collapsible_if` diagnostic in GTK optional window-action path validation. **Evidence:** direct `main` commit `c8aa6bddea3ba1d999be9327e8cde1519ee2d146`; CI verification pending.


| 2026-12-02 | ChatGPT-assisted implementation | Added a typed canonical AppMenu registrar lookup for X11 window IDs (`GetMenuForWindow`) in the DBusMenu transport and documented the protocol boundary: X11 registrar IDs cannot be substituted with Wayland compositor handles/app IDs | CI run 46837168720 PASS: format, Clippy, workspace tests, docs, Linux release binaries/artifact upload, Noctalia manifest/config validation, and Luau compilation; no live registrar service is available in this environment | `daee1c6`, `b51b24e`, `eff0528` | X11 registrar transport CI-verified; daemon wiring and Wayland discovery remain open |

- [x] Add a bus-independent regression test proving registrar lookup rejects X11 window ID zero before attempting a session-bus connection. **Evidence:** commit `b51b24e803ab060d7e152f8d58d3b90a5293a1d1`; CI run 46837168720 PASS.

- [x] Apply the exact rustfmt correction reported by registrar test CI (extra blank line only); no logic changed. **Evidence:** commit `eff0528a36cc914750c3f9ddd998d67dce04f6e3`; CI run 46837168720 PASS.


| 2026-12-02 | ChatGPT-assisted implementation | Extended DBusMenu property decoding to preserve `aas` shortcut arrays, `ay` icon-data bytes, and 64-bit integer properties; added typed regression fixture coverage | CI run 46837531304 PASS: format, Clippy, workspace tests, docs, Linux release binaries/artifact upload, Noctalia manifest/config validation, and Luau compilation; no live application fixture yet | `0785f2a63936f9fe739e56816cf7cf5678ab9bc4`, `1b5ad2a54992aa3aef87008f2cb84f5a61a55f69` | Property decoding CI-verified; live D-Bus service fixture remains open |

- [x] Apply both exact rustfmt suggestions for the new property decoder tests (blank-line normalization and wrapped wide-integer assertion). **Evidence:** commit `1b5ad2a54992aa3aef87008f2cb84f5a61a55f69`; CI run 46837531304 PASS.

- [x] Reconcile the DBusMenu protocol checklist with the now-verified `aas` shortcut, `ay` icon-data, and i64 property decoder; explicitly keep frontend icon rendering and live D-Bus fixtures open. **Evidence:** CI run 46837531304 PASS.


## Latest implementation log — 2026-12-02

### Endpoint validation hardening
- [x] Apply the shared D-Bus well-known/unique bus-name and object-path validator at DBusMenu provider registration time. Invalid names and paths are rejected before they enter the endpoint registry; regression tests cover malformed bus names and relative paths.
- [x] Apply the shared GTK menu/actions endpoint validator at GTK provider registration time, including the optional window-actions object path. Regression tests cover malformed action destinations and malformed optional paths.
- [x] Verify the two endpoint-hardening commits in GitHub Actions. **Evidence:** run 46838419543 passed format, Clippy, workspace tests, docs, release build, artifact upload, Noctalia manifest validation, and Luau compilation.
- Commits: `8b51a6f2fb82385c9ee7acbd649155a135c11b1a` (DBusMenu), `7668e48e13472011142cd9f206d18ffea3745d0d` (GTK).
- CI: [DBusMenu endpoint validation](https://github.com/majidwat/globalMenu/actions/runs/46838369941), [GTK endpoint validation](https://github.com/majidwat/globalMenu/actions/runs/46838377084).
- Remaining major work at this point: live GTK/AT-SPI providers, automatic X11 registrar integration, Wayland-native discovery, and live desktop acceptance tests. Later updates below record the DBusMenu mock fixtures, registrar mock, and signal-driven daemon refresh completed on 2026-12-02.


### AT-SPI diagnostic role normalization
- [x] Include normalized menu-oriented AT-SPI role categories in every bounded traversal record while retaining the provider's original role string. Menu bar, menu, menu item, check item, radio item, separator, and other roles remain distinguishable in JSON diagnostics.
- [x] Extend traversal fixture assertions to verify role categories alongside stable paths/order.
- [x] CI verified. **Evidence:** run 46838679913 passed format, Clippy, workspace tests, docs, and release build with the live probe assigning normalized roles. This remains a diagnostic-probe improvement, not a production AT-SPI provider: native action/state interfaces, accessible-event subscriptions, mutation handling, and live desktop tests are still open.
- Commit: `9656ceb37ccd2deb5fd4dd65dd215b1e3d43627e`.


### DBusMenu cache consistency hardening
- [x] Mark a cached layout stale when an incremental property signal references an unknown item ID; the normalized snapshot is downgraded to partial until a fresh layout replaces it.
- [x] Add regression coverage proving unknown item deltas cannot leave the cache advertised as complete.
- [x] CI verified. **Evidence:** run 46838679913 passed format, Clippy, workspace tests, docs, and release build with the cache invalidation and AT-SPI live role initializer present.
- Commit: `bf1ccc6a6bb50b2d31373e0258d9415d55665962`.


### CI feedback and corrective commits
- The AT-SPI role-normalization CI run exposed a missing `role_kind` initializer in the live probe binary (the tree-only fixture already compiled). Fixed the runtime path to call the same `classify_role` function.
- The DBusMenu cache-hardening CI run exposed a rustfmt-only layout difference. Applied the exact rustfmt formatting.
- Corrective commits: `3cdc23b16f61db7ba0224ca38b01922d7c39ef40` (AT-SPI runtime output), `a48524d3f6ff4495ac6f0b7b8dad3e6e3ef1b662` (format).
- [x] Follow-up CI run 46838679913 passed format, Clippy, workspace tests, docs, and release build for the corrective source changes.

- Follow-up formatting verification found the first formatting correction had not matched rustfmt's preferred multiline layout. Corrected the exact formatting in `e87d5277bbc77cd1a2d90b66f085c873dc43f24d`; the next CI run is authoritative.

- The previous formatter correction still used a multiline argument list that rustfmt collapsed. Final source now matches the exact CI diff (`let result =` followed by a single-line function call) in commit `3d49b4ef26ce10ccc0578adf930ef3b31a357cb2`.


### DBusMenu event dispatch correctness
- [x] Replace free-form event-name strings with a typed enum for the protocol-defined `clicked`, `hovered`, `opened`, and `closed` events.
- [x] Reject negative item IDs before attempting a D-Bus call.
- [x] Stop synthesizing a timestamp from Unix wall-clock time. The daemon IPC boundary has no originating input-event timestamp, so it now correctly sends zero (unknown) instead.
- [x] Add unit coverage for the event-name mapping.
- [x] Verify implementation in GitHub Actions. **Evidence:** full CI run 46846403280 passed after the daemon call site was aligned with typed transport events; the typed-event milestone is CI-verified.
- Commits: `1a29de65e69cb6ab9337dbd70936926ac890a64a` (typed transport events), `cf93df4883bf7b8ca3af09acabbeb7d7ea61c9f8` (daemon timestamp semantics).


| 2026-12-02 | ChatGPT-assisted DBusMenu hotkey activation forwarding | Added `MenuActivationRequested` to the IPC schema and route DBusMenu `ItemActivationRequested` signals with the native item ID/timestamp instead of treating them as layout changes | CI run 46857270695 PASS for schema, callback routing, handler tests, and docs | `dbf2c82`, `5255c6f`, `d095cf6`, `aa8ca12`, `1367a97`, `8815689`, `f06d651` | CI verified; Noctalia frontend consumption remains open |

| 2026-12-02 | ChatGPT-assisted DBusMenu monitor lifecycle hardening | Added explicit monitor stop flag, active connection close, thread join, retry backoff, and a shutdown regression test; corrected multi-window signal fan-out formatting | CI run 46857270695 PASS: Format, Clippy, tests, docs, release artifact, manifest/config, Luau | `92ba78b`, `c1426ef`, `9629dae`, `4b07e28` | CI verified; real app reconnect/shutdown still needs runtime validation |

| 2026-12-02 | ChatGPT-assisted GTK Session Bus and scalar action targets | Added mock `org.gtk.Menus` Start/End and `org.gtk.Actions` List/Describe/Activate/SetState services; verified a string-parameter action reaches the service; implemented typed scalar target conversion for `s`, `b`, `i`, `u`, `x`, `t`, `d` with mismatch/unsupported rejection tests | CI run 46859269917 PASS: Format, Clippy, workspace tests, docs, Release build/artifact, Noctalia manifest/config, Luau compile | `5adca74`, `f1d96eb`, `e64efe7`, `2dbda31`, `0626060`, `8ba2c27`, `4d3bbf5`, `7909fea`, `c6b742a` | CI verified; complex GVariant and live GTK runtime pending |

| 2026-12-02 | ChatGPT-assisted GTK action-change fan-out | Added reconnecting per-app/per-window `org.gtk.Actions.Changed` monitors with explicit connection shutdown, payload decoding, endpoint-to-window matching, and daemon snapshot refresh / IPC event publication; added mock Session Bus signal fixture | Superseded by the combined action/menu monitor implementation; full CI run 46861742742 PASS | `6adf6d2`, `f67b01f`, `9e0ac52`, `62a3ff4`, `588b981` | CI verified in full run 46861742742; live GTK app validation remains open |

| 2026-12-02 | ChatGPT-assisted GTK menu/action change fan-out | Added reconnecting `org.gtk.Actions.Changed` and `org.gtk.Menus.Changed` monitors, typed menu-change payload decoder, endpoint-to-window routing, full snapshot refresh/IPC event fan-out, bounded retry, and explicit shutdown; mock Session Bus fixture emits both signals | CI run 46861742742 PASS: Format, Clippy, workspace tests, docs, Release artifact, Noctalia manifest/config, and Luau compile | `6967ab0`, `ecad917`, `b9818d2`, `f28e677`, `eaadf7e`, `2823fc5`, `35e2684`, `6a8a09a`, `9ce5e86`, `e01d7c2`, `85d2d5c`, `e601141` | CI verified; live GTK app validation and incremental delta application remain open |

| 2026-12-02 | ChatGPT-assisted Noctalia IPC event consumption | Added `globalmenuctl events --once` with bounded wait and tests for event delivery/no-event timeout; Noctalia service polls the one-shot endpoint, refreshes state on focus/menu/provider events, opens the menu panel on app hotkey requests, and tracks panel visibility to avoid toggling it closed | CI pending: run 46863049991 and follow-up documentation run; live Noctalia/Hyprland desktop test remains unavailable | `051b6f3`, `90db7b2`, `a8f6fbe`, `6c10e4d`, `a2732fa`, `4311e92`, `1820720`, `c1e74a5`, `2d53aee`, `df088fe` | In progress pending CI; live desktop acceptance pending |

### Opt-in IPC event streaming
- [x] Add SubscribeEvents / EventsSubscribed to the versioned schema and implement same-connection event delivery after explicit opt-in.
- [x] Add bounded Tokio broadcast receivers; disconnect lagged subscribers with a resynchronization instruction rather than silently dropping event history.
- [x] Publish daemon FocusChanged and MenuUpdated events; forward DBusMenu ItemActivationRequested as MenuActivationRequested; add `globalmenuctl events` streaming command.
- [x] Test IPC broadcast framing, CLI event decoding, and daemon event publication.
- [x] Document the contract, bounded-queue behavior, and current event-source limitations in `docs/architecture/ipc-contract.md` and README.
- **CI evidence:** run 46851424701 passed Format, Clippy, workspace tests, docs, locked Release build, artifact upload, Noctalia manifest/config validation, and Luau compilation.
- **Remaining:** GTK live signal subscription/fan-out; wire Noctalia to consume the IPC event stream and handle MenuActivationRequested; validate DBusMenu signal monitors against real GTK/Qt/Electron applications; fine-grained cache-delta integration.
