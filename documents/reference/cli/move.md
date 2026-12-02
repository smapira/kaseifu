[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu move`: a plain journaled move, with no decision in it.

# kaseifu move

Status: **implemented** (`src/main.rs::handle_move`, `src/operations/relocate.rs`).

```bash
kaseifu move [OPTIONS] --to <DIR> <PATH>...
```

Moves files **or folders** where you say. Nothing is classified, no API key is
read and no network is used. Dry run by default.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `<PATH>...` | yes, one or more | Each path is a regular file or a folder. |
| `--to <DIR>` | yes | The directory the paths are moved into. |

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--to <DIR>` | directory | (required) | Destination directory. Taken as written: a leading `~` is **not** expanded. |
| `--create-dir` | flag | off | Create the destination, and any missing parent, first. |
| `--execute` | flag | off | Perform the moves. Conflicts with `--dry-run`. |
| `--dry-run` | flag | (the default) | Say so explicitly. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

## Examples

```bash
kaseifu move ~/Desktop/spec --to ~/Documents/archive             # dry run
kaseifu move ~/Desktop/spec --to ~/Documents/archive --execute
kaseifu move ~/Desktop/a.txt ~/Desktop/b.txt --to ~/Documents/Inbox --create-dir --execute
```

## Batch behaviour

- One run is one journal batch: `kaseifu undo --batch <id>` reverses exactly
  those moves, and `kaseifu undo` reverses the newest one.
- Each path is planned and reported on its own. One failure does not roll the
  others back, and the run exits non-zero when any path failed.
- The journal records `kind` (`file` or `dir`).
- An undo that would delete a directory kaseifu created only does so once the
  directory is empty.
- Across volumes the tree is copied, the copy is verified (file count and byte
  total) and only then is the source removed. A failed copy removes the partial
  copy and leaves the source whole; a verified copy is not deleted because the
  removal failed.

## Output

JSON (`--format json`) is one `move` object:

| Key | Content |
|---|---|
| `destination_directory` | The `--to` directory. |
| `executed` | Whether the run moved anything. |
| `create_directories` | Levels that would be created, outermost first. |
| `items[]` | `source`, `destination_path`, `kind`, `operation_id`, `error` per path. |
| `batch_id`, `created_directories` | Additive, after `--execute`. |
| `source`, `destination_path`, `kind`, `operation_id` | Also at the top level when the run has exactly one path, so single-path consumers keep their keys. |

## Exit codes

| Code | When |
|---|---|
| 0 | Every path was planned (dry run) or moved. |
| 1 | Any path failed, including a partial batch (`N of M paths could not be moved`), and any single-path refusal. |
| 2 | Usage error, including a missing `--to` or no paths. |

## Constraints

A refusal names the reason and changes nothing:

| Refused | Reason |
|---|---|
| A symbolic link, socket or device as a source | Only a regular file or a folder can be moved. |
| A source inside a Library tree, a cache or temporary area, a system area, an app bundle | That area is not one kaseifu moves things out of. |
| The destination does not exist | Unless `--create-dir` is passed. |
| A destination that is a file, or a guarded shape | A file is never replaced by a directory. |
| A name already taken at the destination | A collision is never overwritten. |
| A folder into its own subtree, or a path already in the destination | The move is meaningless or destructive. |
| Two paths of one run that would both land on the same file name | The second is refused as a collision instead of failing halfway through. |

`--create-dir` checks every level it would create, not only the leaf: a cache
tree or `~/Library/**` is refused rather than created.

Only `cluster` expands a leading `~`; `move --to` and `organize --to` take the
path as written, because expanding it there would change what an existing
script's argument means.
