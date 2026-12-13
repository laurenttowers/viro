# Viro

Viro is a standalone, read-only Markdown knowledge browser for Windows 11, built with Rust, eframe/egui and wgpu on DirectX 12. It needs no Obsidian installation, account, browser engine or remote service. The repository also ships `viro-mcp`, a local MCP server that exposes the same vault index to agents.

## Build and run

Requires stable Rust with the MSVC target, the Visual Studio C++ build tools and the Windows SDK. The build script uses the SDK resource compiler to embed the app icon and version info.

```powershell
cargo build --release --locked
.\target\release\viro.exe                          # startup or most recent vault
.\target\release\viro.exe --vault "D:\My Vault"    # explicit vault
.\target\release\viro.exe --check                  # print index counts, no UI
```

| Flag | Effect |
| --- | --- |
| `--vault PATH` | Open this folder. Without it, Viro opens the startup vault from **Settings → Vault**, else the most recently opened vault, else the working directory. |
| `--profile NAME` | Use a separate named workspace for this vault (1–40 letters, digits, `-` or `_`). |
| `--safe-mode` | Disable all local extension providers and Luau plugins for this session. |
| `--check` | Index the vault and print note, link, attachment and unresolved counts without opening the UI or saving workspace data. |

## Features

- **Reader**: headings, lists, tasks, tables, callouts, code, footnotes, internal links and local embeds. Code is never executed and external links are inert. **More → Open in Obsidian** is the only hand-off.
- **Graph**: Barnes–Hut force layout with instanced GPU rendering. Filter by domain, degree, tags, attachments, unresolved targets and orphans. Includes path finding, local graphs and lenses (domain clusters, communities, cross-domain bridges, timeline).
- **Search**: terms, quoted phrases, `OR`, parentheses, exclusions, regular expressions and the `alias:`, `heading:`, `code:`, `file:`, `path:`, `tag:`, `content:`, `line:`, `block:`, `section:`, `task:`, `task-todo:`, `task-done:`, `match-case:` and `ignore-case:` operators, plus `[property:value]` queries.
- **Workspace**: tabs, nested splits (up to eight panes), named layouts, bookmarks, a customizable Home dashboard, a Library and a Database (list, table, gallery, Kanban, calendar and timeline, with CSV/JSON export) and a Canvas.
- **Settings** (Ctrl+,): themes, typography, navigation, graph, search, shortcuts and vault profiles, with personalization import and export.

### Extensions and Tier 4 Luau plugins

- **JSON extensions** (Ctrl+Shift+X → **Install JSON**) contribute commands, search aliases, Home widgets, palettes and icons. See [`examples/extensions`](examples/extensions).
- **Luau plugins** run sandboxed with declared permissions, SHA-256-bound approval, hot reload and quarantine on error. Install them per vault (`<vault>/.viro/plugins/<id>/`) or globally (`%LOCALAPPDATA%\viro\plugins\<id>\`). **Extensions → Community** fetches the registry only on request. See [the plugin guide](docs/VIRO_LUA_PLUGINS.md) and the [Vault Pulse](examples/plugins/vault-pulse) and [Quick Focus](examples/plugins/quick-focus) examples.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+P / Ctrl+O | Commands / quick switcher |
| Ctrl+H / Ctrl+Shift+X | Home / extensions |
| Ctrl+K / Ctrl+Shift+F | Vault search |
| Ctrl+F | Find in the current note |
| Ctrl+T / Ctrl+W / Ctrl+Shift+T | New, close or reopen tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Next or previous tab |
| Alt+Left / Alt+Right | Back or forward |
| Ctrl+D | Bookmark current location |
| Ctrl+G / Ctrl+Shift+G | Global or local graph |
| Ctrl+, | Settings |
| Ctrl+Plus / Ctrl+Minus / Ctrl+0 | Reader size |
| F11 / Esc | Fullscreen / dismiss overlay |
| F / L / Space (graph) | Fit, local view, freeze or resume |

## Storage

All state stays local under `%LOCALAPPDATA%\viro\`, scoped by a hash of the canonical vault path: `layout-<hash>.bin` holds graph positions and pins, `layout-<hash>.json` holds the workspace (schema 2). Workspaces saved by older versions still load, and fields this version no longer knows are ignored. Only one window can save a given vault and profile; other windows open read-only. Local state can contain private filenames and queries.

Graph and list colours come from each note's top-level folder. To pin a colour for a folder, add it to `%LOCALAPPDATA%\viro\domains.json`:

```json
{ "Projects": "#9b7bff", "Research": "#35e9dd" }
```

Folders not listed get a stable colour from the built-in palette. Viro reads the file at startup.

## Local MCP server

`viro-mcp` speaks newline-delimited JSON-RPC over stdio, opens no network ports and never writes to the vault.

```powershell
cargo build --release --locked --bin viro-mcp
.\target\release\viro-mcp.exe --vault "D:\My Vault"
```

- `search_notes`: fuzzy `query`, optional `limit` (1–100, default 20) and `offset`.
- `get_note`: a `note` title or vault-relative path. Returns metadata, a preview, an Obsidian URI and incoming and outgoing links. Pass `include_preview: false` to omit the preview.

To let Cargo rebuild while a client is connected, point the client at a copy outside `target`, for example `bin\viro-mcp.exe` (ignored by git).

## Development

```powershell
cargo fmt --check
cargo clippy --all-targets --locked
cargo test --locked
cargo build --release --locked
```

| Path | Contents |
| --- | --- |
| `src/parse` | Scanner, link extraction and resolver |
| `src/graph` | Graph snapshot and filters |
| `src/layout` | Force simulation worker |
| `src/ui` | egui application: reader, search, canvas, workspace, settings, extensions |
| `src/ui/extensions/lua` | Luau runtime, package validation and Community registry |
| `src/bin/viro-mcp` | MCP server |
| `tests/mcp.rs` | Stdio integration test for `viro-mcp` |

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
