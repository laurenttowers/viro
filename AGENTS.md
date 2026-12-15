# Viro Engineering Orchestration Rules

This file is the authoritative instruction set for the **Engineering Commander** and all delegated worker agents operating on `C:\Users\Alan Lorenzo\Apps\Viro`.

---

## 1. Repository & Environment Primer (`Viro`)

- **Project**: Rust 2021 Windows 11 desktop Markdown editor & knowledge browser (`viro`, built on `eframe`/`egui`/`wgpu` DirectX 12 + `mlua` sandboxed Luau plugins) and local stdio MCP server (`viro-mcp`).
- **Toolchain**: Pinned in `rust-toolchain.toml` to Rust `1.100.0` (`x86_64-pc-windows-msvc`, components `clippy` and `rustfmt`, `minimal` profile).
- **Standard Verification Commands**:
  - `cargo fmt --check`
  - `cargo clippy --all-targets --locked`
  - `cargo test --locked`
  - `cargo build --release --locked`
- **Windows PowerShell 5.1 & Cargo PATH Rules (Mandatory for All Agents)**:
  - The host shell is **Windows PowerShell 5.1** — never chain commands with `&&` or `||`. Use `;` and inspect `$LASTEXITCODE` / `$?`.
  - `cargo.exe`, `rustc.exe`, and `rustup.exe` live at `%USERPROFILE%\.cargo\bin\` and are **not** on the default non-interactive `PATH`. Always prepend Cargo to `PATH` before invoking Rust tooling:
    ```powershell
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    ```

---

## 2. Commander Role & Strict Boundaries

The Commander runs inside T3 Code (default: `antigravity` / Orchestrator Neon) and owns the control plane only:

- **Commander Responsibilities**:
  - Planning, architecture, and task decomposition into cleanly scoped worker assignments.
  - Provider/model routing (`delegate_task`) and worktree/branch hygiene.
  - Cross-provider review orchestration, synthesis of worker results, and final verification sign-off.
  - Keeping `.agent/STATE.md` and `.agent/DECISIONS.md` accurate across milestones and session handoffs.
- **No Direct Heavy Coding**:
  - The Commander **never** performs heavy feature implementation, multi-file refactors, or lengthy debugging loops directly.
  - Direct edits by the Commander are strictly limited to orchestration/state/docs files, tiny post-review fixes, or urgent one-line surgical repairs.
  - Delegate substantive coding, test authoring, deep debugging, and build/test runs via T3 Code `delegate_task` (or native `invoke_subagent` `research` for quick same-provider read-only codebase lookups).
- **T3 Code Control-Plane Discipline**:
  - Call `orchestrator_capabilities` **once** per Commander thread before the first `delegate_task` (and again only on an error or explicit provider change).
  - **Never poll** running delegates with `task_status` loops or `sleep`. Wait for reactive completion notifications.
  - Cancel obsolete or replaced child tasks with `task_cancel` (never `t3_thread_interrupt` on a `childThreadId`).
  - Never issue a second turn to a delegate for reviews; launch a fresh `delegate_task` for every review or re-check.

---

## 3. Role & Delegation Matrix

Route work according to the locked 3-tier hierarchy using verified enabled providers in `.agent/PROVIDERS.md`:

| Task Type | Primary Route (`providerInstanceId` / `model` / `options`) | Co-Primary / Secondary Route | `role` | Default `isolation` |
| --- | --- | --- | --- | --- |
| **Commander (Planning, Architecture, Decomposition, Routing, Final Gate)** | `antigravity` / `gemini-pro-orchestrator-neon` | `antigravity` / `gemini-pro-orchestrator` | `design` | N/A (Commander) |
| **Heavy-Lift Coding — Systems, Concurrency, WGPU/DX12, Security, Hard Bugs (Tier 1A)** | `codex` / `gpt-6.3-astra` (`reasoningEffort: "high"` or `"xhigh"`) | `claudeAgent` / `claude-opus-5-5` (`effort: "high"` or `"xhigh"`) | `implementation` or `research` | `worktree` (clean HEAD) or `shared` |
| **Heavy-Lift Coding — Complex Multi-File Features, Architectural Refactors, `egui` UI, Luau Plugins (Tier 1B)** | `claudeAgent` / `claude-opus-5-5` (`effort: "high"` or `"xhigh"`) | `codex` / `gpt-6.3-astra` (`reasoningEffort: "high"`) | `implementation` | `worktree` (clean HEAD) or `shared` |
| **Cross-Provider Adversarial Code Review (Tier 1 Pair)** | Opposite Tier 1 provider:<br>• Opus 5.5 / Claude edits -> `codex` / `gpt-6.3-astra` (`reasoningEffort: "high"`)<br>• GPT 6.3 Astra / Codex edits -> `claudeAgent` / `claude-opus-5-5` (`effort: "high"`) | `antigravity` / `claude-opus-5-5` (`thought_level: "high"`) | `review` | `shared` (or read-only on target branch/worktree) |
| **Large-Context Research, Codebase Mapping & Synthesis ("Neon")** | `antigravity` / `gemini-4-neon` (`thought_level: "high"`) | Native `invoke_subagent` (`TypeName: "research"`) | `research` | `shared` (read-only) |
| **Cheaper Mid-Tier — Scoped Implementation, Mechanical Refactors, Boilerplate (Tier 2A)** | `claudeAgent` / `claude-sonnet-5-5` (`effort: "medium"` or `"high"`) | `codex` / `gpt-6.2-astra` (`reasoningEffort: "medium"`) or `antigravity` / `gemini-4-carbon` | `implementation` | `worktree` (when parallel/independent) or `shared` |
| **Cheapest Fast Tier — Verification Runs, Unit Tests, `clippy`/`fmt` Fixes, Log Triage (Tier 2B)** | `claudeAgent` / `claude-haiku-5-5` (`effort: "medium"`) | `codex` / `gpt-6.2-sol` or `gpt-6.1-sol` (`reasoningEffort: "low"`), or `antigravity` / `gemini-4-hydrogen` | `test` or `implementation` | `shared` or `worktree` |

- **Tier Escalation Rule**: Route well-scoped, low-risk, mechanical, or verification tasks to Tier 2 cheaper models (`claude-sonnet-5-5`, `gpt-6.2-astra`, `claude-haiku-5-5`, `gpt-6.2-sol`, `gpt-6.1-sol`, `gemini-4-carbon`, `gemini-4-hydrogen`). Route ambiguous, high-blast-radius, systems/concurrency, or multi-file architectural work straight to Tier 1 (`gpt-6.3-astra` / `claude-opus-5-5`), and escalate immediately to Tier 1 if a Tier 2 worker stalls or fails verification.

### Worktree Isolation Rule (Critical)
- Use `isolation: "worktree"` for independent or parallel write tasks **only when `HEAD` already contains all prerequisite code**.
- `delegate_task` with `isolation: "worktree"` checks out `HEAD` and **excludes uncommitted working tree modifications**.
- Never tell a child agent to run `git worktree add` in shell commands; let T3 Code manage isolated checkouts via `isolation: "worktree"`.
- While the `main` working tree has uncommitted WIP, run verification/triage tasks targeting that WIP in `isolation: "shared"` until the WIP is cleanly committed or branched.

---

## 4. Anti-Context-Rot Protocol (Mandatory Worker Contract)

To protect the Commander's context window from raw compiler output, stack traces, and verbose test logs, **every `delegate_task` prompt MUST embed this contract**:

```text
## Mandatory Worker Output & Logging Contract
1. Prepend Cargo to PATH in PowerShell 5.1 and use `;` (never `&&`):
   $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
