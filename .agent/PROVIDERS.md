# Local Providers, Models, MCPs & Routing Inventory

Audited on **2026-12-14** on Windows 11 (`C:\Users\Alan Lorenzo\Apps\Viro`).

---

## 1. Host Orchestrator: T3 Code

- **CLI**: `t3 v0.1.14` (`C:\Users\Alan Lorenzo\.t3\bin\t3.cmd`)
- **Userdata**: `C:\Users\Alan Lorenzo\.t3\userdata` (`settings.json`, `model-manifest.json`, `statev2.sqlite`)
- **Session Defaults**:
  - `inheritedProviderInstanceId`: `antigravity`
  - `inheritedModel`: `gemini-pro-orchestrator-neon` (Orchestrator (Neon))
  - `runtimeMode`: `full-access`
  - `interactionMode`: `default`
- **Orchestration Bus (`t3-code` MCP)**:
  - Eager tools: `orchestrator_capabilities`, `delegate_task`, `task_status`, `tool_search`, `tool_call`
  - Deferred tools (discover via `tool_search`, invoke via `tool_call`): `task_cancel`, `t3_thread_*`, `t3_project_*`, `t3_worktree_*`, `t3_mcp_server_update`, `preview_*`, `html_preview`, `html_render`, `schedule_task`, `request_secret`
  - Enabled features: `appOwnedSubagents`, `asyncPolling`, `cancellation`, `batchThreadCreation` (max 20), `threadManagement`, `incrementalThreadRead`, `scheduledTasks`

---

## 2. Enabled Providers & Model Catalogs

### A. Antigravity (`providerInstanceId: "antigravity"`)
- **CLI**: `agy 1.5.27` (`C:\Users\Alan Lorenzo\AppData\Local\agy\bin\agy.exe`)
- **Config**: `C:\Users\Alan Lorenzo\.gemini\config\config.json` (plugins: `swarm.enabled = true`)
- **Capabilities**: `canRunChildTask: true`, `canRunCrossProviderChildTask: true`
- **Runtime Modes**: `approval-required`, `auto-accept-edits`, `auto`, `full-access`
- **Available Models**:
  | Model ID | Label | Options & Values | Best Role |
  | --- | --- | --- | --- |
  | `gemini-pro-orchestrator-neon` | Orchestrator (Neon) | — | Commander (planning, decomposition, verification) |
  | `gemini-pro-orchestrator` | Orchestrator (Carbon) | — | Backup orchestrator |
  | `gemini-pro-orchestrator-argon` | Orchestrator (Argon) | — | Fast/light orchestration fallback |
  | `gemini-4-neon` | Gemini 4 Neon | `thought_level`: `low\|medium\|high\|xhigh` (default `high`) | Large-context codebase mapping & research |
  | `gemini-4-carbon` | Gemini 4 Carbon | `thought_level`: `low\|medium\|high` (default `high`) | Balanced synthesis & research |
  | `gemini-4-hydrogen` | Gemini 4 Hydrogen | `thought_level`: `low\|medium\|high\|xhigh` (default `high`) | Lightweight/fast Gemini tasks |
  | `claude-opus-5-5` | Claude Opus 5.5 | `thought_level`: `low\|medium\|high` (default `medium`) | High-reasoning fallback via Antigravity |
  | `claude-sonnet-5-5` | Claude Sonnet 5.5 | `thought_level`: `low\|medium\|high` (default `medium`) | General implementation fallback via Antigravity |
- **Strengths / Caveats**: Native Commander harness inside T3 Code with full `t3-code` MCP integration and broad research context; `agy mcp list` reports no standalone MCP servers configured outside T3 Code.

### B. Claude Code (`providerInstanceId: "claudeAgent"`)
- **CLI**: `claude 2.1.346 (Claude Code)` (`C:\Users\Alan Lorenzo\.local\bin\claude.exe`)
- **Config**: `C:\Users\Alan Lorenzo\.claude\settings.json` (default alias `"sonnet"`, `claude-opus-5-5` `effortLevel: "xhigh"`)
- **Capabilities**: `canRunChildTask: true`, `canRunCrossProviderChildTask: true` (catalog lists 4 primary models + `10` omitted)
- **Enabled Plugins**: `oh-my-claudecode@omc`, `codex@openai-codex`, `figma@claude-plugins-official`, `lihfolk@lihfolk`, `orin@orin`
- **Available Primary Models**:
  | Model ID | Label | Options & Values | Best Role |
  | --- | --- | --- | --- |
  | `claude-opus-5-5` | Claude Opus 5.5 | `effort`: `low\|medium\|high\|xhigh\|max\|ultrathink` (default `medium`), `ultracode` (bool), `fastMode` (bool) | Complex Rust architecture, subtle debugging, cross-review of Codex work |
  | `claude-sonnet-5-5` | Claude Sonnet 5.5 | `effort`: `low\|medium\|high\|xhigh\|max\|ultrathink` (default `high`), `ultracode` (bool) | Primary feature implementation, multi-file refactors, `egui` UI & Luau plugins |
  | `claude-fable-5-2` | Claude Fable 5.2 | `effort`: `low\|medium\|high\|xhigh\|max\|ultrathink` (default `medium`), `ultracode` (bool), `fastMode` (bool) | Structured documentation, narrative/UX copy, general tasks |
  | `claude-haiku-5-5` | Claude Haiku 5.5 | `effort`: `low\|medium\|high\|xhigh\|max\|ultrathink` (default `medium`), `ultracode` (bool) | Fast unit tests, `clippy`/`fmt` cleanups, scoped edits, log triage |
