@AGENTS.md

# Claude Code Operational Notes (`Viro`)

All role definitions, delegation routing, anti-context-rot contracts, and shift-handoff rules live in `AGENTS.md` (imported above).

## Claude-Specific Worker & Session Rules

1. **Worker Return Contract**: When invoked as a worker via T3 Code (`claudeAgent`) or `claude -p`, strictly redirect verbose build/test output to `.agent/logs/<task-slug>.log` and return **only** `Status`, `Files Changed`, `Verification Result`, and `Summary` (max 5 bullets).
2. **Windows PowerShell 5.1 & Cargo PATH**: Always use `;` (never `&&`) in shell commands and prepend `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"` before invoking `cargo`, `rustc`, or `rustup`.
3. **Top-Level Session Hygiene**: Before editing code in a standalone Claude Code session, read `.agent/STATE.md`. Do **not** revert, restage, or touch unrelated pre-existing uncommitted files unless explicitly instructed.
4. **MCP Server Trust Caveat**: Global/plugin MCP servers (`plugin:oh-my-claudecode:t`, `plugin:orin:orin`, `Roblox_Studio`) remain unchecked in `claude mcp list` until this repository folder is marked trusted in interactive `claude`. Standard Rust builds, tests, file edits, and shell verification require no external MCP servers.
