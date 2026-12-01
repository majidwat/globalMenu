# Noctalia plugin-host API review (initial)

Date: 2026-12-01  
Status: Official documentation reviewed; exact host version/API and live plugin validation remain outstanding.

## Plugin system

Official docs describe plugins as a directory with `plugin.toml` plus one or more Luau entry scripts. Entry kinds include bar widgets, launcher providers, panels, shortcuts, desktop widgets, layer surfaces, and headless services. Each entry executes in an isolated Luau VM, off the UI thread, with per-call time budgets; plugin code is trusted code, not sandboxed from user authority.

Manifest requires plugin identity/name/version/API level. API levels are cumulative and should declare the lowest level required for the capabilities used. Manifest dependencies are informational metadata and do not prevent enabling a plugin automatically.

## Plugin lifecycle and development

Docs describe local path sources for development, hot reload of Luau scripts, and config reload for manifest changes. Plugin IDs are canonical and source precedence controls which copy is loaded. IPC can target widget instances, services, panels, and launcher entries using documented command forms.

## AmanCode22 compatibility facts

The Global Menu plugin declares `plugin_api = 26` and ships:
- bar widget `menubar`;
- panel `menu`;
- launcher providers `hud` and `menu-hud`;
- service `service`.

Its README declares external Python/D-Bus/GI dependencies and a companion daemon. The source review indicates a Python D-Bus/Wayland bridge separate from Luau UI entries. It is an existing plugin implementation and feature baseline, not a proof of universal native menu support.

## Integration implications for our project

- Shell UI should be a Noctalia plugin entry, not a fork or shell core patch, unless required API capabilities are missing.
- Keep provider discovery, D-Bus and Wayland logic in a separate Rust daemon/library or service entry. The UI should consume a stable normalized tree and send typed activation requests.
- Verify plugin API against the exact Noctalia version targeted for initial release; current docs and type-definition snapshots have version/API-level differences, so do not simply choose the newest API level.
- A UI widget, recursive popup panel, optional menu-search launcher provider, and service are plausible plugin entry boundaries.
- Keep the plugin manifest, settings, localization, and UI interaction semantics documented and testable.

## Sources

- Official plugin development overview: https://docs.noctalia.dev/noctalia/plugins/development/
- Manifest and entry types: https://docs.noctalia.dev/noctalia/plugins/development/manifest/
- Plugin API levels: https://docs.noctalia.dev/noctalia/plugins/development/plugin-api/
- Entry script lifecycle: https://docs.noctalia.dev/noctalia/plugins/development/entries/
- Workflow and local development: https://docs.noctalia.dev/noctalia/plugins/development/workflow/
- Current official plugin API definition: https://github.com/noctalia-dev/official-plugins/blob/main/noctalia.d.luau
- AmanCode22 plugin registry: https://noctalia.dev/plugins/community/global-menu
- AmanCode22 manifest: https://github.com/AmanCode22/global-menu/blob/main/plugin.toml

## Open verification

- Inspect the current API type definition and runtime host implementation for relevant widget, panel, launcher, service, IPC and UI capabilities.
- Validate API version compatibility against the user's intended Noctalia release.
- Build a small test plugin only after the backend architecture is selected; hot-reload and IPC behavior must be tested in a live shell.
