[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu discover`: the hidden diagnostic view of one internal step.

# kaseifu discover

Status: **implemented** (`src/main.rs::handle_discover`), **hidden** from
`kaseifu --help` (`#[command(hide = true)]`). It stays a diagnostic: `classify`
runs the same search internally.

```bash
kaseifu discover [OPTIONS] <FILE>
```

Prints the candidate directories Discovery produced for one file: the same set,
standard-folder prior included, that the pipeline ranks and sends to Jev.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `<FILE>` | yes | The file to search for. It must exist. |

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--all` | flag | off | Show every candidate (default: the top 5). |
| `--verbose` | flag | off | Show the per-file breakdown behind each directory score. |
| `--roots <DIR>...` | directories, repeatable | the home directory | Search scope for this run. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. Piped `auto` already prints JSON. |

`discover` has no configured default: unlike `organize`, `classify` and `watch`
it does not read `[discovery] roots`. Pass `--roots` when you need one.

## Examples

```bash
kaseifu discover ~/Desktop/example.pdf
KASEIFU_DEBUG=1 kaseifu discover ~/Desktop/example.pdf   # query-term source and counts on stderr
kaseifu discover ~/Desktop/example.pdf --roots /Volumes/Archive --all
```

## Output

JSON (also what piped `auto` prints) is an array of candidate objects, in ranked
order: `id` (`D1`, `D2`, ...), `path`, `score`, `evidence_count`, `reasons[]`,
`origin` (`spotlight` or `prior`).

`KASEIFU_DEBUG=1` writes the term source, the term count, the hit count, the
candidate count before and after the cap, and each candidate's score to stderr.
It never prints a term that came from a document body.

## Exit codes

| Code | When |
|---|---|
| 0 | The list was printed, empty or not. |
| 1 | The file is missing, or `mdfind` could not be executed. |
| 2 | Usage error. |

## Constraints

- Read-only: no classification, no key, no journal, no move.
- Hidden from `--help` and from the completion scripts; it is not part of the
  user workflow and may change without notice.