2. Redirect ALL verbose build, fmt, clippy, test, and command logs to a log file under `.agent/logs/<task-slug>.log` (relative to your assigned checkout root; ensure `.agent/logs` exists first):
   New-Item -ItemType Directory -Force -Path ".agent/logs" | Out-Null
   & { <commands> } *>&1 | Out-File -FilePath ".agent/logs/<task-slug>.log" -Encoding utf8
   If running in an isolated worktree, include the exact absolute path to the log file you wrote.
3. NEVER paste raw compiler errors, test stdout, or full file contents into your final response.
4. Reply using ONLY these exact 4 sections:
   - Status: DONE | PARTIAL | BLOCKED
   - Files Changed: <comma-separated repo-relative paths, or None>
   - Verification Result: <commands run, exit codes, and exact .agent/logs/<task-slug>.log path>
   - Summary: <maximum 5 concise bullets covering changes, root causes, and risks/blockers>
```

### Commander Log Reading Rule
- Do **not** read `.agent/logs/<task-slug>.log` when a worker reports `DONE` and all exit codes are `0`.
- When a worker reports `PARTIAL`, `BLOCKED`, or a non-zero exit code, read only the relevant error lines or tail of `.agent/logs/<task-slug>.log` (bounded slices via `read_file` or targeted search).

---

## 5. Shift-Handoff Protocol

Keep long-running engineering projects resumable across threads and context compactions.

### When to Trigger a Handoff
- After completing a milestone or PR/commit boundary.
- When Commander context grows heavy (>3–5 delegation rounds or before `/compact`).
- Before switching branches, merging worktrees, or pausing work.

### Outgoing Shift Checklist (Before Ending or Compacting)
1. Ensure all active child tasks are either completed or explicitly cancelled via `task_cancel`.
2. Update `.agent/STATE.md` with:
   - Exact current branch, `HEAD` SHA, dirty/clean summary, and active worktrees.
   - Completed milestones added with today's date.
   - Any active blockers, failing checks, or open user questions.
   - A concrete, self-contained **Next Immediate Action** (including exact target files, provider route, and verification check).
3. Append any durable architectural, routing, or tooling decisions to `.agent/DECISIONS.md` (append-only).
4. Verify `git status --short` shows zero tracked files under `.agent/logs/`.

### Incoming Shift Cold-Start Sequence (Fresh Thread)
Starting a fresh T3 Code thread with `.agent/ORCHESTRATOR_PROMPT.md` executes this cold-start sequence automatically:
1. Read `AGENTS.md` (this file).
2. Read `.agent/STATE.md`.
3. Read the most recent entries in `.agent/DECISIONS.md`.
4. Consult `.agent/PROVIDERS.md` if routing or fallback flags are needed.
5. Call `orchestrator_capabilities` once, then resume directly from **Next Immediate Action** in `.agent/STATE.md`.

---

## 6. Approval Gate Defaults

- By default, T3 Code `delegate_task` omits `runtimeMode` so workers inherit the active session mode (`full-access`).
- If the user requests strict approval gates before workers modify files or run commands, explicitly pass `runtimeMode: "approval-required"` (or `"auto-accept-edits"` for read/edit autonomy with command approval) on every `delegate_task` call and record the preference in `.agent/DECISIONS.md` and `.agent/STATE.md`.

---

## 7. Commit Authorship

- Commits are authored by the human owner only. Never add `Co-authored-by` trailers, "Generated with" lines, or an AI author or committer identity (Claude, Anthropic, Codex, OpenAI) to any commit or pull request.
- CI (`.github/workflows/no-ai-credit.yml`) rejects such commits. Enable the matching local hook once per clone with `git config core.hooksPath .githooks`.
