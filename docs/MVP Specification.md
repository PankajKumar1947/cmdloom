**Goal:** Build Cmdloom, a lightweight, local-first CLI assistant that predicts the next useful command from what the developer is doing, not just what they have typed. It should work in the user's existing terminal on macOS and Linux, require no cloud account for its core features, and leave command execution under the user's control.

**MVP decision:** Use a small native Rust binary, Zsh, embedded SQLite and deterministic context ranking. Prioritize small installation size, fast startup, low memory consumption and a dependency-free user installation (no Rust toolchain, Node.js runtime, or database server required for precompiled releases). Add opt-in output capture and error-aware suggestions. Treat voice dictation for OpenCode as a separate optional integration, not a prerequisite for shipping.

## 1. Product scope

Your earlier **Create Command Suggestions** conversation established the goal of context-aware history suggestions, combining project structure, dependencies, Git state, recent command sequences and success/failure. The **Linux Jarvis Alternatives** discussion explored full desktop agents and Mac dictation for OpenCode, with a useful workflow: speak, review the text, then submit. This MVP combines the terminal-native intelligence of the first idea with only the dictation portion of the second.

Target users: developers who switch between repositories and repeatedly run build, test, Git, and development commands. Priority workflows: Next.js, NestJS, pnpm/Turborepo, Docker Compose and Git. A user should get value even when entering a new repository with no history.

## 2. Existing solutions and the gap

Comparison based on documented capabilities as of 17 December 2026. A gap below means the documented feature is not the primary workflow, not proof that the product has no other capabilities.

