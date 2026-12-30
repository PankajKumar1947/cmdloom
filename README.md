# Cmdloom

Cmdloom suggests commands in Zsh using local SQLite history, project scripts, Git state and optionally captured errors. The executable embeds the shell adapter and SQLite. It makes no model calls and starts no persistent service.

## Try it in a disposable shell

From this checkout, run the following in Zsh. Building requires Rust 1.88+ and a C compiler. Skip the build if you already have the release binary.

```zsh
cargo build --release --locked
PATH="$PWD/target/release:$PATH" CMDLOOM_HOME="$(mktemp -d)" zsh -f
source <(cmdloom init zsh)
cmdloom status
cmdloom suggest --cwd fixtures/pnpm-app
cmdloom suggest --cwd fixtures/npm-app --json
```

The fixtures require the corresponding package manager on PATH for script suggestions. Type part of a command, then wait briefly. **Right Arrow** inserts the rest for editing. **Enter** runs the line. **Ctrl-G** lists up to three choices with reasons, even at an empty prompt. Tab retains native completion. Exit the disposable shell to restore the previous environment. The temporary profile remains in the directory printed by `cmdloom status` until removed.

## Install and remove

For a source install, use `cargo install --path . --locked` and put Cargo's bin directory on PATH. For a prebuilt install, check the archive against SHA256SUMS, extract it and put the single executable on PATH. No Rust installation is needed to run it. For example, from the macOS archive directory on Apple Silicon:

```zsh
shasum -a 256 -c SHA256SUMS
mkdir -p "$HOME/.local/bin"
tar -xzf cmdloom-aarch64-apple-darwin.tar.gz -C "$HOME/.local/bin" cmdloom
export PATH="$HOME/.local/bin:$PATH"
```

For persistent activation, add the PATH setup and `source <(cmdloom init zsh)` to your Zsh startup file. Start a fresh shell after changing key bindings. Other autosuggestion plugins can compete for the same keys or display area.

To upgrade or roll back, replace the executable with a verified build and restart Zsh. Back up the private profile before changing versions. To uninstall, optionally run `cmdloom clear`, remove the startup line, restart Zsh, then run `cargo uninstall cmdloom` for a Cargo install or remove the manually installed binary. Delete only Cmdloom's dedicated profile directories if desired. Cmdloom never edits your shell history file.

## Control and privacy

| Command | Effect |
| --- | --- |
| `cmdloom disable` / `enable` | Hide or restore suggestions independently of recording |
| `cmdloom pause` / `resume` | Stop or resume collecting events, feedback and new cache entries |
| `cmdloom status` | Print config, paths, event count and directory exclusion state |
| `cmdloom clear` | Erase events, feedback, cached metadata and the import marker |
| `cmdloom import "$HISTFILE"` | Explicitly import once from up to 4 MiB of recent history |
| `cmdloom suggest --prefix 'git ' --json` | Return up to three ranked candidates |
| `cmdloom capture -- npm test` | Run this command once and forward its output |

Data defaults to `~/.local/share/cmdloom/history.db` and config to `~/.config/cmdloom/config.json`. XDG overrides are honored. Use only a **dedicated absolute directory** for CMDLOOM_HOME. Cmdloom sets its directories to 0700 and creates data files with mode 0600. The database is unencrypted. Running a control command such as `cmdloom enable` writes the config. Example:

```json
{
  "suggestions_enabled": true,
  "collection_paused": false,
  "retention_days": 30,
  "retention_events": 10000,
  "excluded_dirs": ["~/work/private", "*sensitive*"],
  "excluded_patterns": ["docker login*", "*--credential*"],
  "accept_key": "Right"
}
```

Retention runs on writes. Command patterns without wildcards match substrings. Leading-space commands, common secret formats and environment dumps are skipped. Invalid config stops processing. Imported entries lack reliable directory and session information, so directory exclusions cannot screen their origin. They contribute only to nonempty prefix matches. Skip import if history may contain private material.

Capture is for noninteractive executables. It pipes stdout and stderr separately, retains at most 4 KiB of redacted text and returns the child's status or 128 plus its signal number. Stream ordering, terminal behavior and descendant signal delivery can differ. Ordinary hooks see exit codes only. Redaction and risk checks are heuristic. Avoid capturing secrets. Review commands and project scripts before running them, especially in unfamiliar repositories.

Set CMDLOOM_ACCEPT_KEY and CMDLOOM_LIST_KEY to Zsh bindkey sequences before initialization to override keys. CMDLOOM_DEBOUNCE defaults to 0.08 seconds. The adapter discards results if the prefix, cursor position or directory changes. Feedback links accepted suggestions to matching execution events. A visible suggestion left unaccepted at line finish counts as rejected.

## Development and release

```sh
cargo fmt --check
cargo test --locked
cargo build --release --locked
python3 tests/interactive.py target/release/cmdloom
python3 scripts/replay.py target/release/cmdloom
```

The interactive test uses a private Zsh pseudo-terminal and a sentinel file to verify acceptance without execution. Replay creates temporary repositories, stubs tool availability, and compares top-three results against the three most recent distinct prefix matches. Its 120 synthetic cases repeat ten workflow variants. They measure regression coverage, not general prediction accuracy. Scores are ranking heuristics.

The GitHub Actions workflow targets macOS and Linux on ARM64 and x86-64. A vX.Y.Z tag prepares a draft release containing archives, checksums and a generated Homebrew formula. Before publishing, verify all four builds on clean hosts and test the formula in a custom tap. Copy the generated formula to Formula/cmdloom.rb in the publisher's tap after the assets are accessible. No tap or registry package is assumed to exist. Voice and AI integrations are outside this core release.

## Landing page

The static site lives in `docs/` and needs no build step or deployment workflow. Open `docs/index.html` locally to preview it. The terminal is a scripted demonstration and never executes commands.

For GitHub Pages, select **Settings → Pages → Build and deployment → Source → Deploy from a branch**, then choose `main` and `/docs`. Push to `main` and Pages publishes the folder automatically. The expected project URL is https://pankajkumar1947.github.io/cmdloom/; this also serves `docs/MVP Specification.md` at the same site.
