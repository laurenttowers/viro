<div align="center">

<img src="assets/readme/banner.svg" alt="Viro, a cozy local Markdown desk for Windows 11" width="100%">

<p></p>

<p><b>Your notes stay plain Markdown in your own folder. Viro just makes them feel at home.</b></p>

<p>No account, no browser engine and no remote service. Viro only goes online if you turn on update checks or refresh a plugin registry.</p>

<p>
  <a href="https://github.com/laurenttowers/viro/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/laurenttowers/viro/ci.yml?branch=main&style=for-the-badge&label=CI&labelColor=09090b&color=6346b4" alt="CI"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-c2a8ff?style=for-the-badge&logo=rust&logoColor=white&labelColor=09090b" alt="Rust 2021"></a>
  <a href="#-quick-start"><img src="https://img.shields.io/badge/Windows_11-DirectX_12-c2a8ff?style=for-the-badge&labelColor=09090b" alt="Windows 11 and DirectX 12"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache_2.0-c2a8ff?style=for-the-badge&labelColor=09090b" alt="Apache 2.0 license"></a>
</p>

<p>
  <a href="#-features">Features</a> &nbsp;·&nbsp;
  <a href="#-quick-start">Quick start</a> &nbsp;·&nbsp;
  <a href="#-themes">Themes</a> &nbsp;·&nbsp;
  <a href="#-keyboard-shortcuts">Shortcuts</a> &nbsp;·&nbsp;
  <a href="#-plugins-and-extensions">Plugins</a> &nbsp;·&nbsp;
  <a href="#-local-mcp-server">MCP</a> &nbsp;·&nbsp;
  <a href="#-updates">Updates</a> &nbsp;·&nbsp;
  <a href="#-development">Development</a>
</p>

</div>

## ✨ Features

<p align="center">
  <img src="assets/readme/features.svg" alt="Six feature cards: Read, Write, Split. Network and Map. Operator search. Library and Collections. Luau plugins. Local MCP." width="100%">
</p>

<details>
<summary><b>Everything in the box</b></summary>
<br>

- **Reader**: headings, lists, tasks, tables, callouts, code, footnotes, internal links and local embeds. Code is never executed and external links are inert. Use **More** for explicit hand-offs to Explorer or Obsidian.
- **Network & Map**: Barnes–Hut force layout with instanced GPU rendering. Filter by domain, degree, tags, attachments, unresolved targets and orphans. Includes path finding, focused note maps and lenses (domain clusters, communities, cross-domain bridges, timeline).
- **Search**: terms, quoted phrases, `OR`, parentheses, exclusions, regular expressions and the `alias:`, `heading:`, `code:`, `file:`, `path:`, `tag:`, `content:`, `line:`, `block:`, `section:`, `task:`, `task-todo:`, `task-done:`, `match-case:` and `ignore-case:` operators, plus `[property:value]` queries.
- **Layouts & Views**: tabs, nested splits (up to eight panes), named layouts, bookmarks, a customizable Home dashboard, a Library and Collections (list, table, gallery, Kanban, calendar and timeline, with CSV/JSON export) and a Board.
- **Replace in vault** (Ctrl+Shift+H): preview and replace literal text across notes, with link warnings and one-step undo.
- **Rename / move note**: shows which links will change before it moves a note, then updates them.
- **Properties and Kanban**: edit simple frontmatter values in place and move cards between Kanban lanes.
- **Recovery**: **Compare with disk** shows a recovered draft next to the file on disk.
- **Spaces and profiles**: switch space or profile from the keyboard. Split can **Follow source** to keep the preview on the passage you are editing.
- **Settings** (Ctrl+,): themes, typography, navigation, network, search, shortcuts and space profiles, with personalization import and export.

</details>

## 🚀 Quick start

You'll need stable Rust with the MSVC target, the Visual Studio C++ build tools and the Windows SDK. The build script uses the SDK resource compiler to embed the app icon and version info.

