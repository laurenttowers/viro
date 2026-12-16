<p align="center">
  <img src="assets/readme/banner.svg" alt="Viro, a cozy local Markdown desk for Windows 11" width="100%">
</p>

A local Markdown editor for Windows 11. Open a folder and start writing. Your notes stay plain Markdown, right where you put them. No account needed.

Read, write, or do both side by side. Search your notes, follow backlinks, or see how they connect in the graph.

<p align="center">✦</p>

## Windows setup

Every push to `main` rebuilds the [Windows setup wizard](https://github.com/laurenttowers/viro/actions/workflows/windows-setup.yml). Open a successful run and download its **Viro-Setup-x64** artifact. Extract the ZIP and run `Viro-Setup-x64.exe`. These unsigned builds include the desktop app, MCP helper and CPU runtime. Windows may show an unknown publisher warning. The [published preview](https://github.com/laurenttowers/viro/releases) is updated separately.

[Local semantic search](docs/RETRIEVAL.md) is optional. Skip setup to keep using keyword search offline, or choose individual spaces in Settings → Search.

## Build and run

You’ll need Rust (MSVC), the Visual C++ build tools, and the Windows SDK.

```powershell
cargo build --release --locked
.\target\release\viro.exe --space "D:\Notes"
```

Use `Ctrl+N` for a new note and `[[` to link to another one.

Viro also comes with `viro-mcp`, a local, read-only server for searching your notes.

[Docs](docs/README.md) · [Contributing](CONTRIBUTING.md) · [Apache 2.0](LICENSE)

<p align="center">
  <img src="assets/readme/buddy.svg" alt="A little crystal buddy waving" width="180">
</p>
