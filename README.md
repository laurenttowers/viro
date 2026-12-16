<p align="center">
  <img src="assets/readme/banner.svg" alt="Viro, a cozy local Markdown desk for Windows 11" width="100%">
</p>

A local Markdown editor for Windows 11. Open a folder and start writing. Your notes stay plain Markdown, right where you put them. No account needed.

Read, write, or do both side by side. Search your notes, follow backlinks, or see how they connect in the graph.

<p align="center">✦</p>

## Windows setup

[Download Viro for Windows 11 x64](https://github.com/laurenttowers/viro/releases/download/0.0.0-main/Viro-Setup-x64.exe) · [Build details and SHA-256](https://github.com/laurenttowers/viro/releases/tag/0.0.0-main)

The [setup workflow](https://github.com/laurenttowers/viro/actions/workflows/windows-setup.yml) rebuilds the wizard on every push to `main`. The installer includes the desktop app, MCP helper and CPU runtime. It is unsigned, so Windows may show an unknown publisher warning.

**Already installed?** In Viro 0.1.0, open Settings → Space → Updates, choose **Check now**, then **Update and restart** once. Choose **Turn on** when Viro asks about automatic installation. Viro checks GitHub hourly while open and installs signed builds from `main` for your next launch. You can keep daily checks only or turn them off. No notes are sent. The wizard is only needed for a new installation.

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
