# Rust AT-SPI crate evaluation (initial)

Date: 2026-12-01  
Status: Documentation/API review complete; prototype and dependency lock evaluation not done.

## Candidate

The `odilia-app/atspi` crate is a higher-level, asynchronous, pure-Rust AT-SPI2 implementation using zbus. Documentation exposes accessible proxies, connection abstractions, event streams, interface/role/state types, action support, object references, and event registration/deregistration. The API requires an async runtime; Tokio integration is available as a feature, while other supported runtimes may be used. Feature availability and defaults vary between the current README/docs.rs pages and must be checked against the selected crate version and Cargo metadata before locking dependencies.

## Fit for globalMenu

- **Good fit:** menu traversal and action operations can use typed accessible proxies rather than hand-written raw D-Bus messages.
- **Events:** event-stream abstractions allow focus/object/window events to drive cache invalidation; register only needed event types and deregister on shutdown.
- **Connection:** AT-SPI uses the accessibility bus; do not assume the session bus. The crate provides connection helpers that discover/access the accessibility bus.
- **Object identity:** object references include bus/object information. Use stable refs while alive, but handle object invalidation and app restart.
- **Async:** avoid blocking the shell UI. Keep daemon/backend async and serialize only operations that require state ordering.
- **P2P:** crate documentation mentions direct peer connections as an optional capability. Evaluate only after the baseline bus implementation works; do not add it to the first prototype without measurable need.
- **Action API:** verify menu item Action interface names and DoAction behavior per toolkit. Do not assume action index 0 universally means click without checking the object's advertised action names.
- **Maintenance:** use the maintained crate and generated protocol types instead of reimplementing AT-SPI over raw zbus unless a gap is proven.

## Provisional dependency direction

Start prototype with the narrow AT-SPI crate features needed for:
1. connecting to the accessibility bus and registry;
2. querying accessible roles/names/children/states/interfaces;
3. enumerating/invoking actions;
4. receiving only required focus/menu/object events.

Then assess whether the same runtime and zbus connection can also serve our IPC and DBusMenu provider. Avoid pulling in extra UI or GTK dependencies in the daemon.

## References

- Crate docs: https://docs.rs/atspi/latest/atspi/
- Rust AT-SPI repository: https://github.com/odilia-app/atspi
- Connection and event-stream docs: https://docs.rs/atspi/latest/atspi/struct.AccessibilityConnection.html
- Feature flags / design: https://github.com/odilia-app/atspi#feature-flags
- Protocol overview: https://wiki.freedesktop.org/Accessibility/AT-SPI2/

## Still required

- Confirm feature flags for a pinned version via `cargo metadata` / crate manifest.
- Build a small AT-SPI probe in the workspace.
- Test traversal and actions against at least one Qt6 app and one GTK app.
- Measure cold startup, steady-state memory, focus-event latency, and bounded traversal.
- Check lazy menus, multi-window apps, missing accessibility bus, and app crashes.
