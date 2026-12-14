# Viro Architectural & Orchestration Decision Log

> **Append-Only Rule**: Never overwrite or delete prior entries. When reversing or refining an earlier decision, append a new `ADR-NNN` entry referencing the superseded ID (`Supersedes: ADR-XXX`).

---

## ADR-001: T3 Code `delegate_task` as Primary Multi-Provider Worker Bus
- **Date**: 2026-12-14
- **Status**: Accepted
- **Context**: Three coding harnesses are installed and enabled inside T3 Code (`antigravity`, `claudeAgent`, `codex`), while six other T3 provider instances (`cursor`, `opencode`, `fx`, `kiro`, `muse`, `pi`) are disabled and CLIs such as `aider`/`gemini`/`ollama` are absent.
- **Decision**: Route all Commander-to-worker delegation through T3 Code's `delegate_task` tool (`orchestrator_capabilities` called once per Commander thread). Document standalone CLI invocations (`claude -p`, `codex exec`, `agy -p`) in `.agent/PROVIDERS.md` strictly as out-of-band fallbacks.
- **Consequences**: Preserves centralized thread lifecycle tracking, built-in `isolation: "worktree"` support, reactive completion notifications (zero polling), and clean cancellation via `task_cancel`.

## ADR-002: Commander & Worker Specialization Matrix
- **Date**: 2026-12-14
- **Status**: Accepted
- **Context**: `Viro` mixes low-level Rust systems/DX12/WGPU/file-locking code (`src/layout`, `src/watch.rs`, `src/ui/gpu.rs`, `src/ui/storage.rs`, `src/ui/update.rs`), complex `egui` UI & Luau runtime modules (`src/ui/*`, `src/ui/extensions/lua/*`), and `viro-mcp` integration tests.
- **Decision**:
  - **Commander**: `antigravity` / `gemini-pro-orchestrator-neon` handles planning, task decomposition, worktree hygiene, review synthesis, and final verification—never heavy coding.
  - **Deep Systems / Concurrency / WGPU / Release Security**: Primary `codex` / `gpt-6.3-astra` (`reasoningEffort: "high"`/`"xhigh"`); secondary `claudeAgent` / `claude-opus-5-5` (`effort: "xhigh"`).
  - **Primary Feature & UI Implementation**: `claudeAgent` / `claude-sonnet-5-5` (`effort: "high"`); secondary parallel lane `codex` / `gpt-6.3-astra` or `gpt-6.2-astra` (`reasoningEffort: "medium"`).
  - **Fast Scoped Edits / Tests / Lint / Triage**: `claudeAgent` / `claude-haiku-5-5` (`effort: "medium"`) or `codex` / `gpt-6.2-sol` (`reasoningEffort: "low"`).
  - **Cross-Provider Code Review**: Always pair the opposite provider family (`codex` reviews Claude output; `claudeAgent` Opus reviews Codex output).
  - **Large-Context Research**: `antigravity` / `gemini-4-neon` (`thought_level: "high"`) or native read-only `research` subagent.
- **Consequences**: Balances reasoning depth, speed, and independent defect detection via cross-provider reviews.

## ADR-003: Root Instruction Files & `.agent/` State Layout
- **Date**: 2026-12-14
- **Status**: Accepted
- **Context**: Repository contained no `AGENTS.md`, `CLAUDE.md`, `.cursorrules`, or `.agent/` directory. Both Codex (`~/.codex/AGENTS.md` + project `AGENTS.md`) and Claude Code (`CLAUDE.md`) automatically consume root instruction files.
- **Decision**: Maintain `AGENTS.md` as the single canonical orchestration prompt at the repository root, create `CLAUDE.md` importing `@AGENTS.md` plus Claude-specific operational notes, and store live inventory/state/decisions/logs under `.agent/`. Add `/.agent/logs/` (above `*.log`) to `.gitignore` so `.agent/PROVIDERS.md`, `.agent/STATE.md`, and `.agent/DECISIONS.md` remain versionable while worker log dumps stay untracked.
- **Consequences**: Zero instruction drift between Codex, Claude Code, and Antigravity, while keeping `.agent/logs/` clean in `git status`.

