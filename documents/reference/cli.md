[Back to the README](../../README.md) · [Reference index](README.md) — the command line reference: global options, output modes, exit codes, and one page per command.

# Command line reference

Every option below was read from the binary's own `--help` (kaseifu 0.17.0 in
this worktree); nothing here is an option that was planned but not shipped.
Commands are **implemented** unless a page says otherwise.

## Globals

These flags are accepted by every subcommand.

| Flag | Value | Default | Meaning |
|---|---|---|---|
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. See below. |
| `--jev-endpoint <URL>` | URL | (none) | Jev endpoint for this run; highest priority, above environment, `.env` and the user TOML. |
| `--jev-model <ALIAS>` | string | (none) | Jev model alias for this run; same priority. |
| `-h`, `--help` | | | Help for the binary or the subcommand; exits 0. |
| `-V`, `--version` | | | Version; exits 0. |

`kaseifu` with no subcommand prints a short guide, does no work and exits 0.

## Output modes

| Mode | On a terminal | Piped |
|---|---|---|
| `auto` (default) | Rich panel, coloured | The command's plain form: text lines, except `inspect` and `classify`, which print JSON |
| `rich` | Rich panel | Rich panel (colours off when stdout is not a terminal) |
| `json` | JSON | JSON |

Two consequences matter for scripts:

- `--format json` is the only way to get JSON from `organize`, `move`,
  `cluster`, `upload`, `undo`, `doctor`, `config`, `auth`, `setup`, `uninstall`,
  `completions --install`, `skill install`, `skill check`, `policy add` and
  `policy list`; piped `auto` gives their text form. `skill show` prints the
  embedded file itself, so `--format` does not apply to it.
- `inspect`, `classify` and the hidden `discover` print JSON whenever the rich
  view is off, so `kaseifu inspect FILE | jq .` needs no flag.

JSON goes to stdout and diagnostics to stderr, so a pipe into a JSON parser
never sees warning text. One invocation prints one JSON value, with three
exceptions: `watch --format json` prints one object per line for as long as it
runs, `organize --select --format json` prints the candidate list instead of
prompting, and `skill install --scan --format json` prints one document for the
whole walk.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success, and every verdict a read-only command reports: REVIEW, LEAVE, "nothing to undo", "not configured". |
| 1 | The command failed: an error before it could report, a batch that left files behind, a `--to` refusal, a stale `skill` copy. |
| 2 | Usage error from the argument parser: unknown subcommand or flag, missing required argument, conflicting flags. |
| 3 | `skill check` only: no file at the path at all (see [cli/skill.md](cli/skill.md)). |

A REVIEW verdict is not a failure: `organize` and `classify` exit 0 after
reporting one. The per-command pages name the exceptions, where a verdict is
reported in the output but the exit code stays 0.

## Commands

| Command | What it does | Page |
|---|---|---|
| `inspect` | Print the observation report for one file (read-only). | [cli/inspect.md](cli/inspect.md) |
| `classify` | Run the decision pipeline without moving anything. | [cli/classify.md](cli/classify.md) |
| `organize` | Decide where a file belongs, then dry-run or move it. | [cli/organize.md](cli/organize.md) |
| `move` | Move files or folders into a directory you name. No decision. | [cli/move.md](cli/move.md) |
| `cluster` | File one directory's flat files into the folders they belong in. | [cli/cluster.md](cli/cluster.md) |
| `upload` | Send files or folders to Amazon S3, leaving the local copy in place. | [cli/upload.md](cli/upload.md) |
| `undo` | Reverse journaled moves, newest first, or one batch. | [cli/undo.md](cli/undo.md) |
| `watch` | Organize files that appear in watched directories. | [cli/watch.md](cli/watch.md) |
| `label` | Propose and apply a content-based name (alias: `rename`). | [cli/label.md](cli/label.md) |
| `setup` | Interactive first-time configuration. | [cli/setup.md](cli/setup.md) |
| `auth` | Manage the stored API key (`set-key`, `status`, `remove-key`). | [cli/auth.md](cli/auth.md) |
| `config` | Show or change one setting (`show`, `set`). | [cli/config.md](cli/config.md) |
| `doctor` | One-page diagnosis of configuration and environment. | [cli/doctor.md](cli/doctor.md) |
| `uninstall` | Remove what kaseifu installed (dry run by default). | [cli/uninstall.md](cli/uninstall.md) |
| `completions` | Print or install a shell completion script. | [cli/completions.md](cli/completions.md) |
| `skill` | Print, place or check the embedded agent skill file. | [cli/skill.md](cli/skill.md) |
| `policy` | Append a rule to `.kaseifu.toml`, or list its rules. | [cli/policy.md](cli/policy.md) |
| `discover` | Hidden diagnostic: list candidate destinations for one file. | [cli/discover.md](cli/discover.md) |

The hidden `discover` and the alias `rename` are the only commands that do not
appear in `kaseifu --help`; both still parse and run.

## Removed commands

| Spelling | State | What happens now |
|---|---|---|
| `kaseifu scan <dir>` | **removed** (issue #49) | Unknown subcommand: usage on stderr, exit 2, nothing printed on stdout. |

`scan` printed a target banner and, with `--format json`, one document whose
status said the directory scan was not implemented. `watch` is the command that
monitors a directory; `kaseifu skill install --scan DIR` is a different,
implemented flag that stays. Scripts that called `kaseifu scan` must be changed.

## The other binary

`kaseifu-bench` is a separate research binary, not part of the user workflow.
It is built with `cargo build --release --bin kaseifu-bench`, documents itself
with `kaseifu-bench --help` and `<command> --help`, and is described in
[benchmark.md](benchmark.md) and [../benchmark-environment.md](../benchmark-environment.md).
Nothing in `kaseifu` calls it.
