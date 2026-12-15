# Contributing to Viro

Small fixes, clearer docs, and reproducible bug reports are welcome. For a large feature, open an issue first so we can agree on the behavior before you build it.

## Report a bug

Search [existing issues](https://github.com/laurenttowers/viro/issues), then include the Viro version or commit, Windows version, steps to reproduce, and what you expected versus what happened. For graphical issues, add your display scale, GPU/driver, and a screenshot if useful. For plugin issues, say whether the problem still occurs with `--safe-mode`. Reproduce with synthetic Markdown, not a copy of your private workspace. Report security issues privately where possible; see [Security](SECURITY.md).

## Set up on Windows

Install Git, Rust via rustup, and Visual Studio Build Tools with **Desktop development with C++** and a Windows SDK (including `rc.exe`). Run these commands from PowerShell. If the SDK tools aren't found, use Developer PowerShell for Visual Studio.

```powershell
git clone https://github.com/laurenttowers/viro.git
cd viro
rustup toolchain install
cargo build --locked
.\target\debug\viro.exe --space "D:\Viro-Test"
```

Create the test folder first. The repository's [toolchain file](rust-toolchain.toml) pins the compiler, target and components. If PowerShell can't find Cargo, add the rustup bin folder to your session: `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`.

## Make and verify a change

1. Work on a branch from current `main` (fork first if needed). Keep the PR focused and update the affected docs when behavior changes.
2. Add a regression test when practical. For a UI change, test with a clean sample space and note the keyboard flow, light/dark theme and display scaling you checked. For save or recovery work, include the exact file/draft scenario and verify the on-disk result.
3. Run the same local checks as [Windows CI](.github/workflows/ci.yml):

```powershell
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

4. In the PR, explain the problem, what changed, and how you verified it. Link the issue if there is one. Call out checks you couldn't run; attach before/after screenshots for visible changes without exposing note contents.

Keep ordinary Markdown files as the source of truth. Test writes with throwaway data, preserve read-only boundaries in the MCP server and extensions, and don't add idle polling or network calls as incidental changes.

For a source map, user workflows, and plugin authoring, start at the [documentation index](docs/README.md). Release maintainers can use [Releasing Viro](docs/RELEASING.md).