## ADR-004: Anti-Context-Rot Worker Output & Logging Protocol
- **Date**: 2026-12-14
- **Status**: Accepted
- **Context**: `cargo clippy`, `cargo test`, and `cargo build` outputs in Rust/WGPU workspaces quickly exhaust orchestrator context windows if returned inline across multiple worker turns.
- **Decision**: Require every `delegate_task` prompt to include the **Mandatory Worker Output & Logging Contract**: redirect all verbose stdout/stderr to `.agent/logs/<task-slug>.log` and return only `Status`, `Files Changed`, `Verification Result`, and a maximum 5-bullet `Summary`. Commander inspects `.agent/logs/<task-slug>.log` selectively only on non-zero exit codes, `PARTIAL`, or `BLOCKED` outcomes.
- **Consequences**: Keeps Commander sessions lean across many parallel worker cycles and supports deterministic shift handoffs via `.agent/STATE.md`.

## ADR-005: Clean-HEAD Worktree Discipline & Explicit Cargo PATH Setup
- **Date**: 2026-12-14
- **Status**: Accepted
- **Context**: Audit revealed (a) `cargo.exe`/`rustc.exe` at `%USERPROFILE%\.cargo\bin` are absent from the default non-interactive Windows PowerShell `PATH`, and (b) `main` currently holds 72 modified tracked files and 3 untracked files on top of `8e363e4`, which `isolation: "worktree"` omits when branching from `HEAD`.
- **Decision**: Require every worker command invoking Rust tools to prepend `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"` using PowerShell 5.1 `;` syntax, and forbid `isolation: "worktree"` for tasks dependent on uncommitted WIP until `main` is verified and committed cleanly.
- **Consequences**: Prevents spurious `cargo: command not found` failures and avoids wasted worktree runs against stale `HEAD` code.

## ADR-006: User-Locked Model Tiering — Dual Heavy-Lift Coding Agents & Perduring Orchestrator Prompt
- **Date**: 2026-12-14
- **Status**: Accepted (`Supersedes: ADR-002`)
- **Context**: User locked explicit model roles: `gpt-6.3-astra` and `claude-opus-5-5` as co-primary heavy-lift coding agents, Neon (`gemini-pro-orchestrator-neon` / `gemini-4-neon`) as the strong orchestration and research tier, and all remaining catalog models as cheaper workhorses. User also requested a reusable prompt to bootstrap a perduring orchestrator in any fresh thread.
- **Decision**: Promote `claude-opus-5-5` alongside `gpt-6.3-astra` as Tier 1 co-primary heavy-lift coding & adversarial cross-review agents; designate `claude-sonnet-5-5`, `gpt-6.2-astra`, `claude-haiku-5-5`, `gpt-6.2-sol`, `gpt-6.1-sol`, `gemini-4-carbon`, and `gemini-4-hydrogen` as Tier 2 cost-optimized workers; store the canonical reusable prompt at `.agent/ORCHESTRATOR_PROMPT.md`.
- **Consequences**: Complex coding gets flagship reasoning across both provider families with true Tier 1 cross-provider reviews, mechanical/test/lint workloads stay cheap and fast, and fresh T3 Code threads can cold-boot the orchestrator verbatim.

## ADR-007: Rollback-Safe Collection Rule Serialization (`typed_conditions` + `RuleOp::Unknown`)
- **Date**: 2026-12-14
- **Status**: Accepted
- **Context**: Opus 5.5 adversarial review of Viro QoL Batch 1 (`M2`) identified that serializing typed rule objects inside `Group::conditions` breaks rollback to pre-Batch-1 releases (causing `Workspace::decode_repaired` to fail the entire session) and causes an unknown `RuleOp` to reject the entire workspace.
- **Decision**: Keep `Group::conditions` strictly tuple-only (`Vec<(String, String)>`) on disk, serialize typed rules in a separate `typed_conditions` array (`skip_serializing_if = "Vec::is_empty"`, with optional `position` metadata only when interleaved before legacy tuples), add `#[serde(other)] RuleOp::Unknown` (matching nothing), and decode both arrays leniently so malformed entries are skipped without rejecting workspace tabs/bookmarks.
- **Consequences**: Preserves full session restore across rollbacks and future operators while retaining exact UI rule ordering and backward compatibility with existing JSON test fixtures.
