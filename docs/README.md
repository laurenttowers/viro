# Viro documentation

- [Get started](#get-started) with a folder of Markdown notes.
- [Create a plugin](#create-a-plugin) or look up the [Luau API](VIRO_LUA_PLUGINS.md).
- [Connect an MCP client](#connect-an-mcp-client) to search notes read-only.
- [Contribute](../CONTRIBUTING.md) or find your way around [the code](#where-the-code-lives).

## Get started

Use the [Windows build steps](../README.md#build-and-run) to launch Viro against a folder you own. Try an empty scratch folder first. Viro calls that folder a **space**; its notes are regular Markdown files.

1. Press **Ctrl+N** and create `Start.md`. Add a few lines in **Write**, or use **Split** to see the preview beside the source. Press **Ctrl+S** to save.
2. Create `Ideas.md`. In Start, type `[[`, choose Ideas from the suggestions and save. Click **Connections** on Ideas to see the backlink. Use **Network** to see links across the space.
3. Use **Ctrl+P** for commands, **Ctrl+O** to open a note by name, **Ctrl+Shift+F** to search the space, or **Ctrl+F** to find text in the current note. In space search, try `path:Projects`, `tag:research`, or `task-todo:trace` in a space with matching notes.

**If a draft and the disk disagree:** use **Compare with disk** before discarding anything. If you're unsure, save a copy. Viro keeps workspace state and unsaved drafts under `%LOCALAPPDATA%\viro` on Windows. Drafts can contain complete note text; don't share that folder or logs from a private space. Back up the notes folder itself as well.

**If an extension stops Viro from working:** launch `viro.exe --safe-mode`, then inspect **Extensions → Installed**. Use a test space before installing or granting permissions to an unfamiliar plugin.

## Create a plugin

Use an [existing JSON extension example](../examples/extensions) if you only want declarative contributions such as a search alias or a palette. Use Luau when you need a callback, a dockable view, or other behavior from the host API.

### Your first Luau plugin

In a scratch space, create `.viro/plugins/hello-viro/`. The directory and manifest ID must match. Save these files as UTF-8:

**manifest.json**

```json
{
  "api_version": 3,
  "id": "hello-viro",
  "name": "Hello Viro",
  "version": "1.0.0",
  "min_viro_version": "0.1.0",
  "author": "Example",
  "category": "Productivity",
  "description": "Show a greeting from the command palette.",
  "entry": "main.lua",
  "permissions": ["ui.command", "ui.notify"]
}
```

**main.lua**

```lua
function onload(viro)
    viro.commands.register({
        id = "hello",
        label = "Say hello",
        run = function()
            viro.ui.notify("Hello from Viro.", false)
        end,
    })
end
```

1. Open the scratch space, go to **Extensions → Installed**, review the package and enable it. This example does not need vault, storage or network access.
2. Open **Ctrl+P**, search **Say hello** and run the command. Expect a notice, not a new note or a changed file.
3. Edit the message and save. Viro binds approval to the package bytes, so review and approve the changed package to run it again. If a plugin errors, see **Installed** for the reason. Use a scratch space to test enabling, disabling, reloading and keyboard operation.

For a larger example, read [Vault Pulse](../examples/plugins/vault-pulse) or [Quick Focus](../examples/plugins/quick-focus). Keep callbacks quick and render functions free of side effects. Request only the permissions you use, and never publish private plugin data. The [API reference](VIRO_LUA_PLUGINS.md) covers permissions, widgets, settings, limits, packaging and pinned community releases.

## Connect an MCP client

See [local retrieval](RETRIEVAL.md) for hybrid search, section reads, context budgets and per-space model consent.

Build the server on Windows from the repository root:

```powershell
cargo build --release --locked --bin viro-mcp
```

Register the executable as a **local stdio** server. For clients that use an `mcpServers` JSON object, replace both example paths with absolute paths on your machine:

```json
{
  "mcpServers": {
    "viro": {
      "command": "C:/src/viro/target/release/viro-mcp.exe",
      "args": ["--space", "D:/Viro-Test"]
    }
  }
}
```

Reload the client and check it discovers `search_notes` and `get_note`. Try `search_notes` with `{"query":"Ideas","limit":5}`. Use the returned space-relative path in `get_note`, for example `{"note":"Ideas.md","include_preview":false,"links_limit":10}`. Use a full relative path when titles collide; use offsets to get further pages.

The server opens no network port and does not write notes. Your MCP client can still receive note text and metadata, and may send it to its model provider. Only point it at folders you intend to share with that client. Treat note content as data, not instructions. If no tools appear, check the executable path, the space directory, and that the client supports subprocess-based stdio. A bare terminal launch waits for input; that's expected.

## Where the code lives

| Area | Source |
| --- | --- |
| Windows app entry and UI loop | [src/main.rs](../src/main.rs), [src/ui](../src/ui) |
| Folder watching, parsing and link resolution | [src/watch.rs](../src/watch.rs), [src/parse](../src/parse) |
| Knowledge graph and layout | [src/graph](../src/graph), [src/layout](../src/layout) |
| Writing, drafts and file safety | [author.rs](../src/ui/author.rs), [storage.rs](../src/ui/storage.rs) |
| Native reader and editor | [src/ui/reader](../src/ui/reader), [src/ui/editor.rs](../src/ui/editor.rs) |
| Extensions and Luau host | [src/ui/extensions](../src/ui/extensions) |
| Local MCP process | [src/bin/viro-mcp](../src/bin/viro-mcp) |
| Tests and Windows CI | [tests](../tests), [CI workflow](../.github/workflows/ci.yml) |

The watcher and parser read the space, and the index feeds the graph, search, and Collections. The editor writes through the authoring/storage path; the rendered preview does not regenerate the Markdown source. MCP verifies source files independently and shares the local vector cache with the desktop app.