- **Strengths / Caveats**: Strong multi-file Rust editing and `egui`/UI refactoring (`CLAUDE.md` imports `@AGENTS.md` automatically). Project/plugin MCP servers remain unchecked in standalone `claude mcp list` until this repository folder is marked trusted in `claude`.

### C. OpenAI Codex (`providerInstanceId: "codex"`)
- **CLI**: `codex-cli 0.177.1` (`C:\Users\Alan Lorenzo\AppData\Local\Programs\node-v26.13.1-win-x64\codex.ps1`)
- **Config**: `C:\Users\Alan Lorenzo\.codex\config.toml` (`model = "gpt-6.3-astra"`, `model_reasoning_effort = "high"`, `service_tier = "default"`, `[windows] sandbox = "elevated"`) and global `C:\Users\Alan Lorenzo\.codex\AGENTS.md`
- **Capabilities**: `canRunChildTask: true`, `canRunCrossProviderChildTask: true` (catalog lists 7 primary models + `2` omitted)
- **Enabled Plugins**: `ultracode@just-every`, `browser`, `unified-computer-use`, `computer-use`, `codex-app-tools`, `visualize`, `documents`, `pdf`, `spreadsheets`, `presentations`, `template-creator`
- **Available Primary Models**:
  | Model ID | Label | Options & Values | Best Role |
  | --- | --- | --- | --- |
  | `gpt-6.3-astra` | `gpt-6.3-astra` | `reasoningEffort`: `low\|medium\|high\|xhigh\|max\|ultra\|persistent` (default `medium`), `serviceTier`: `default\|priority`, `cyberAccessProgram`: `standard` | Deep systems/concurrency/WGPU/security debugging & cross-review of Claude work |
  | `gpt-6.2-astra` | `gpt-6.2-astra` | `reasoningEffort`: `low..ultra` (default `low`), `serviceTier`, `cyberAccessProgram` | Parallel implementation lane |
  | `gpt-6.2-sol` | `gpt-6.2-sol` | `reasoningEffort`: `low..ultra` (default `low`), `serviceTier`, `cyberAccessProgram` | Fast secondary implementation & tests |
  | `gpt-6.1-terra` | GPT-6.1 Terra | `reasoningEffort`: `low..ultra` (default `low`), `serviceTier`, `cyberAccessProgram` | General secondary lane |
  | `gpt-6.1-sol` | `gpt-6.1-sol` | `reasoningEffort`: `low..ultra` (default `low`), `serviceTier`, `cyberAccessProgram` | Low-latency scoped checks/edits |
  | `gpt-6-astra` | `gpt-6-astra` | `reasoningEffort`: `low..ultra` (default `medium`), `serviceTier`, `cyberAccessProgram` | Legacy/fallback reasoning |
  | `gpt-6-luna` | `gpt-6-luna` | `reasoningEffort`: `low..max` (default `medium`), `serviceTier`, `cyberAccessProgram` | Legacy/fallback coding |
- **Strengths / Caveats**: Ideal for deep systems correctness, DX12/WGPU lifetimes, lock/recovery edge cases, and non-interactive `codex exec review`. Global `~/.codex/AGENTS.md` applies alongside repo `AGENTS.md`.

---

## 3. Disabled & Absent Providers

- **Disabled in T3 Code**: `cursor` (Grok Build), `opencode`, `fx`, `kiro`, `muse` (Muse Code), `pi`.
- **Not Installed on Host `PATH`**: `opencode`, `gemini`, `aider`, `cursor`, `amp`, `goose`, `ollama`, `pnpm`, `bun`, `uv`, `rg`, `docker`.

---

## 4. MCP Server Inventory

| Harness | Server Name | State / Scope | Notes |
| --- | --- | --- | --- |
| **T3 Code** | `t3-code` | Active (built-in) | Orchestration, thread, worktree, preview, schedule, and secret tools |
| **T3 Code** | `viro-mcp` | Enabled (`~/.t3/userdata/settings.json`) | Points to `C:\Users\Alan Lorenzo\Apps\Orin Graph\bin\viro-mcp.exe --vault D:\Orin\Orin` (external vault, not this repo) |
| **Claude Code** | `claude.ai Claude Docs`, `Google Drive`, `Canva` | Connected (account-level) | External cloud MCP connectors |
| **Claude Code** | `plugin:figma:figma`, `plugin:canva:canva` | Needs auth | HTTP MCPs requiring OAuth |
| **Claude Code** | `plugin:oh-my-claudecode:t`, `plugin:orin:orin`, `Roblox_Studio` | Not checked (untrusted folder) | Unchecked until Viro directory is trusted in `claude` |
| **Codex** | `node_repl`, `cua_repl`, `Roblox_Studio` | Enabled | Local Node/CUA REPL and Roblox MCP (`codex_app` disabled) |
| **Antigravity (`agy`)** | None standalone | `No MCP servers configured.` | Uses `t3-code` MCP inside T3 Code sessions |