```powershell
cargo build --release --locked
.\target\release\viro.exe                          # startup or most recent space
.\target\release\viro.exe --space "D:\My Space"    # explicit space
.\target\release\viro.exe --check                  # print index counts, no UI
```

- `--space PATH` opens this folder (`--vault` also works). Without it, Viro opens the startup space from **Settings → Space**, else the most recently opened space, else the working directory.
- `--profile NAME` uses a separate named layout profile for this space (1–40 letters, digits, `-` or `_`).
- `--safe-mode` disables all local extension providers and Luau plugins for this session.
- `--check` indexes the space and prints note, link, attachment and unresolved counts without opening the UI or saving layout data.

## 📝 A quick tour

Open a folder and press **Ctrl+N**. Enter a name or a relative path such as `Field notes/Tide pools`, and Viro creates an ordinary UTF-8 `.md` file and opens Split. Choose **Read**, **Write** or **Split** above a note, and type `[[` to pick a link target with the arrow keys and Enter.

Try `tag:research task-todo:trace` in Search and press **Alt+Enter** to edit the result. **Connections** shows backlinks on the left and outgoing links on the right, and **More → Reveal in Explorer** selects the file in Windows.

<details>
<summary><b>Creating and editing notes</b></summary>
<br>

You can also use **New note here** on an Explorer folder. Duplicate names, reserved Windows names and paths outside the space are rejected. Cancel before creating to leave the folder untouched.

Drag the divider to resize, or double-click to reset. Narrow windows stack the panes. When you type `[[`, you can choose a target, keep an unresolved link or create the missing note. Esc dismisses suggestions. Click a rendered task to change its source. Source editing supports standard Markdown, including front matter and constructs that have no special rendering.

The working text and preview are shared by path. Focus a pane to edit it. Search, graph, backlinks and collections use the last indexed files and refresh after a save. In Connections, click to open or Shift+click a note to center it.

</details>

<details>
<summary><b>Saving and recovery</b></summary>
<br>

**Ctrl+S** writes explicitly. Viro also saves after eight seconds without edits. A dot in the tab marks an unsaved note. Closing a tab leaves its draft available at the bottom of the window. Viro checkpoints changes after 450 ms of inactivity or about three seconds of continuous typing and protects pending drafts before quitting or switching folders. An abrupt exit can lose typing since the last completed checkpoint.

If the file changes elsewhere, compare the versions. **Save a copy** keeps the original on disk and publishes the draft under a new name. Recheck a recovered draft before saving. For a permission error, restore write access and retry or choose another location inside the space. A file moved or deleted externally is never recreated by autosave.

One editing window per folder can hold the authoring lock within the local Windows profile. Other windows can still browse. A save compares the original bytes and uses a flushed sibling file and Windows replacement with a backup. A conflicting last-instant rename can leave the displaced file in a reported `.bak` beside the note. The index also reads BOM-marked UTF-16 and Windows-1252. Editing requires ordinary UTF-8 Markdown files in visible folders, without junctions or reparse points. The editor retains the UTF-8 BOM and preserves LF or CRLF without regenerating Markdown from the preview.

</details>

## 🎨 Themes

Ten built-in palettes, plus typography, navigation, network and shortcut settings in **Settings** (Ctrl+,). You can import and export your personalization too.

<p align="center">
  <img src="assets/readme/themes.svg" alt="The ten built-in themes: Viro Midnight, Graphite, Moonlight, Forest, Ember, Paper, Amethyst, Monochrome, OLED and High Contrast" width="100%">
</p>

<details>
<summary><b>Folder colours in the network</b></summary>
<br>

Network and list colours come from each note's top-level folder. To pin a colour for a folder, add it to `%LOCALAPPDATA%\viro\domains.json`:

```json
{ "Projects": "#9b7bff", "Research": "#35e9dd" }
```

Folders not listed get a stable colour from the built-in palette. Viro reads the file at startup.

</details>