| Solution | Context it uses | Gap relative to this MVP |
| - | - | - |
| [Zsh Autosuggestions](https://github.com/zsh-users/zsh-autosuggestions) | History, current prefix, completion and preceding command matching | Does not document live Git state or output-aware next-action ranking in its built-in strategies. |
| [Atuin](https://docs.atuin.sh/main/guide/advanced-usage/) | Directory, repository, session, timestamps and exit-code history | Strong contextual retrieval; the opportunity is next-action prediction and project-script discovery beyond history search. |
| [McFly](https://github.com/cantino/mcfly) | Directory, recent command sequence, frequency, recency, selection and exit status | Closest local ranking reference. Primarily upgrades reverse history search, rather than discovering new commands from project manifests and output. |
| [Warp Next Command](https://docs.warp.dev/agents/local-agents/active-ai/) | LLM predictions from history, branch, directory, exit codes and recent input/output | Closest functional competitor; operates in Warp. Differentiate through existing-terminal support and offline core suggestions. |
| [TheFuck](https://github.com/nvbn/thefuck) | Corrections for the last shell command | Reactive correction rather than ongoing prediction of successful next actions. |
| [ShellGPT](https://github.com/TheR1D/shell_gpt) | LLM-generated commands from prompts, shell integration | Useful explicit requests; local, automatic project-aware ranking is the proposed default here. |

**Positioning:** Do not claim the idea is unique or that existing assistants are not context-aware. Warp already covers much of the concept, and McFly covers local ranking. The opportunity is a compact, transparent assistant for existing terminal setups, with project-aware cold starts, no model calls during normal typing, and clear reasons for suggestions. Validate whether this combination is compelling before adding AI features.

## 3. MVP functional requirements

- **Inline completion:** show one ghost-text suggestion compatible with the typed prefix; accept into the editable buffer using a configurable key (for example, Right Arrow). Never execute on acceptance. A separate key opens up to three next-action candidates and one-line reasons, including when the prompt is empty.

- **Context collection:** capture the command, starting working directory, repository root, branch, basic Git status, exit status, duration and session identifier on command lifecycle events; link the previous command in that session.

- **Local history:** import recent shell history once (unknown fields stay unknown), then track richer events. Learn sequence patterns, successful commands, frequency and recency per repository.

- **Project discovery:** inspect nearest package.json, lockfiles, package-manager declaration, workspace markers, Docker Compose files and Makefile targets. Generate only commands supported by inspected manifests or verified tool availability. Cache parsed metadata and invalidate on file change or directory change.

- **Failure recovery:** where the previous command's output is available, detect a small set of common errors and propose an inspection or recovery command. When the output is unavailable, use exit status and label the weaker context; do not invent an error.

- **Privacy and control:** enable/disable suggestions, pause collection, exclude directories or command patterns, clear local history, and uninstall without modifying user history. No background recording or remote calls by default.

### Example interactions

| Observed context | Suggested command and reason |
| - | - |
| Enter a new Next.js repository with pnpm-lock.yaml and a dev script | `pnpm dev` — actual script and package manager discovered, no command history required. |
| `git add .` succeeded; previous local pattern was add → diff → commit | `git diff --cached` — inspect staged changes before committing. |
| `pnpm dev` failed; captured output says port 3000 is in use | `lsof -nP -iTCP:3000 -sTCP:LISTEN` — inspect the listener if lsof is present. No automatic process termination. |
| Switch from a pnpm repo to an npm repo with a test script | `npm test` — current project overrides stale history from another repository. |

## 4. Lightweight architecture

```mermaid
flowchart TD
  A[Zsh hooks and ZLE widget] --> B[Cmdloom Rust context collector]
  B --> C[SQLite event history]
  B --> D[Cached Git and manifest metadata]
  E[Opt-in output capture] --> B
  C --> F[Candidate generator and ranker]
  D --> F
  F --> G[Safety and freshness filter]
  G --> H[Inline suggestion or shortlist]
  H --> I[User edits and presses Enter]
```

| Component | Implementation |
| - | - |
| Shell adapter | Zsh preexec/precmd/chpwd hooks and ZLE widgets; keep shell code minimal. No terminal replacement. |
| CLI core | Rust binary using `lexopt` for small CLI argument parsing and the standard library where practical: context detection, candidate selection, rule evaluation, config and JSON IPC via subprocesses. No long-running daemon by default. |
| Storage | Embedded SQLite via `rusqlite` with indexed events by repository/session/time; use transactions and WAL for multiple terminals. Bundle SQLite for portable precompiled releases. Store only bounded history and redacted context. |
| Project scanner | Read small, known manifest files with `serde_json` and standard filesystem APIs; avoid recursively indexing source code. Cache by repository, file metadata and directory. Use existing Git commands rather than bundling a Git implementation. |
| Suggestion UI | Async request, debounce, discard stale results when buffer/context changes, preserve native completion, bind configurable acceptance key. |
| Optional AI | Explicit `cmdloom ask` mode, not on keystrokes. Pass only approved, redacted, bounded context to a selected provider; validate response before offering commands. Defer until core quality is measured. |

### Build and runtime constraints

- One Cargo project with small modules for shell integration, context, history, ranking, safety and CLI commands. Start with Rust's built-in unit and integration tests; avoid unnecessary frameworks and dependencies.

- Compile optimized release binaries. Test Cargo release options such as stripping symbols, LTO, `opt-level = "s"` or `"z"`, and `codegen-units = 1`; select the profile with the best measured size/latency trade-off. [Cargo release profiles](https://doc.rust-lang.org/cargo/reference/profiles.html).

- Keep suggestions local: no Tokio runtime, network calls, embedded LLM, vector database or persistent background service in the core. Shell hooks collect context at command boundaries; asynchronous suggestions reuse cached metadata and cancel stale work instead of rescanning Git/projects on every keystroke.

- The core uses one executable plus a small shell integration and bounded local database. Git is used only when available. Bundled SQLite adds binary bytes but avoids relying on an incompatible system SQLite version. Voice engines and model files remain separately installed.

### Context contract

One event contains `session_id`, `command`, `cwd_before`, `cwd_after`, `repo_root`, `branch`, `git_status_summary`, `started_at`, `duration_ms`, `exit_code`, `previous_event_id` and an optional `output_excerpt`. A current snapshot also contains discovered project commands, current input prefix, and available executables. Collect the exit code immediately in the post-command hook before another command changes it. Keep Git probes bounded and cache expensive operations. Handle non-repository directories and detached HEAD gracefully.

**Important limitation — previous output:** shell lifecycle hooks expose commands and exit codes, but do not automatically expose arbitrary stdout/stderr. For MVP, add an explicit `cmdloom capture -- <executable> [args...]` wrapper for non-interactive commands that forwards stdout/stderr to the terminal, keeps a small rolling redacted excerpt (e.g. 4 KB), propagates signals and returns the real exit code. Never rerun a failed command for capture. Builtins, pipelines, full-screen/interactive apps and remote sessions are not universally captured by this wrapper. Later evaluate a PTY or tmux/terminal integration, including TTY behavior, privacy, and prompt boundaries.

## 5. Suggestion engine

1. Generate candidates from prefix-matching history, successful next-command transitions in this repository, actual project scripts, Git state rules, and supported error patterns.

2. Before ranking, discard candidates incompatible with the prefix or current project, outdated paths, missing executables, excluded/secret-bearing commands, and unsafe auto-suggestions. Do not copy sensitive arguments from history.

3. Rank using normalized features (initial weights are tuning hypotheses): repo/cwd match 30%, previous-command transition 25%, project/Git/output relevance 20%, recency 10%, frequency 10%, and prior success 5%. Exact prefix match is an eligibility check for inline completion, not a score bonus. For new projects, use the project-derived baseline without penalizing missing history.

4. Deduplicate and return at most three candidates, each with a brief reason and confidence score. If evidence is weak, return no suggestion rather than a fabricated command. For known failures, prefer targeted diagnostic actions to repeating the failure.

5. Record accepted/rejected suggestions and eventual outcome locally for tuning; acceptance never runs anything. Compare ranking against simple most-recent prefix matching before changing weights or adding a model.

### Security defaults

- No autonomous command execution, privilege escalation, automatic destructive actions, or shell `eval` of model output. Insert literal candidate text only, with explicit user review and Enter to execute.

- Block or suppress unsolicited suggestions for destructive, broad, privileged or remote-mutating actions (e.g. force push, hard reset, database deletion). Risk rules are heuristic, not a security boundary; users can still type commands themselves.

- Skip leading-space/excluded history, token-like values, credentials and environment dumps; avoid reading .env, private keys, shell config secrets or arbitrary file contents. Apply redaction before storage and again before any optional provider request. Redaction cannot guarantee detection of every secret.

- Keep files user-only (0700 directory, 0600 data), separate sessions and projects, retention configurable (default proposed: 30 days or 10,000 events, whichever limit is reached first). Treat repository files and command output as untrusted data, never as instructions. No telemetry by default.

## 6. Optional voice input for OpenCode

Do not build a Jarvis-style desktop automation agent. First validate dictation using [OpenWhisp](https://openwhisp.app/) on macOS, which documents offline local transcription, with the OpenCode prompt focused. A cross-platform fallback to test is [OpenWhispr](https://github.com/OpenWhispr/openwhispr) (a separate project with local-mode support). In both cases configure the hotkey to insert or copy text only, not submit it.

Workflow: press push-to-talk → transcribe locally → paste into existing OpenCode TUI input → review/edit technical terms → manually submit. Do not feed dictated natural language directly into the shell as a command. For a future standalone voice feature, test [whisper.cpp](https://github.com/ggml-org/whisper.cpp/tree/master/examples/stream) for the STT layer. On Linux, use a supported Wayland/X11 clipboard path and fall back to manual paste. Request microphone permission only when voice is enabled; discard audio after transcription. [OpenCode CLI docs](https://opencode.ai/docs/cli/) also document `opencode run` for explicit noninteractive prompts, but it is not the default dictation path because it submits directly. Dictation tools and speech models must remain external to the core Cmdloom release to preserve its small size.

## 7. Implementation roadmap

Estimated four weeks for one developer working part-time (\~40–60 hours total). This is an implementation estimate, not a delivery commitment. Voice is optional and follows core acceptance. Allow additional time if learning Rust is necessary.

| Phase | Work | Exit criterion |
| - | - | - |
| Week 1 — Foundation | Rust CLI, Zsh hooks, config, SQLite, recent history import, per-session tracking | Records normal commands with correct directory and exit codes; works offline; disable/uninstall tested. |
| Week 2 — Context and candidates | Git snapshot, project scanner, project scripts, transition ranking, baseline comparison | Cold-start suggestions in pnpm/npm repos; context switch changes ranking; common Git workflows covered. |
| Week 3 — Output and UI | Capture wrapper, bounded redaction, three error rules, async ZLE suggestion widget, configurable key | Suggested text inserts without execution; captured error yields correct diagnostic; TTY/capture limitations documented. |
| Week 4 — Hardening | Performance profiling, stale-result cancellation, safety cases, concurrent sessions, macOS/Linux tests, optimized builds, GitHub Actions releases and Homebrew tap | All release gates below pass; publish tested binaries and provide simple install and rollback instructions. |
| Optional — Voice | Test existing dictation tools, then add standalone adapter only if necessary | Voice lands as editable text in OpenCode, no auto-send, audio remains local in configured offline mode. |

### Distribution and release plan

- **MVP:** GitHub Actions builds and tests stripped, precompiled binaries for macOS Apple Silicon/Intel and Linux x86_64/ARM64. Publish versioned archives and SHA-256 checksums through GitHub Releases; validate platform compatibility and installation on clean machines.

- **Homebrew:** provide a custom tap first, using `brew install OWNER/tap/cmdloom` (replace OWNER with the publisher's GitHub account when the tap exists). Later apply to Homebrew Core for `brew install cmdloom`. [Custom tap documentation](https://docs.brew.sh/How-to-Create-and-Maintain-a-Tap).

- **Cargo:** publish to crates.io when the name is available so developers can use `cargo install cmdloom`; source installation needs the Rust toolchain, unlike precompiled releases.

- **After MVP:** add AUR and Linux `.deb`/`.rpm` packages or other requested managers. Scoop can be considered only if Windows shell support is added. Package only the binary and essential shell integration, not dictation models or development dependencies.

The installation commands are planned examples, not currently published packages. Verify the working name and package namespace availability before publication.

## 8. MVP release gates

These are proposed targets to measure on a normal developer laptop, not achieved benchmarks.

- [ ] Collect and replay at least 100 consented or synthetic command-context cases across Git, pnpm/npm, Docker Compose and project switching. Top-3 accuracy ≥ 75% on labeled cases where a valid next action exists, and improve by at least 10 percentage points over most-recent matching on that same set. Track cold starts separately and include no-suggestion cases.

- [ ] Cached suggestion latency p95 ≤ 50 ms after dispatch, excluding configurable typing debounce but including CLI startup and local retrieval; prompt-hook overhead p95 ≤ 30 ms. Report cold-start latency separately. No blocking UI while scanning or ranking; canceled/stale responses must not replace newer ones.

- [ ] Target a stripped core binary of ≤ 5 MB (5,000,000 bytes) per supported architecture, including bundled SQLite but excluding the separate history database and optional voice models. Record actual binary size and peak memory usage on each release target; zero persistent background services and no paid APIs for the offline core.

- [ ] Ten representative new-repo scenarios choose the actual manifest script/package manager or decline; do not invent commands.

- [ ] Test failed output capture and missing output, normal exit codes/signals, multi-session isolation, and directory switches. On capture failures, degrade to history/project context.

- [ ] Verify zero automatic executions in acceptance tests, suppress defined high-risk commands and test redaction/exclusion using fake secrets. Core functionality works with networking disabled.

- [ ] Install, disable and uninstall on macOS and Linux with Zsh. Existing completion and shell history remain intact. Verify a precompiled binary and Homebrew tap install without a Rust toolchain; check that upgrading preserves the local database and configuration.

## 9. Explicitly out of scope

Full desktop control, screen understanding, wake-word listening, agentic multi-step execution, browser control, a custom terminal emulator, cloud sync, accounts, vector databases, model training, a GUI dashboard, and broad shell support. Bash/Fish, generic output capture, and optional LLM-based command generation are follow-ups only if the core experience earns them. Do not bundle speech models, embedded LLMs, a web server or a background daemon in the core MVP. Windows and its package managers are out of scope until cross-shell expansion.

**First engineering task:** implement `cmdloom init zsh`, `cmdloom suggest`, `cmdloom capture`, `cmdloom status` and `cmdloom clear` as working names. Build a repeatable test fixture with two small pnpm/npm projects and a synthetic Git history. Benchmark contextual ranking against plain shell history before investing in voice or AI. Cmdloom is the working project name; the architecture, ranking weights, performance targets and schedule are proposed defaults that can be tuned based on measurements.