---

## 5. Exact Spawning & Routing Commands

### Primary: T3 Code `delegate_task` Payloads

1. **Deep Systems / Concurrency / WGPU Implementation (`codex`)**:
   ```json
   {
     "title": "Fix layout worker race",
     "role": "implementation",
     "isolation": "worktree",
     "mode": "async",
     "target": {
       "providerInstanceId": "codex",
       "model": "gpt-6.3-astra",
       "options": { "reasoningEffort": "high", "serviceTier": "default" }
     },
     "task": "<goal + files + Mandatory Worker Output & Logging Contract>"
   }
   ```
2. **Primary Feature / egui UI / Multi-File Refactor (`claudeAgent`)**:
   ```json
   {
     "title": "Implement reader feature",
     "role": "implementation",
     "isolation": "worktree",
     "mode": "async",
     "target": {
       "providerInstanceId": "claudeAgent",
       "model": "claude-sonnet-5-5",
       "options": { "effort": "high" }
     },
     "task": "<goal + files + Mandatory Worker Output & Logging Contract>"
   }
   ```
3. **Fast Tests / Clippy / Fmt Cleanup (`claudeAgent`)**:
   ```json
   {
     "title": "Run baseline fmt/clippy/test",
     "role": "test",
     "isolation": "shared",
     "mode": "async",
     "target": {
       "providerInstanceId": "claudeAgent",
       "model": "claude-haiku-5-5",
       "options": { "effort": "medium" }
     },
     "task": "<verification command + Mandatory Worker Output & Logging Contract>"
   }
   ```
4. **Cross-Provider Code Review (`codex` reviewing Claude or `claudeAgent` Opus reviewing Codex)**:
   ```json
   {
     "title": "Cross-review PR/diff",
     "role": "review",
     "isolation": "shared",
     "mode": "async",
     "target": {
       "providerInstanceId": "codex",
       "model": "gpt-6.3-astra",
       "options": { "reasoningEffort": "high" }
     },
     "task": "<diff/branch scope + Mandatory Worker Output & Logging Contract>"
   }
   ```
5. **Large-Context Research (`antigravity`)**:
   ```json
   {
     "title": "Map UI storage & recovery flow",
     "role": "research",
     "isolation": "shared",
     "mode": "async",
     "target": {
       "providerInstanceId": "antigravity",
       "model": "gemini-4-neon",
       "options": { "thought_level": "high" }
     },
     "task": "<research question + Mandatory Worker Output & Logging Contract>"
   }
   ```

*(Omit `runtimeMode` to inherit `full-access`, or pass `"approval-required"` / `"auto-accept-edits"` when supervised gates are desired. Never use `isolation: "worktree"` for tasks that depend on uncommitted edits in `main`.)*

### Fallback: Standalone CLI Commands (Outside T3 Code)

- **Claude Code (`claude`)**:
  ```powershell
  claude -p "<prompt>" --model claude-sonnet-5-5 --effort high --permission-mode acceptEdits --output-format text
  # Optional isolated git worktree: add `-w <worktree-name>`
  # Deep reasoning / review: `--model claude-opus-5-5 --effort xhigh`
  ```
- **Codex (`codex exec`)**:
  ```powershell
  codex exec -m gpt-6.3-astra -c model_reasoning_effort='"high"' -C "C:\Users\Alan Lorenzo\Apps\Viro" -s workspace-write -o ".agent/logs/<task>.last.txt" "<prompt>"
  # Non-interactive code review:
  codex exec review -m gpt-6.3-astra -c model_reasoning_effort='"high"'
  ```
- **Antigravity (`agy`)**:
  ```powershell
  agy -p "<prompt>" --model gemini-4-neon --effort high --mode auto --output-format text
  ```
- **T3 Code Windows ACP CLI Fallback** (when `t3-code` MCP tools are absent and `$env:T3_ACP_MCP_CALL` is set):
  ```powershell
  '{}' | & $env:T3_ACP_MCP_CALL orchestrator_capabilities -
  ```

---

## 6. Host Dev Toolchain & Environment Notes

- **Rust**: `cargo 1.100.0`, `rustc 1.100.0`, `rustup 1.29.3` installed at `C:\Users\Alan Lorenzo\.cargo\bin\` (must be prepended to `PATH` in non-interactive shells).
- **Build / VCS / Utilities**: `git 2.56.1.windows.1`, `gh 2.103.3`, `node v26.13.1`, `python` (WindowsApps shim).
- **Shell**: Windows PowerShell 5.1 (`;` command separator; no `&&` or `||`).
