[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu watch`: run the organize flow on files that appear in watched directories.

# kaseifu watch

Status: **implemented** (`src/main.rs::handle_watch`, `src/watch/`).

```bash
kaseifu watch [OPTIONS] --path <PATHS>
```

FSEvents delivers a file path; the file's current state is then read from the
filesystem and the same pipeline as `organize` runs. Event metadata never becomes
a decision. Dry run by default.

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--path <PATHS>` | directory, repeatable | (required, no default) | Directories to monitor. Each must be a directory. |
| `--execute` | flag | off | Move files. Conflicts with `--dry-run`. |
| `--dry-run` | flag | (the default) | Say so explicitly. |
| `--roots <DIR>...` | directories, repeatable | `[discovery] roots`, else the home directory | Where the candidate **search** looks for this run. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. `json` switches the whole run to JSON Lines. |

## Two different directories

`--path` is what is monitored; the discovery scope is what is searched. They are
resolved separately, and the first two lines of a run state both:

```text
watch /Users/me/Downloads start (dry run (no files moved))
search: /Users/me
```

With `--execute` the parenthesised part reads `execute mode`.

Precedence for the search scope: `--roots` on the command line, then
`[discovery] roots` in the configuration, then the home directory. A watched run
therefore keeps searching a named directory without repeating the flag, and an
external volume is searched only when it is named. `--path` does not change the
scope.

## Examples

```bash
kaseifu watch --path ~/Downloads --path ~/Desktop
kaseifu watch --path ~/Downloads --execute
kaseifu watch --path ~/Downloads --roots /Volumes/Archive --execute
kaseifu watch --path ~/Downloads --format json | jq -c .
```

## Event handling

| Step | Rule |
|---|---|
| Filter | Directories, missing paths, temporary files and kaseifu's own data (the journal) are dropped. |
| Debounce | Events for one path are coalesced within 500 ms. |
| Dedupe | A path already being processed is not processed again. |
| Stability | A file must be unchanged for 1 s before it is processed. |
| Self-suppression | Events caused by kaseifu's own move or undo are ignored for 10 s. |

Timing values are operational, not policy: they do not change the confidence
thresholds. A suppressed event is printed (or emitted as JSON) with its reason
(`directory`, `missing`, `temporary`, `managed data`, `already processing`,
`self-generated`).

## Output

Text mode prints `watch <paths> start (...)` then `search: <scope>`, then
`ignored <path> (<reason>)` or `detected <path>` per event, and one outcome
block per processed file (`moved`, `would move`, `review`, `no move`, `error`).

`--format json` prints JSON Lines for as long as the run lasts: one
`{"watch": {...}}` object per line. The first line is the start banner, whose
inner object has `event` (`start`), `roots`, `search_scope` and `mode`. Every
later line has `event` (`ignored`, `detected`, `moved`, ...), `path`, and
`detail` when there is one (the suppression reason, the destination, the
operation id). There is no wrapping array, because the stream never ends by
itself.

## Exit codes

| Code | When |
|---|---|
| 0 | The loop ended without an error (it normally does not end). |
| 1 | A `--path` is not a directory, no API key is configured and stdin is not a terminal, the journal cannot be opened, or FSEvents could not start. |
| 2 | Usage error, including a missing `--path`. |

## Constraints

- The API key is resolved **before** watching starts and never during the run;
  on a terminal it is asked for once, then stored where `KASEIFU_KEY_SOURCE`
  keeps keys. A run without a terminal fails fast instead of prompting.
- Only `--execute` moves anything. Without it the run reports `would move` for
  every file it would have moved.
- A REVIEW verdict is reported per file and moves nothing; it is not an error.
- `watch` never processes its own journal and never re-processes a file it is
  currently moving.
