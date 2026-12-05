[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu organize`: decide the placement of one file and, on request, move it.

# kaseifu organize

Status: **implemented** (`src/main.rs::handle_organize`, `src/operations/organize.rs`).

```bash
kaseifu organize [OPTIONS] <FILE>
```

Observe → normalize → discover → Jev → policy → plan, then either report the
plan (default) or perform the move. Every executed move is journaled and
reversible with `undo`.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `<FILE>` | yes | One regular file. A folder is refused before the repository policy, the API key and the journal are touched. A relative path is accepted; the journal stores the absolute source (see Constraints). |

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--execute` | flag | off | Perform the move. Conflicts with `--dry-run`. |
| `--dry-run` | flag | (the default) | Say so explicitly. Conflicts with `--execute`. |
| `--select` | flag | off | Choose from the discovered candidate folders in a numbered menu. Needs a terminal. Conflicts with `--explain`. |
| `--to <DIR>` | directory | (none) | Move into this directory without asking. Conflicts with `--select` and `--explain`. |
| `--yes` | flag | off | Skip the confirmation prompt for `--select --execute`. Requires `--select`. |
| `--explain` | flag | off | Add the confidence, the margin, the effective thresholds and the resolved destination. |
| `--keywords <KEY>...` | one or more values, repeatable | (none) | Extra decision material for Jev. Conflicts with `--select` and `--to`, which never consult Jev. |
| `--roots <DIR>...` | directories, repeatable | configured scope, else the home directory | Discovery search scope for this run. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

## Modes

| Invocation | What happens |
|---|---|
| `organize FILE` | Dry run: the plan is printed, nothing moves. |
| `organize FILE --execute` | The plan is printed and the move performed through the journaled mover. |
| `organize FILE --select` | The candidate folders are listed with score and evidence count; you pick a number. Jev is not consulted, so no API key is read. |
| `organize FILE --select --execute [--yes]` | The chosen move is performed after a confirmation (`--yes` skips it) and journaled as a human decision (`[MANUAL]`). |
| `organize FILE --to DIR [--execute]` | Non-interactive: the named directory is the destination, no menu and no confirmation. |

`q` or Ctrl+C cancels the menu with nothing changed. Without a terminal,
`--select` fails with guidance. `--select --format json` prints the candidate
list instead of prompting, and it refuses `--execute`: a JSON run lists, it never
selects.

## Examples

```bash
kaseifu organize ~/Desktop/example.pdf
kaseifu organize ~/Desktop/example.pdf --explain
kaseifu organize ~/Desktop/example.pdf --execute
kaseifu organize ~/Desktop/example.pdf --select
kaseifu organize ~/Desktop/example.pdf --to ~/Documents/Receipts --execute
kaseifu organize ~/Desktop/example.pdf --keywords invoice 2026 --execute
```

## Output

JSON (`--format json`) is one object:

| Key | Content |
|---|---|
| `source` | The target path. |
| `mode` | `dry_run` or `execute`. |
| `decision` | Jev's decision: `destination_id`, `confidence`, `margin`, `action`. |
| `policy` | The local verdict. |
| `candidate_path` | The directory the selected candidate resolved to, or `null`. |
| `target_indexed` | `true`, `false`, or `null` when no search ran. |
| `outcome` | `{type, ...}`: `would_move`, `moved` (with `destination`, `operation_id`), `refused`, `unplanable` (`kind`, `reason`), `move_failed` (`error`). |
| `rule` | Additive, when a repository rule decided: `name`, `match_glob`, `destination`, `reason`. |
| `keywords` | Additive, with `--keywords`: `{provided, sent_to_jev}`. |
| `explanation` | Additive, with `--explain` (not added when a rule decided). |

`--select --format json` prints an array of candidate objects instead of this
document. `--to --format json` prints one `organize_to` object: `file`,
`destination`, `destination_path`, `executed`, `operation_id`, and a `checkout`
object when the destination belongs to another working copy of the same
repository.

The text report carries one extra row when Spotlight has no entry for the file
itself: `Index  not indexed yet; candidates may be incomplete`. It is a
disclosure only: the policy, the plan and `--execute` behave the same.

## Exit codes

| Code | When |
|---|---|
| 0 | Every verdict it can report: a planned move, a performed move, REVIEW, LEAVE, an unplanable plan, and a failed move (the failure is in `outcome`). |
| 1 | The command itself failed: a folder target, a missing file, no API key with no terminal, a Jev request error, or a refusal on the `--to` path (collision, missing directory, guarded shape). |
| 2 | Usage error. |

The asymmetry is worth knowing: `--to` refuses a bad destination with exit 1,
while the same collision on the discovered path is reported as
`outcome.type = unplanable` with exit 0. A script that must not treat a refusal
as success should read `outcome`, not only the exit code.

## Constraints

- One regular file. Folders belong to `label` (name it) or `watch` (monitor it).
- A repository rule (`.kaseifu.toml`) is checked before the API key is resolved,
  so a governed repository works with no key and no network. The report names
  the rule, its pattern, the destination and the reason.
- The destination must already exist, must not be a guarded shape (`~/Library`,
  caches, system trees), must not already hold a file of that name, and must not
  be the file's own directory. A move into another working copy of the same
  repository is planned as REVIEW, not performed.
- `--keywords` never reach the Spotlight search; they cannot be combined with
  `--select` or `--to`, which never consult Jev.
- `--select --format json --execute` is refused: the JSON form of the menu is a
  listing, not a selection.
- Every executed move is journaled; there is no flag that performs an
  unjournaled move.
- The journal records both paths absolute, so the move is reversible from any
  working directory. `<FILE>` may be relative (`note.md`, `../notes/a.md`) or
  absolute (`~/Notes/a.md`, which the shell expands): any of them names the same
  file, the journal records it absolute (not canonicalized, so a symbolic link
  is kept), and `undo` restores it from wherever it runs. A row written before
  absolute recording holds the spelling the user typed: `undo` refuses that row
  with the reason instead of guessing a directory (see [undo](undo.md)).
