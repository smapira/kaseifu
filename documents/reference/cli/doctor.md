[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu doctor`: one page answering "can I use kaseifu right now?".

# kaseifu doctor

Status: **implemented** (`src/main.rs::handle_doctor`, `src/doctor.rs`).

```bash
kaseifu doctor [OPTIONS]
```

Reads configuration, resolves the API key and inspects the local install. It
writes nothing except the kaseifu data directory, which it creates when missing
in order to test that it is writable; the journal is only inspected.

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--check-connection` | flag | off | Probe endpoint reachability. Uses the network. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

## Examples

```bash
kaseifu doctor
kaseifu doctor --check-connection --format json
```

## Checks

The first line is the verdict: `Ready: yes`, or
`Ready: no (N check(s) failed: <names>)`. Every `FAIL` row names the next
command to run, so a failure is never a dead end.

| Check | What it reports |
|---|---|
| `Platform` | macOS support. |
| `Configuration` | Whether the user TOML parses. |
| `API Key` | The resolved source: environment (`JEV_API_KEY`), `.env`, macOS Keychain, or a clear failure. |
| `Jev Endpoint` | Whether the endpoint parses as an http(s) URL. |
| `Spotlight` | Whether `mdls` and `mdfind` are available. |
| `Storage` | Whether the data directory is writable. |
| `Journal` | The resolved journal path, the number of recorded operations, and any `pending` rows with the current state of the files they name. |
| `Legacy Journal` | A leftover `./data/kaseifu.db` from an older build, with its recorded operation count. `safe to delete` means the file holds nothing; anything else may be undo history. |
| `Completion` | Whether the installed zsh script is `installed`, `stale` or `missing`, and which directory that refers to. |

## Output

JSON (`--format json`): `ready`, `failing[]`, `checks[]` of
`{name, ok, detail, next}`, `connectivity`, `endpoint`.

## Exit codes

| Code | When |
|---|---|
| 0 | The report was printed, whatever it says. A failing check is a finding, not a command error. |
| 1 | Configuration could not be read at all. |
| 2 | Usage error. |

## Constraints

- Read-only for everything that carries state: the journal is inspected, never
created, modified or migrated, and the legacy journal is reported rather than
removed.
- The only filesystem change is the data directory created to prove it is
  writable.
- No key is printed; only the source is named.
- The network is reached only by `--check-connection`.
