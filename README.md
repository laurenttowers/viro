<div align="center">

<img src="assets/readme/banner.svg" alt="Viro, a cozy local Markdown desk for Windows 11" width="100%">

<br>

**Your notes stay plain Markdown in your own folder. Viro just makes them feel at home.** 💜

No Obsidian install, no account, no browser engine and no remote service.<br>
Just Rust, egui and wgpu on DirectX 12, plus a tiny local MCP server for your agents.

<br>

[![CI](https://img.shields.io/github/actions/workflow/status/laurenttowers/viro/ci.yml?branch=main&style=for-the-badge&label=CI&labelColor=09090b&color=6346b4)](https://github.com/laurenttowers/viro/actions/workflows/ci.yml)
[![Version](https://img.shields.io/badge/version-0.1.0-c2a8ff?style=for-the-badge&labelColor=09090b)](Cargo.toml)
[![Rust](https://img.shields.io/badge/Rust-2021-c2a8ff?style=for-the-badge&logo=rust&logoColor=white&labelColor=09090b)](https://www.rust-lang.org/)
[![Windows 11](https://img.shields.io/badge/Windows_11-DirectX_12-c2a8ff?style=for-the-badge&labelColor=09090b)](#-quick-start)
[![MCP](https://img.shields.io/badge/MCP-local_%26_read--only-c2a8ff?style=for-the-badge&labelColor=09090b)](#-local-mcp-server)
[![License](https://img.shields.io/badge/license-Apache_2.0-c2a8ff?style=for-the-badge&labelColor=09090b)](LICENSE)

<br>

[✨ Features](#-features) · [🚀 Quick start](#-quick-start) · [🎨 Themes](#-themes) · [🎹 Shortcuts](#-keyboard-shortcuts) · [🧩 Plugins](#-extensions-and-luau-plugins) · [🤖 MCP](#-local-mcp-server) · [🔧 Development](#-development)

</div>

<br>

## 📸 A peek inside

<!-- Swap this sketch for real screenshots or a GIF when you have them, for example assets/readme/library.png, split.png and graph.png. -->
<p align="center">
  <img src="assets/readme/preview.svg" alt="A sketch of Viro with the Library, a note open in Split view and the graph" width="92%">
</p>

## ✨ Features

<table>
  <tr>
    <td width="33%" valign="top">
      <h3>✍️ Read, Write, Split</h3>
      One buffer drives source and preview side by side. Type <code>[[</code> for link suggestions, click a rendered task to tick it, and drag the divider to taste.
    </td>
    <td width="33%" valign="top">
      <h3>🕸️ A GPU graph</h3>
      Barnes–Hut force layout with instanced GPU rendering. Filter by domain, degree, tags, attachments, unresolved targets and orphans, then try path finding, local graphs and lenses.
    </td>
    <td width="33%" valign="top">
      <h3>🔎 Search that speaks</h3>
      Phrases, <code>OR</code>, regex and operators like <code>tag:</code>, <code>heading:</code>, <code>task-todo:</code> and <code>[property:value]</code>. Press <b>Alt+Enter</b> to edit a result in place.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>🗂️ A workspace that remembers</h3>
      Tabs, nested splits up to eight panes, named layouts, bookmarks and a customizable Home dashboard.
    </td>
    <td valign="top">
      <h3>📚 Library, Database, Canvas</h3>
      See notes as a list, table, gallery, Kanban, calendar or timeline, export to CSV or JSON, and lay ideas out on a Canvas.
    </td>
    <td valign="top">
      <h3>🛟 Gentle on your words</h3>
      Autosave after eight quiet seconds, draft checkpoints, conflict compare and <b>Save a copy</b>. Viro never regenerates your Markdown from the preview.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <h3>🧩 Extensions and Luau</h3>
      JSON extensions add commands, widgets and palettes. Luau plugins run sandboxed with declared permissions, SHA-256 approval and hot reload.
    </td>
    <td valign="top">
      <h3>🤖 Agent friendly</h3>
      <code>viro-mcp</code> shares the same vault index over stdio. It opens no network ports and never writes to your notes.
    </td>
    <td valign="top">
      <h3>🔒 Calm and private</h3>
      Code blocks are never executed and external links are inert. Hand-offs to Explorer or Obsidian only happen when you choose them under <b>More</b>.
    </td>
  </tr>
</table>

## 🚀 Quick start

You'll need stable Rust with the MSVC target, the Visual Studio C++ build tools and the Windows SDK. The build script uses the SDK resource compiler to embed the app icon and version info.

```powershell
cargo build --release --locked
.\target\release\viro.exe                          # startup or most recent vault
.\target\release\viro.exe --vault "D:\My Vault"    # explicit vault
.\target\release\viro.exe --check                  # print index counts, no UI
```

| Flag | What it does |
| --- | --- |
| `--vault PATH` | Open this folder. Without it, Viro opens the startup vault from **Settings → Vault**, else the most recently opened vault, else the working directory. |
| `--profile NAME` | Use a separate named workspace for this vault (1–40 letters, digits, `-` or `_`). |
| `--safe-mode` | Disable all local extension providers and Luau plugins for this session. |
| `--check` | Index the vault and print note, link, attachment and unresolved counts without opening the UI or saving workspace data. |

## 📝 Your first note

Open a folder and press **Ctrl+N**. Enter a name or a relative path such as `Field notes/Tide pools` in an existing folder, or use **New note here** on an Explorer folder. Viro creates an ordinary UTF-8 `.md` file right away and opens Split. Duplicate names, reserved Windows names and paths outside the space are rejected, and cancelling before you create leaves the folder untouched.

Choose **Read**, **Write** or **Split** above a note. Drag the divider to resize, or double-click it to reset. Narrow windows stack the panes. Type `[[`, then use the arrow keys and Enter to choose a target, keep an unresolved link or create the missing note. Esc dismisses suggestions. Source editing supports standard Markdown, including front matter and constructs that have no special rendering.

The working text and preview are shared by path, so focus a pane to edit it. Search, graph, backlinks and collections use the last indexed files and refresh after a save. Try `tag:research task-todo:trace` in Search and press **Alt+Enter** to edit the result. **Connections** shows backlinks on the left and outgoing links on the right. Click to open, or Shift+click a note to center it. **More → Reveal in Explorer** selects the file in Windows.

<details>
<summary><b>🛟 Saving and recovery</b></summary>
<br>

**Ctrl+S** writes explicitly, and Viro also saves after eight seconds without edits. A dot in the tab marks an unsaved note. Closing a tab leaves its draft available at the bottom of the window. Viro checkpoints changes after 450 ms of inactivity or about three seconds of continuous typing, and protects pending drafts before quitting or switching folders. An abrupt exit can lose typing since the last completed checkpoint.

If the file changes elsewhere, compare the versions. **Save a copy** keeps the original on disk and publishes the draft under a new name. Recheck a recovered draft before saving. For a permission error, restore write access and retry, or choose another location inside the space. A file moved or deleted externally is never recreated by autosave.

One editing window per folder can hold the authoring lock within the local Windows profile, and other windows can still browse. A save compares the original bytes and uses a flushed sibling file and Windows replacement with a backup. A conflicting last-instant rename can leave the displaced file in a reported `.bak` beside the note. Editing requires ordinary UTF-8 Markdown files in visible folders, without junctions or reparse points. The editor keeps the UTF-8 BOM and preserves LF or CRLF without regenerating Markdown from the preview.

</details>

<details>
<summary><b>🔎 Every search operator</b></summary>
<br>

Terms, quoted phrases, `OR`, parentheses, exclusions, regular expressions and the `alias:`, `heading:`, `code:`, `file:`, `path:`, `tag:`, `content:`, `line:`, `block:`, `section:`, `task:`, `task-todo:`, `task-done:`, `match-case:` and `ignore-case:` operators, plus `[property:value]` queries.

</details>

## 🎨 Themes

Ten built-in palettes, plus typography, navigation, graph, search, shortcut and vault profile settings in **Settings** (Ctrl+,). You can import and export your personalization too.

<p align="center">
  <img src="assets/readme/themes.svg" alt="The ten built-in themes: Viro Midnight, Graphite, Moonlight, Forest, Ember, Paper, Amethyst, Monochrome, OLED and High Contrast" width="100%">
</p>

Graph and list colours come from each note's top-level folder. To pin a colour for a folder, add it to `%LOCALAPPDATA%\viro\domains.json`:

```json
{ "Projects": "#9b7bff", "Research": "#35e9dd" }
```

Folders not listed get a stable colour from the built-in palette. Viro reads the file at startup.

## 🎹 Keyboard shortcuts

<details>
<summary><b>Show all shortcuts</b></summary>
<br>

| Keys | Action |
| --- | --- |
| <kbd>Ctrl</kbd>+<kbd>N</kbd> / <kbd>Ctrl</kbd>+<kbd>S</kbd> | Create / save a note |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>E</kbd> | Toggle reading and writing / show Split |
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>G</kbd> | Connections for the current note |
| <kbd>Ctrl</kbd>+<kbd>B</kbd> / <kbd>Ctrl</kbd>+<kbd>I</kbd> / <kbd>Ctrl</kbd>+<kbd>1</kbd> | Bold / italic / heading in source |
| <kbd>Ctrl</kbd>+<kbd>L</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>K</kbd> | Internal / Markdown link in source |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>7</kbd> / <kbd>Tab</kbd> / <kbd>Shift</kbd>+<kbd>Tab</kbd> | Task / indent / outdent in source |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd> / <kbd>Ctrl</kbd>+<kbd>Y</kbd> | Undo / redo in source |
| <kbd>Ctrl</kbd>+<kbd>P</kbd> / <kbd>Ctrl</kbd>+<kbd>O</kbd> | Commands / quick switcher |
| <kbd>Ctrl</kbd>+<kbd>H</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>X</kbd> | Home / extensions |
| <kbd>Ctrl</kbd>+<kbd>K</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> | Vault search |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Find in the current note |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> / <kbd>Ctrl</kbd>+<kbd>W</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> | New, close or reopen tab |
| <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> | Next or previous tab |
| <kbd>Alt</kbd>+<kbd>←</kbd> / <kbd>Alt</kbd>+<kbd>→</kbd> | Back or forward |
| <kbd>Ctrl</kbd>+<kbd>D</kbd> | Bookmark current location |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>G</kbd> | Global or local graph |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Settings |
| <kbd>Ctrl</kbd>+<kbd>Plus</kbd> / <kbd>Ctrl</kbd>+<kbd>Minus</kbd> / <kbd>Ctrl</kbd>+<kbd>0</kbd> | Reader size |
| <kbd>F11</kbd> / <kbd>Esc</kbd> | Fullscreen / dismiss overlay |
| <kbd>F</kbd> / <kbd>L</kbd> / <kbd>Space</kbd> (graph) | Fit, local view, freeze or resume |

</details>

## 🧩 Extensions and Luau plugins

**JSON extensions** (<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>X</kbd> → **Install JSON**) contribute commands, search aliases, Home widgets, palettes and icons. Peek at [`examples/extensions`](examples/extensions) for ready-made ones.

**Tier 4 Luau plugins** run sandboxed with declared permissions, SHA-256-bound approval, hot reload and quarantine on error. Install them per vault (`<vault>/.viro/plugins/<id>/`) or globally (`%LOCALAPPDATA%\viro\plugins\<id>\`). **Extensions → Community** fetches the registry only when you ask. Read [the plugin guide](docs/VIRO_LUA_PLUGINS.md) and try the [Vault Pulse](examples/plugins/vault-pulse) and [Quick Focus](examples/plugins/quick-focus) examples.

## 🤖 Local MCP server

`viro-mcp` speaks newline-delimited JSON-RPC over stdio, opens no network ports and never writes to the vault.

```powershell
cargo build --release --locked --bin viro-mcp
.\target\release\viro-mcp.exe --vault "D:\My Vault"
```

| Tool | What it does |
| --- | --- |
| `search_notes` | Fuzzy `query`, optional `limit` (1–100, default 20) and `offset`. |
| `get_note` | Takes a `note` title or vault-relative path. Returns metadata, a preview, an Obsidian URI and incoming and outgoing links. Pass `include_preview: false` to omit the preview. |

To let Cargo rebuild while a client is connected, point the client at a copy outside `target`, for example `bin\viro-mcp.exe` (ignored by git).

## 💾 Where things live

Markdown stays in the folder you chose. Local workspace state and recovery files stay under `%LOCALAPPDATA%\viro\`, scoped by a hash of the canonical vault path. `layout-<hash>.bin` holds graph positions and pins, and `layout-<hash>.json` holds the workspace (schema 2). Workspaces saved by older versions still load, and fields this version no longer knows are ignored. Only one window can save a given vault and profile, and other windows open read-only.

> [!IMPORTANT]
> Local state can include private filenames, queries and complete draft text in `drafts-<hash>` folders. Protect it like the notes themselves. Neither MCP nor the plugin interface has a note-writing API.

## ⚡ By the numbers

From the native Windows review on 13 December 2026 (Intel Core i7-1265U, Iris Xe, optimized build). Details and caveats are in [Verification and limitations](docs/Verification.md).

| Measure | Result |
| --- | --- |
| 🧪 Automated tests | 207 passing |
| 📚 Warm `--check` of a 6,000-note archive | 104 to 137 ms |
| 🪟 First visible window, small space | 711 ms |
| 💤 Idle CPU over about 4 s | 0.016 s |

## 🔧 Development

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

Curious about the why behind the look? Read [Design direction](docs/Direction.md) and [Verification and limitations](docs/Verification.md).

## 🛣️ Roadmap

- [x] Read, Write and Split with link completion
- [x] GPU graph with filters, paths and lenses
- [x] Operator search with in-place editing
- [x] Library, Database and Canvas views
- [x] JSON extensions and sandboxed Luau plugins
- [x] Local read-only MCP server
- [ ] _More on the way. The newest work is still brewing locally._ 🌱

<!-- Add upcoming items above, one "- [ ]" line each. -->

## 📄 License

Licensed under the [Apache License, Version 2.0](LICENSE).

<br>

<div align="center">
  <img src="assets/readme/buddy.svg" alt="A small crystal buddy waving, made with love in Rust, on Windows" width="360">
</div>
