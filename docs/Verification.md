# Native Windows review · 13 December 2026

## Before and after

The reference build opened a fresh space into the spatial graph. A first-time writer reached an empty state without a creation command. Ctrl+N and Ctrl+E could not begin a note. Search and the reader already handled substantial Markdown and real relationships. The strongest part of the original product was the information available behind a note.

A new workspace now starts in Library. An empty folder offers a first note, while a saved workspace restores its own tabs and styling. Read, Write, Split and Connections share the page header. An author can correct text, complete tasks, follow a backlink and locate the file without leaving the application. The same local illustration moves from the draft to the saved note and the collection. The link index keeps a single note in the center of a stable alphabetical spread. The spatial map still serves broader exploration.

The first recorded prototype dropped focus when a creation dialog closed and briefly lost Split while waiting for indexing. I fixed focus on mounting, kept the source available during indexing and reran from an empty folder. Later reviews led to grouping reading controls, centering the index title, making the center actionable, clearing resolved draft warnings and sharing short, reversible transitions across choices and connections. Selection and source geometry remain immediate. Independent scroll positions work better for comparing two passages, though following a distant edit in a long preview still takes manual scrolling.

## Reproduce

Use Windows 11, a DirectX 12 adapter, Rust stable MSVC, Visual Studio C++ tools and the Windows SDK. I used Rust 1.100.0 with cached dependencies. From the worktree, in a disposable PowerShell session, run

```powershell
cargo fmt --all --check
cargo clippy --all-targets --locked --offline -- -D warnings
cargo test --locked --offline
cargo build --release --locked --offline
$testRoot = Join-Path $env:TEMP ([guid]::NewGuid().ToString())
$env:LOCALAPPDATA = New-Item -ItemType Directory -Path "$testRoot\Profile"
$space = New-Item -ItemType Directory -Path "$testRoot\Optics"
New-Item -ItemType Directory -Path "$space\Research"
'<svg xmlns="http://www.w3.org/2000/svg" width="600" height="250"><circle cx="300" cy="125" r="110" fill="#6346b4"/></svg>' | Set-Content "$space\mirror.svg" -Encoding utf8
'<svg xmlns="http://www.w3.org/2000/svg" width="600" height="250"><path d="M0 0L300 240L600 0" fill="#171619"/></svg>' | Set-Content "$space\bounce.svg" -Encoding utf8
.\target\release\viro.exe --vault "$space" --safe-mode
.\target\release\viro.exe --vault "$space" --check
```

If dependencies are unavailable locally, omit Cargo’s `--offline` flag for the first build. The two example SVGs above provide a quick visual check. The recorded examples used more elaborate synthetic line drawings. Keep the isolated profile for all launches in a recovery test.

## Verification

Formatting, Clippy with warnings denied, the locked release build and all 207 automated tests passed. The split was 11 library, 195 application and one MCP integration test. New coverage includes grapheme operations, multiline paste, IME preedit and commit, undo grouping, duplicate targets, same-frame link acceptance, UTF-8 task offsets, stale preview rejection, saved search and edge changes, competing sessions, byte-level conflicts, interrupted publication, delayed completions, ongoing typing, read-only files and mixed line endings. A Windows race test forces an unexpected displaced version and checks its backup contents.

### Manual replay

1. With Ctrl+N create Light Transport. Add a heading, a sentence, `#research`, `- [ ] Trace the first bounce` and `![Mirror](mirror.svg)`. Save. In Signal Atlas correct a typo, add two open tasks, type `[[Light` and accept the suggestion. Save.
2. Follow the link and open Connections. Follow the backlink. Use Ctrl+K, search for `tag:research task-todo:trace` and press Alt+Enter. Change the heading to First bounce. Select a word, use Ctrl+B, check the task in the preview, add a return link via completion and change the reference to bounce.svg. Compare the preview before saving. Undo and redo three times, save, close and reopen the tab. Repeat the search and restart.
3. Verify zero open matches, both links and the saved bytes. Open Library, move between List, Gallery and Table, open the note and choose Reveal in Explorer. Verify selection, then try Paper with reduced motion.
4. In another disposable space, repeat creation and linking with Tidal Notes and Moonrise. Make the second note read-only, append text and try Ctrl+S. Check the original bytes, restore write access and retry. With more unsaved typing, write different text to the file from another editor. Compare, restart after a checkpoint and save a copy. Verify each file independently.

