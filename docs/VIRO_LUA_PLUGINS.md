# Viro Luau plugins (API 3)

Copy `examples/plugins/vault-pulse` or `examples/plugins/quick-focus` into either directory. Keep the folder name.

* `<space>/.viro/plugins/<id>/` applies to this space and wins ID collisions.
* `%LOCALAPPDATA%/viro/plugins/<id>/` is available to all spaces. Community installs go here.

In **Extensions → Installed**, review the permissions and select **Enable**. Grants belong to this profile, space and source. Viro binds approval to the declared permissions and a SHA-256 digest of the exact manifest, script and optional style bytes. Changes to these files, legacy permissions-only grants and registry updates require explicit approval. Use **Review package** to inspect the code before enabling. Quick Focus shares its session count wherever the same global folder is enabled. Use a space copy for separate counters. In the palette, run **Vault Pulse: open overview**, or click **Open Vault Pulse** in Installed. Drag the resulting tab like any other view.

Use **Reload** to retry a failed plugin. Viro watches manifests, scripts and styles. It drops registrations and calls the optional `onunload()` before replacing an active VM. Runtime errors quarantine that plugin and appear in Installed. Settings → Extensions → Safe mode and the **Disable all plugins** palette command stop local plugins without running unload callbacks. Launch with `--safe-mode` to enforce this for the whole session. Open plugin tabs show an unavailable message. Uninstall renames the folder to a sibling `.backup-…` folder, preserving private data. Discovery keeps the two most recent backups per plugin.

## Files and validation

The host discovers up to 64 plugins. A folder ID must match the manifest, contain 2–64 lowercase ASCII letters, digits or hyphens, and avoid Windows device names. Use UTF-8. Viro rejects redirected plugin folders and oversized files.

| File | Maximum | Contents |
| --- | ---: | --- |
| `manifest.json` | 32 KiB | Required API declaration |
| `main.lua` | 256 KiB | Luau source. A local `entry` can select another simple filename ending in `.lua`. |
| `styles.json` | 64 KiB | Optional token overrides, requires `ui.theme` |
| `data.json` | 128 KiB | Host-managed JSON with `storage` and `settings` maps, atomically replaced |
| `source.json` | 32 KiB | Installer-managed registry identity for updates |

Example manifest

```json
{
  "api_version": 3,
  "id": "note-count",
  "name": "Note Count",
  "version": "1.0.0",
  "min_viro_version": "0.1.0",
  "author": "Example",
  "category": "Productivity",
  "description": "Show the current note count in the status bar.",
  "entry": "main.lua",
  "permissions": ["vault.read", "ui.slot"],
  "settings": [
    {"id": "prefix", "type": "text", "label": "Label", "default": "Notes"}
  ]
}
```

```lua
function onload(viro)
    viro.ui.register_slot("status", function(ctx)
        local n = viro.vault.stats().notes
        return {type="badge", text=viro.settings.get("prefix") .. ": " .. n}
    end)
end
```

Up to 64 settings have a unique `id`, `label`, optional `description`, `type` and typed `default`. Use a boolean for `toggle`, a number with required `min` and `max` and optional positive `step` for `slider`, a string for `text`, `#RRGGBB` for `color`, and a string from the `options` array for `select`. A `section` is a heading with no default. Setting, storage, command and view keys use 1–64 ASCII letters, digits, underscores or hyphens.

Example style file

```json
{"accent":"#7DCBB7","radius":8}
```

Color keys include `window`, `sidebar`, `bg`, `panel`, `elevated`, `input`, `hover`, `selected`, `pressed`, `subtle`, `border`, `strong`, `text`, `secondary`, `muted`, `accent`, `lavender`, `purple_bg`, `success`, `warning`, `error` and `info`. Radius is an integer from 0 to 32. Active plugins apply in ascending ID order. Text against the background and panel, and error text against the background, must maintain at least 3:1 contrast. Extensions and Settings always use the host theme. Remove Quick Focus's style file to keep the current accent.

## Host API

Each VM runs in Luau sandbox mode with a 16 MiB allocation ceiling, a 15 ms interrupt deadline per invocation and at most 256 host calls per invocation. Plugins share a 6 ms frame budget. Excess work waits until a later frame and three consecutive overruns disable a plugin. The deadline is cooperative. Native work and disk I/O can exceed it. No direct OS, filesystem, module loader or network API is provided. Register up to 64 contributions during `onload(viro)`. Capture the API in closures for later use.

