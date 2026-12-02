[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu setup`: the interactive first-time configuration.

# kaseifu setup

Status: **implemented** (`src/main.rs::handle_setup`).

```bash
kaseifu setup [OPTIONS]
```

Asks for the endpoint, the model and the API key, writes the general settings and
stores the key where `KASEIFU_KEY_SOURCE` keeps keys. Interactive: run it in a
terminal.

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--check-connection` | flag | off | Probe endpoint reachability after saving. Uses the network. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

## Examples

```bash
kaseifu setup
kaseifu setup --check-connection
```

## Where things are stored

| Item | Location |
|---|---|
| Endpoint, model, thresholds, discovery scope, language | `<home>/Library/Application Support/kaseifu/config.toml` |
| API key, `auto` and `keychain` modes | macOS Keychain, service `com.routeflags.kaseifu.jev` |
| API key, `env` mode | the project-local `.env`, created with mode 0600 when missing |

The key is never written to TOML, to shell history or to output. In `env` mode
the Keychain step is skipped and the summary points at `.env` instead.

## Exit codes

| Code | When |
|---|---|
| 0 | The settings were written and the closing diagnosis ran. |
| 1 | A value was rejected, a write failed, or the key could not be stored. |
| 2 | Usage error. |

## Constraints

- The API key is never a command line argument: it is read with hidden input.
- An empty entry stores nothing.
- `--check-connection` is the only part that touches the network; without it,
  `setup` writes configuration and evaluates it locally.
- The closing report is the same diagnosis `kaseifu doctor` prints, so a
  half-configured machine is named before the command exits.