## 🎹 Keyboard shortcuts

<details>
<summary><b>Show all shortcuts</b></summary>
<br>

| Keys | Action |
| --- | --- |
| Ctrl+N / Ctrl+S | Create / save a note |
| Ctrl+E / Ctrl+Shift+E | Toggle reading and writing / show Split |
| Ctrl+Alt+G | Connections for the current note |
| Ctrl+B / Ctrl+I / Ctrl+1 | Bold / italic / heading in source |
| Ctrl+L / Ctrl+Shift+K | Internal / Markdown link in source |
| Ctrl+Shift+7 / Tab / Shift+Tab | Task / indent / outdent in source |
| Ctrl+Z / Ctrl+Y | Undo / redo in source |
| Ctrl+P / Ctrl+O | Commands / open note |
| Ctrl+H / Ctrl+Shift+X | Home / extensions |
| Ctrl+K / Ctrl+Shift+F | Space search |
| Ctrl+F | Find in the current note |
| Ctrl+Shift+H | Preview and replace literal text across notes |
| Ctrl+T / Ctrl+W / Ctrl+Shift+T | New, close or reopen tab |
| Ctrl+Tab / Ctrl+Shift+Tab | Next or previous tab |
| Alt+Left / Alt+Right | Back or forward |
| Ctrl+D | Bookmark current location |
| Ctrl+G / Ctrl+Shift+G | Network or map |
| Ctrl+, | Settings |
| Ctrl+Plus / Ctrl+Minus / Ctrl+0 | Reader size |
| F11 / Esc | Fullscreen / dismiss overlay |
| F / L / Space (network) | Fit, map view, freeze or resume |

</details>

### Replace in vault

Open **Replace in vault** with Ctrl+Shift+H. Choose the whole space, the current note’s folder, or its folder and subfolders. **Preview** searches indexed Markdown files on disk. It matches case by default and skips frontmatter, code, and notes with pending edits. Leave Replace empty to delete matches. Review link warnings and uncheck individual matches or files before applying.

<details>
<summary><b>Limits and undo</b></summary>
<br>

Confirm selections above 25 files or 250 matches. Narrow the search if the preview exceeds 500 files, 10,000 matches, or 64 MiB of matching text and replacements. If a selected file changes, preview again. Reopen the dialog in the same session to **Undo last replace** while all affected files still contain the exact bytes Viro wrote.

</details>

## 🧩 Plugins and extensions

**JSON extensions** (Ctrl+Shift+X → **Install JSON**) contribute commands, search aliases, Home widgets, palettes and icons. See [`examples/extensions`](examples/extensions).