### Observed results

In two complete passes the saved Light Transport and Signal Atlas files were byte-identical across spaces. `--check` found two notes, two resolved note links, one attachment and zero unresolved references. The open-task count for the query changed from one to zero even though Signal Atlas still had an unchecked task with the same words. Shell.Application reported the selected item as the exact local Light Transport.md path on both runs. The recordings include the Reveal action. Explorer, the operating system desktop and process starts are intentionally outside the captures.

The second example reached a Windows access-denied error with its original bytes unchanged, then succeeded on retry. The external version stayed on disk. The recovered text went to Moonrise copy.md. I tested both a normal restart and an abrupt termination of the disposable process after confirming that its journal contained the pending observation. Interrupted publication and a rename inside the replacement window were exercised at the storage layer. No real drive was power-cycled.

The UI also rejected a reserved filename and a duplicate from the command palette. A copy of a workspace created by the original build restored its existing tabs, inspector, theme and radius. I exercised a 42,183-word document, Find in source, front matter, tasks, tables, code, a missing SVG and unresolved links. At 775 × 610 the sidebar collapsed to a rail. In the archive I opened Survey 5999, examined the directed index and local map, zoomed and fit the global graph and returned with `task-todo:5999`.

Windows keyboard input saved accents, a decomposed accent, Chinese and Korean characters. Injecting each half of an emoji as a separate key press dropped it. A paired UTF-16 WM_CHAR sequence within a single key press worked, as did reading an externally edited emoji, appending text and saving. There was no physical IME, dead-key layout or emoji-picker test. Multiline paste and IME preedit/commit used egui input events. Glyph coverage depends on installed fonts and shaping support.

## Measurements

Windows on an Intel Core i7-1265U, integrated Iris Xe, 32 GB RAM, 1920 × 1080 at 60 Hz. Optimized MSVC builds used the same local storage, native DX12 renderer, isolated profiles, safe mode and 1360 × 870 window. The small space had twelve linked Markdown examples, a short note, the long document and three SVGs. The archive added 6,000 survey notes with two links and one task each. It contained 12,060 references. The timing runs preceded the last small focus, Find and texture-cache fixes.

| Observation | Original | Revised |
| --- | ---: | ---: |
| Small space, three warm CLI checks, ms | 17, 17, 17 | 15, 14, 16 |
| Archive, three warm CLI checks, ms | 184, 194, 221 | 137, 129, 104 |
| First visible window on initial small-space launch, ms | 2,247 | 711 |
| Quick open Reflection, ms | 71, 92, 90 | 60, 63, 63 |
| Quick open Drift, ms | 76, 95, 104 | 68, 70, 94 |
| Change task search to zero results, ms | 56, 97, 49 | 53, 31, 34 |
| Open long document, one observation, ms | 86 | 95 |
| Working set after navigation, MiB | 155.39 | 163.86 |
| Idle CPU seconds over 4.01 s | 0.016 | 0.016 |
| Sum of sampled Windows GPU engine counters while idle | 0% | 0% |

CLI checks timed process start through exit. First checks were 22 vs 967 ms for the small space and 9,674 vs 126 ms for the archive. File cache state, new executable scanning and scheduling were uncontrolled. These first observations cannot establish reproducible cold boot times. The first-window probe timed enumeration of a visible Viro HWND, before guaranteed index readiness. Revised warm launches included 164–211 ms. Input timings measured key dispatch until the first detectable pixel difference in a specified region, including capture overhead. The comparative navigation probes used equally read-only profiles. They detect visual response including dismissal of a switcher, so cannot establish time to complete layout. A single GPU sample per process with integer counters cannot prove zero GPU work.

