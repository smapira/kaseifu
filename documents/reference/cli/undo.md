[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu undo`: reverse journaled moves from the journal alone.

# kaseifu undo

Status: **implemented** (`src/main.rs::handle_undo`, `src/operations/undo.rs`).

```bash
kaseifu undo [OPTIONS]
```

Reverses the most recent successful, not-yet-undone journal row. The reverse path
comes from the journal; collision rules are the same as a move, so an occupied
original location stops the undo instead of overwriting anything.

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--last <N>` | integer | `1` | Reverse up to N moves, newest first, stopping at the first refusal. |
| `--batch <ID>` | string | (none) | Reverse exactly the moves of one batch, newest first, leaving later single moves alone. Conflicts with `--last`. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

`--last N` counts the newest rows whatever they belong to: an `organize` move, a
`move` batch item, a `label` rename or a `cluster` file move. An unknown batch id
reads as "nothing to undo", exactly like an empty journal.

## Examples

```bash
kaseifu undo
kaseifu undo --last 3
kaseifu undo --batch batch-1234-5678
```

## Output

JSON (`--format json`) is one object:

| Key | Content |
|---|---|
| `restored[]` | `to`, `undone_move_id`, `operation_id`, `removed_directories` per restored move. |
| `failures[]` | `{error}` per step that could not be reversed. |
| `status` | `restored`, `partial`, `failed` or `empty`. |
| `pending_warning` | Whether the journal holds pending rows (also printed first in text output). |

## Exit codes

| Code | When |
|---|---|
| 0 | Everything this command can report: restored, refused for a collision, nothing left to undo, or no journal yet. |
| 1 | The journal file could not be opened. |
| 2 | Usage error. |

A refused undo therefore exits 0. The refusal names the recorded path that could
not be found; read `status` and `failures` when a caller must tell a restore from
a refusal.

## Constraints

- Journal only. `undo` never guesses where a file went: when a recorded path is
  missing and no journal row explains it (a rename by another tool, or an
  interrupted operation), the undo refuses with that path and changes nothing.
- A folder rename and any row recorded under its old name resolve because the
  newest operation is reversed first. Journal rows are never rewritten.
- Recorded paths are absolute, so a restore lands where the move took the file,
  from whatever directory `undo` runs in.
- A row written before absolute recording (issue #59) holds the spelling the
  user typed, so `undo` cannot tell which directory the move ran in. Such a row
  is refused with the recorded value, the journal's other end and what to run
  next; it is never resolved against the current working directory, which could
  restore the file into an unrelated folder or - when the recorded destination
  is the relative one - pick up an unrelated file. `--last` and `--batch` stop
  at that refusal, like any other.
- That refusal does not clear the row: it stays the newest undoable-looking move
  and stops `undo` again. Following the advice is what puts the file back; a
  manual `kaseifu move` is itself journaled, so it is what the next `kaseifu
  undo` reverses, while a plain `mv` leaves the journal as it is.
- `pending` rows are reported, never repaired, deleted or undone automatically:
  the journal cannot tell an interrupted move from one still in flight.
- The journal lives at `<home>/Library/Application Support/kaseifu/kaseifu.db`,
  independent of the working directory; `kaseifu doctor` prints the resolved
  path. The legacy working-directory journal (`./data/kaseifu.db`) is never
  migrated; `doctor` reports it while it exists.
