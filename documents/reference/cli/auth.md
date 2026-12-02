[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu auth`: manage the stored API key without ever printing it.

# kaseifu auth

Status: **implemented** (`src/main.rs::handle_auth`, `src/auth/`).

```bash
kaseifu auth <set-key|status|remove-key> [OPTIONS]
```

| Subcommand | What it does |
|---|---|
| `set-key` | Read the key with hidden input and store it in the macOS Keychain (asks before replacing an existing one). |
| `status` | Report whether a key is stored, where it resolved from, and the effective `KASEIFU_KEY_SOURCE`. Never the key. |
| `remove-key [--yes]` | Delete the stored key after a confirmation (`--yes` skips it). |

Where a key can come from, per `KASEIFU_KEY_SOURCE`:

| Mode | The key comes from | Notes |
|---|---|---|
| `auto` | `JEV_API_KEY` (environment or `.env`) first, then the macOS Keychain | Default for release builds |
| `env` | `JEV_API_KEY` (environment or `.env`) only | Default for debug builds; the Keychain is never read or written |
| `keychain` | the macOS Keychain only | `JEV_API_KEY` is ignored |

The variable is read from the process environment first, then from the
project-local `.env`; an unknown value is an error.

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--yes` | flag | off | `remove-key` only: delete without asking. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

The stored entry is service `com.routeflags.kaseifu.jev`, account `default`.

## Examples

```bash
kaseifu auth set-key
kaseifu auth status
kaseifu auth remove-key --yes
KASEIFU_KEY_SOURCE=env kaseifu auth status   # reports the env mode, touches no Keychain entry
```

## Output

`auth status` in JSON:

| Key | Content |
|---|---|
| `provider` | `jev`. |
| `api_key_configured` | Boolean. |
| `storage` | `Environment`, `macOS Keychain`, `-`, or the reason it is unavailable. |
| `api_key_source` | The origin that resolved the key (`env`, `.env`, `keychain`, ...). |
| `key_source_mode` | The effective mode: `auto`, `env` or `keychain`. |
| `key_source_default` | Whether the mode is the build's default rather than an explicit setting. |
| `endpoint` | The endpoint that would be used. |

`set-key` and `remove-key` print small objects instead: `{stored}`,
`{stored, unchanged}` or `{stored, reason: "env-mode"}` for the first;
`{removed}`, `{removed, reason}` for the second.

## Exit codes

| Code | When |
|---|---|
| 0 | The subcommand's answer, including "not configured", "unchanged" and "env mode". |
| 1 | The Keychain refused an operation, or an empty key was entered. |
| 2 | Usage error. |

## Constraints

- The key is never a CLI argument and is never printed, logged or put into JSON.
- In `env` mode the Keychain is **not consulted at all**: `set-key` and
  `remove-key` explain that development uses `JEV_API_KEY` in `.env` or the
  environment, and change nothing. That is what keeps an `env`-mode run free of
  approval dialogs.
- Debug builds default to `env`, release builds to `auto`; the mode is also read
  from `KASEIFU_KEY_SOURCE` in the environment, then from `.env`.
