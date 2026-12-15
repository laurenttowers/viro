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

> [!IMPORTANT]
> Viro keeps workspace state and unsaved drafts under `%LOCALAPPDATA%\viro\`. Drafts can hold complete note text, so protect that folder like your notes.

## 🎨 Themes

Ten built-in palettes, plus typography, navigation, network and shortcut settings in **Settings** (Ctrl+,). You can import and export your personalization too.

<p align="center">
  <img src="assets/readme/themes.svg" alt="The ten built-in themes: Viro Midnight, Graphite, Moonlight, Forest, Ember, Paper, Amethyst, Monochrome, OLED and High Contrast" width="100%">
</p>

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

## 🧩 Plugins and extensions

**JSON extensions** (Ctrl+Shift+X → **Install JSON**) contribute commands, search aliases, Home widgets, palettes and icons. See [`examples/extensions`](examples/extensions).

**Tier 4 Luau plugins** run sandboxed with declared permissions, SHA-256-bound approval, hot reload and quarantine on error. **Extensions → Community** fetches the registry only on request. Read [the plugin guide](docs/VIRO_LUA_PLUGINS.md) and try the [Vault Pulse](examples/plugins/vault-pulse) and [Quick Focus](examples/plugins/quick-focus) examples.

## 🔄 Updates

Release builds can update themselves from [GitHub Releases](https://github.com/laurenttowers/viro/releases). On first start Viro asks whether to check once a day, and until you agree it makes no request. When checks are on, Viro asks `api.github.com` for the latest release and sends no space data. When a newer version exists, a bar offers **Update and restart**, **Skip this version** or **Later**.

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

## 🔧 Development

```powershell
cargo fmt --check
cargo clippy --all-targets --locked
cargo test --locked
cargo build --release --locked
```

## 📄 License

Licensed under the [Apache License, Version 2.0](LICENSE).

<br>

<div align="center">
  <img src="assets/readme/buddy.svg" alt="A small crystal buddy waving, made with love in Rust, on Windows" width="320">
</div>
