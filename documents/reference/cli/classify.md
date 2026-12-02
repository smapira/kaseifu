[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu classify`: the full decision for one file, without moving anything.

# kaseifu classify

Status: **implemented** (`src/main.rs::handle_classify`, `src/classifier/pipeline.rs`).

```bash
kaseifu classify [OPTIONS] <FILE>
```

Observe → normalize → discover → Jev → policy, then print the verdict. It never
moves the file and never writes to the journal.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `<FILE>` | yes | One regular file. A folder is refused. |

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--all` | flag | off | Show every ranked candidate (default: top 5). |
| `--verbose` | flag | off | Full paths and the evidence breakdown behind each candidate. |
| `--explain` | flag | off | Show confidence, margin and the effective thresholds, and name the destination the selection resolved to. |
| `--keywords <KEY>...` | one or more values, repeatable | (none) | Extra words added to the decision material sent to Jev. Never part of the Spotlight search, so the candidate list does not change. |
| `--roots <DIR>...` | directories, repeatable | configured scope, else the home directory | Discovery search scope for this run. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. Piped `auto` already prints the JSON decision. |

`--keywords` values are trimmed and must not be empty; an empty value is a
usage error.

## Examples

```bash
kaseifu classify ~/Desktop/example.pdf
kaseifu classify ~/Desktop/example.pdf --explain --all
KASEIFU_DEBUG=1 kaseifu classify ~/Desktop/example.pdf   # term source and counts on stderr
```

## Output

JSON is the decision object:

| Key | Content |
|---|---|
| `destination_id` | The candidate ID Jev chose, or `null`. |
| `confidence` | Highest valid probability returned, or 0.0. |
| `margin` | Top probability minus the second, or 0.0 when fewer than two exist. |
| `action` | The decision action; `none` when no destination was selected, otherwise the action name with the candidate ID. |
| `keywords` | Additive, only with `--keywords`: `{provided, sent_to_jev}`. `sent_to_jev` is empty when Jev was not consulted. |
| `explanation` | Additive, only with `--explain`: thresholds, the gap to a move, and the resolved destination. |

Rich output separates Jev's selection from the local policy verdict, because a
selection is not a move permission.

## Exit codes

| Code | When |
|---|---|
| 0 | Every verdict: AUTO, REVIEW, LEAVE, no candidates. |
| 1 | A folder was given, the file is missing, no key is configured and stdin is not a terminal, or the Jev request failed. |
| 2 | Usage error. |

## Constraints

- One regular file. A folder is refused before the API key, the journal or the
  network is touched; `kaseifu label <folder>` is the command that names folders.
- The API key is resolved before any work: a terminal prompts for it, a script
  fails fast and is told which commands need no key (`inspect`, `doctor`).
- No journal write, no move, no `--execute` flag exists.
- A repository rule (`.kaseifu.toml`) does not decide a `classify` run: it stays
  a classifier view, so it still needs Jev. `organize` is the command a rule
  governs.