**Tier 4 Luau plugins** run sandboxed with declared permissions, SHA-256-bound approval, hot reload and quarantine on error. Install them per space (`<space>/.viro/plugins/<id>/`) or globally (`%LOCALAPPDATA%\viro\plugins\<id>\`). **Extensions → Community** fetches the registry only on request. Read [the plugin guide](docs/VIRO_LUA_PLUGINS.md) and try the [Vault Pulse](examples/plugins/vault-pulse) and [Quick Focus](examples/plugins/quick-focus) examples.

## 🔄 Updates

Release builds can update themselves from [GitHub Releases](https://github.com/laurenttowers/viro/releases). On first start Viro asks whether to check once a day, and until you agree it makes no request. When checks are on, Viro asks `api.github.com` for the latest release and sends no space data. When a newer version exists, a bar offers **Update and restart**, **Skip this version** or **Later**.

<details>
<summary><b>How updates stay safe</b></summary>
<br>

Installing downloads `SHA256SUMS.txt` and its Ed25519 signature, and refuses the release unless the signature matches the key built into Viro and names that exact version. Viro then downloads `viro.exe` (and `viro-mcp.exe` if one sits beside it), checks each against the signed sums, swaps both in or neither, keeps the previous binaries as `*.old` until the next start, and restarts into the same space and profile.

Turn checks on or off, or check by hand, under **Settings → Space → Updates**. The choice is stored in `%LOCALAPPDATA%\viro\updates.json`. Copies built with Cargo (under `target\`) only report new releases, so update them with `git pull`. Viro needs write access to its own folder to update, so a copy under `Program Files` cannot replace itself.

</details>

## 🤖 Local MCP server

`viro-mcp` speaks newline-delimited JSON-RPC over stdio, opens no network ports and never writes to the space.

```powershell
cargo build --release --locked --bin viro-mcp
.\target\release\viro-mcp.exe --space "D:\My Space"
```

| Tool | What it does |
| --- | --- |
| `search_notes` | Fuzzy `query`, optional `limit` (1–100, default 20) and `offset`. |
| `get_note` | Takes a `note` title or space-relative path. Returns metadata, a preview, an Obsidian URI, and incoming and outgoing links. Pass `include_preview: false` to omit the preview. |

Each call checks file timestamps for changes and re-reads every note's contents at most every 5 minutes, which catches tools that restore a file's modification time. Set `VIRO_MCP_VERIFY_SECONDS` to change that interval (`0` re-reads on every call, which is slow on large spaces).

To let Cargo rebuild while a client is connected, point the client at a copy outside `target`, for example `bin\viro-mcp.exe` (ignored by git).

## 💾 Where things live

Markdown stays in the folder you chose. Local workspace state and recovery files stay under `%LOCALAPPDATA%\viro\`, scoped by a hash of the canonical space path. `layout-<hash>.bin` holds graph positions and pins, and `layout-<hash>.json` holds the workspace (schema 2). Workspaces saved by older versions still load, and fields this version no longer knows are ignored. Only one window can save a given space and profile, and other windows open read-only.

> [!IMPORTANT]
> Local state can include private filenames, queries and complete draft text in `drafts-<hash>` folders. Protect it like the notes themselves. Neither MCP nor the plugin interface has a note-writing API.

## ⚡ By the numbers

From the native Windows review on 13 December 2026, on an Intel Core i7-1265U with Iris Xe. Details and caveats are in [Verification and limitations](docs/Verification.md).

| Measure | Result |
| --- | --- |
| Automated tests | 207 passing |
| Warm `--check` of a 6,000-note archive | 104 to 137 ms |
| First visible window, small space | 711 ms |
| Idle CPU over about 4 s | 0.016 s |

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

For the thinking behind the look, read [Design direction](docs/Direction.md) and [Verification and limitations](docs/Verification.md).

<details>
<summary><b>Releasing</b></summary>
<br>

Bump `version` in `Cargo.toml`, commit, then push a matching tag:

```powershell
git tag v0.2.0
git push origin v0.2.0
```

The tag must be on `main`. The Release workflow checks that the tag matches `Cargo.toml`, runs the tests and builds with a read-only token. A separate job behind the `release` environment then signs `SHA256SUMS.txt`, attests build provenance and publishes `viro.exe`, `viro-mcp.exe`, a zip, `SHA256SUMS.txt` and `SHA256SUMS.txt.sig`. Installed copies pick the release up on their next daily check. See [docs/RELEASING.md](docs/RELEASING.md) for the one-time signing setup.

</details>

## 🌱 Roadmap

- [x] Read, Write and Split with link completion
- [x] GPU network and map with filters, paths and lenses
- [x] Operator search with in-place editing
- [x] Library, Collections and Board views
- [x] JSON extensions and sandboxed Luau plugins
- [x] Local read-only MCP server
- [x] Replace in vault, rename / move with link updates
- [x] Signed self-updates from GitHub Releases
- [ ] More on the way

<!-- Add upcoming items above, one "- [ ]" line each. -->

## 📄 License

Licensed under the [Apache License, Version 2.0](LICENSE).

<br>

<div align="center">
  <img src="assets/readme/buddy.svg" alt="A small crystal buddy waving, made with love in Rust, on Windows" width="320">
</div>
