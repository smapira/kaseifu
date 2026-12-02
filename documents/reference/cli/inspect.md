[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu inspect`: the read-only observation report behind classification.

# kaseifu inspect

Status: **implemented** (`src/main.rs::handle_inspect`, `src/context/builder.rs`).

```bash
kaseifu inspect [OPTIONS] <PATH>
```

Observes one path and prints what Phase 1 collected. Nothing is classified,
nothing is moved, no key is read, no network is used and the journal is not
opened.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `<PATH>` | yes | The file to observe. It must exist and be readable. |

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--all` | flag | off | Show every directory entry and every evidence row (default: up to 5). |
| `--verbose` | flag | off | Full paths, the report schema version and raw metadata values. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode (see [../cli.md](../cli.md)). |

## Examples

```bash
kaseifu inspect ~/Desktop/example.pdf          # panel on a terminal
kaseifu inspect ~/Desktop/example.pdf | jq .   # JSON, because stdout is a pipe
```

## Output

The rich panel has five sections: `FILE` (name, type, size, modified, location),
`SEMANTIC SIGNALS` (`M:`/`K:`/`F:`/`X:`/`FB:` prefixed signals from metadata and
xattr), `CAPTURE METADATA` (date, camera, resolution, source), `LOCATION`
(latitude, longitude, altitude) and `DIRECTORY CONTEXT` (current and parent
directory, nearby entries).

JSON (also what piped `auto` prints) is the `FileContext` document defined by
`schemas/file-context-v1.json`:

| Key | Content |
|---|---|
| `schema_version` | `file-context-v1` |
| `target` | `path`, `filename`, `extension`, `size_bytes`, `modified_at` |
| `directory_context` | `current`, `parent`, `entries[]` of `{name, kind}`, where `kind` is `file`, `directory`, `symlink` or `other` |
| `evidence[]` | `source`, `key`, `value`, `attribute` |

An evidence `source` is one of `Fs`, `Dir`, `Xattr`, `SpotlightMeta`,
`SpotlightSearch`, `Content` or `Derived`; `../architecture.md` describes the same
seven sources.

The target's full path is in this report: it is local output, not a payload.

## Exit codes

| Code | When |
|---|---|
| 0 | The report was printed. |
| 1 | The path cannot be observed (missing, unreadable). |
| 2 | Usage error. |

## Constraints

- Read-only in the strict sense: no journal row, no key, no network, no move.
- No classification: Jev is never consulted, so a missing API key changes
  nothing here.
- A directory is accepted as a path; `inspect` reports it like any observation.
  Only `classify`, `organize` and `move` have rules about which target they take.