| Permission | Functions |
| --- | --- |
| `ui.command` | `viro.commands.register({id="show", label="Show", key="Ctrl+Alt+J", run=fn})`. An optional shortcut must include Ctrl or Alt. Host and earlier bindings win. Conflicts remain available in the palette. |
| `ui.view` | `viro.ui.register_view({id="summary", title="Summary", render=fn})` creates a dockable page. |
| `ui.slot` | `viro.ui.register_slot(name, render)` with dashboard, sidebar, status, toolbar, reader, graph or metadata. |
| `ui.notify` | `viro.ui.notify(message, is_error)`. The host ignores the severity flag, prefixes the plugin name, suppresses consecutive duplicates and shows up to three messages per ten seconds. |
| `ui.theme` | Enables validated style overrides while running. |
| `events.subscribe` | `viro.events.on(name, fn)` registers one handler per event. `graph_ready` passes an empty string, `view_change` the view name, `note_open` the relative path and `search` the query. Note and search payloads are empty without the corresponding read or search permission. |
| `vault.read` | `viro.vault.active_note()` returns a path or nil. `list_notes()` returns up to 2,000 paths. `read_note(path)` reads up to 256 KiB from an indexed Markdown file inside the canonical space. `stats()` returns notes, links, attachments and missing counts. |
| `graph.read` | `viro.graph.neighbors(path)`, `backlinks(path)`, `orphans()` return paths. `tags()` returns distinct tags from the first 10,000 tag occurrences. Each list contains at most 1,000 items. |
| `search.run` | `viro.search.run(query)` runs Viro query syntax against the index, returning up to 200 records with path and title in index order. The scan stops after a 10 ms budget, so results can be partial. |
| `navigation.open` | `viro.navigation.open_note(path)`, `open_view(name)` and note links. Use your local view ID, `plugin-id:view-id`, or home, network, library, collections or board. The legacy names graph, database, canvas, health and learning still work. Only your own plugin views are available. Navigation is limited to one request per 500 ms and blocked in Extensions and Settings. |
| `storage.private` | `viro.storage.get(key)`, `set(key, value)` and `all()`. Use finite JSON-compatible values and acyclic string-keyed tables or dense arrays. Viro batches changes for 500 ms, writes in the background and flushes on unload. |
| Always available | `viro.settings.get(key)` returns the validated user value or manifest default for this plugin. |

## Native widgets

Return a single table from `render(ctx)`. The context contains `name`, the slot name or qualified view ID. The host caches each tree until graph, selection, view, search, settings, callback or plugin changes invalidate it. Keep render functions free of side effects. Each tree permits 12 levels including the root, 256 nodes, and 2,048 bytes per string.

* `row`, `col`, `card` take a dense `children` array.
* `heading`, `text`, `muted`, `badge` take `text`. A `metric` adds a scalar `value`.
* `button` uses `text` and an `action` function. `input`, `toggle` and `slider` call `action(value)` on change. Supply a string, boolean or number as `value` and optionally set slider `min` and `max`. Store the new value for the next render.
* `progress` uses a fraction from 0 to 1. `note_link` needs a relative `path` and optional `text`. `divider` draws a line and `spacer` takes a numeric `value` in points.

## Community registry and GitHub releases

Opening Community makes no network request (Viro itself contacts GitHub only if you turn on update checks). Set an HTTPS URL in Community and click **Refresh**. The URL starts empty. Use a public host. Redirects must stay on that host. Filtering is local. Viro caches the last successful response and ETag per URL for offline refresh. Registries can list up to 20,000 entries within 8 MiB after decompression. Invalid and duplicate entries are skipped and counted.

```json
[
  {"id":"note-count","name":"Note Count","author":"Example","description":"Count notes","repo":"example/note-count","branch":"main"}
]
```

Use an owner/repository pair with only ASCII letters, digits, underscores, periods or hyphens per component. Double dots are forbidden. The optional branch defaults to main. To pin release assets, add a `sha256` object to the entry with `manifest.json` and `main.lua` keys and optionally `styles.json`. Each value must be the 64-character hexadecimal SHA-256 of the corresponding release file. Add `"version"` with the exact release the pins describe: Viro then installs and offers that release, not the newest one in `versions.json`, so the pins never meet a different version. Update `version` and the pins together when publishing a new release. A pinned plugin installed from the registry updates only after **Refresh**, because the pins saved at install time describe the installed release. A mismatch stops installation before staging. Put `manifest.json` and `versions.json` at the branch root. Each version maps to its minimum Viro version.

```json
{"1.0.0":"0.1.0","1.1.0":"0.2.0"}
```

For Viro 0.1.0 this selects 1.0.0. Create a GitHub release with that exact semantic version as its tag, without a leading v. Attach `manifest.json`, `main.lua` and optionally `styles.json`. Never attach private data. **Install from GitHub** accepts an owner/repo directly and uses main. **Check updates** checks installed repository sources. Click **Update** to download a compatible release.

The installer checks the branch identity and release manifest, validates redirects, limits response bodies, compiles the source without running it and stages files next to the destination. Downloads use HTTPS on github.com, raw.githubusercontent.com, objects.githubusercontent.com or release-assets.githubusercontent.com. Updates preserve private data, hold an installer lease, journal the swap before renaming and reconcile interrupted transactions automatically while retaining validated completed backups for recovery. Pinned plugins cannot be silently downgraded to unpinned releases or moved to another origin/branch. Review publishers and permissions before enabling a plugin. Releases are not cryptographically signed by Viro.