With a writable, fresh profile and a one-line document, five replacements gave 29, 50, 39, 45 and 40 ms to source pixels, 124, 95, 99, 76 and 94 ms to preview pixels and 31, 19, 14, 15 and 17 ms from Ctrl+S to matching bytes. The initial probe had sampled an empty region because a restored inspector shifted the preview. One of its five disk polls also timed out. I discarded that setup, checked the new region and verified all five target strings independently. This small test does not establish worst-case latency.

The first redesigned build measured 215.02 MiB after the same navigation. Loading the two large Windows fallback faces on demand reduced that to 163.86 MiB, still 8.47 MiB above baseline. Spaces using those scripts can incur the font cost. Layout of a large editable buffer remains whole-document. Syntax tinting skips buffers over 128 KiB, preview parsing runs off-thread and closed clean buffers release undo history. Slow local storage can still delay initial file open, creation or a final checkpoint. There was no sustained frame-time trace, multi-monitor DPI transfer, network-disconnection test or all-day soak. I used offline builds and local workflows with providers disabled. Window resizing, scrolling, switching and graph motion were evaluated interactively. A 12 fps recording cannot establish 60 fps pacing.

## Final pass and local handoff

Rapid switching revealed an interaction between egui focus traversal and the custom Windows caption. After Ctrl+Shift+Tab, Ctrl+O could be ignored and Enter could activate Close. The final build cancels widget traversal when handling Ctrl+Tab, centers the latest source match without an outstanding scroll and retains decoded images across Markdown-only saves. I reran the exact sequence on the rebuilt release. From the bottom of Long form I found Section 245, closed that tab, switched both ways, opened Reflection via Ctrl+O and entered Split. The match was visible and the window remained live. At 650 × 484, source and preview stacked. I verified a draggable divider, explicit save, undo through the final newline and a matching SHA-256 on the bundled sample.

The ignored `bin/Review` folder is local to this worktree. `Open Viro Demo.cmd` starts a byte-identical copy of the release executable in safe mode with its own profile and a writable copy of the two sample notes. The standard release executable is `target/release/viro.exe`. The SHA-256 for both copies is `D0B7499702189431CBC2E03BBEFB9982FB4D74A9F7D6CE97F0FAFA1F2A160151`.

All captures are silent, 1088 × 696, 12 fps, limited to the native app window and synthetic data. OpenAI Video Understanding reviewed the complete recordings in paginated samples. The original launch film was reviewed separately with sound as described in Direction.

| Local recording | Contents | Review sample |
| --- | --- | --- |
| Before.mp4 | Original graph, browsing, search and settings | 1 fps |
| Viro-Authoring.mp4 | Full two-space replay, restart, reveal command, Paper, protection, conflict and recovery, assembled from complete window recordings | 0.75–0.8 fps |
| Archive.mp4 | Navigation and search across 6,014 notes | 1.2 fps |
| Final-build.mp4 | Packaged executable, Gallery, live writing, save, divider, undo and reading | 1.2 fps |

The full replay and archive capture preceded the last focus and cache fixes. The shorter last recording is from the delivered binary. A narrow source pane can wrap the toolbar, and preview may briefly redraw when the graph changes. Mixed LF/CRLF documents with repeated identical lines and conflicting endings can be ambiguous after several noncontiguous edits. Source remains ordinary UTF-8 Markdown. Multiple profiles under one local data directory share an author lock. An unrelated process or separate Windows account is protected through file comparison and backup rather than that lock. The UI offers compare, reload or save a copy. There is no automatic three-way merge.

Branch `feature/viro-film-to-product` started at `d00d5e1c364d15ccfb82688dec4456bf5283903c` in a separate worktree. The original dev checkout has unrelated local work on startup, space naming, decoding, updates, workspaces and release infrastructure. That work remains in place. Review those overlaps before integrating later. This branch uses the committed `--vault` CLI. No new write capability is exposed through extensions or MCP.
