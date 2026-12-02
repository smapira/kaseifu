[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu uninstall`: remove what kaseifu installed, nothing else.

# kaseifu uninstall

Status: **implemented** (`src/main.rs::handle_uninstall`, `src/uninstall.rs`).

```bash
kaseifu uninstall [OPTIONS]
```

Dry run by default: it lists every target with its size and deletes nothing.

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--execute` | flag | off | Delete the listed targets. |
| `--purge` | flag | off | Also delete the user configuration and the journal. |
| `--remove-key` | flag | off | Also delete the API key from the macOS Keychain. |
| `--yes` | flag | off | Skip the Keychain confirmation (used with `--remove-key` or `--purge`). |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

## Examples

```bash
kaseifu uninstall
kaseifu uninstall --execute
kaseifu uninstall --purge --execute
kaseifu uninstall --remove-key --yes
```

## What is in scope

| Target | Deleted by |
|---|---|
| The installed zsh completion script | `--execute` |
| The user configuration file | `--execute --purge` |
| The journal (and with it the undo history) | `--execute --purge` |
| The API key in the macOS Keychain | `--remove-key`, or `--purge`, after confirmation |
| A legacy `./data/kaseifu.db` in the current directory | `--execute --purge`, and only when it can be read as a journal |

Journal files in other directories are never touched, and files kaseifu moved
are out of scope: restore them with `kaseifu undo` first. The `kaseifu` command
itself stays installed; `cargo uninstall kaseifu` removes it and also stops the
completion script from being regenerated.

## Output

JSON (`--format json`): `mode` (`dry_run` / `execute`), `purge`, `remove_key`,
`key_source_mode`, `key_source_default`, `targets[]`, and
`totals{remove_count, remove_bytes}`.

## Exit codes

| Code | When |
|---|---|
| 0 | The plan was printed, or the deletions were attempted (a failed target is shown in the report). |
| 1 | The plan could not be built, or a non-terminal run asked for the Keychain confirmation without `--yes`; nothing is removed in that case. |
| 2 | Usage error. |

## Constraints

- Purging the journal deletes the undo history with it, and the command says so
before anything happens.
- In `env` mode the Keychain is never read or deleted.
- A non-terminal `--execute --remove-key` (or `--purge`) without `--yes` fails
before the first deletion and says how to proceed.
