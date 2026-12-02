[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu config`: show the effective settings or change one.

# kaseifu config

Status: **implemented** (`src/main.rs::handle_config`, `src/config/loader.rs`).

```bash
kaseifu config show
kaseifu config set <KEY> <VALUE>
```

The file it writes is `<home>/Library/Application Support/kaseifu/config.toml`.
Secrets are never part of it: the API key belongs to `kaseifu auth` /`.env`.

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

## Settable keys

| Key | Type | Default | Notes |
|---|---|---|---|
| `jev.endpoint` | URL | `https://api.typesafe.ai/v1/systemone` | Base URL or full `/v1/systemone` URL. |
| `jev.model` | alias | `jev-latest` | |
| `classifier.thresholds.auto_move_confidence` | number | `0.85` | Minimum confidence for an automatic move. |
| `classifier.thresholds.auto_move_margin` | number | `0.40` | Minimum margin over the second candidate. |
| `classifier.thresholds.review_confidence` | number | `0.60` | Below this the file stays where it is. |
| `operations.dry_run` | bool | `true` | **Inactive**: accepted so existing files keep loading; moves are controlled by `--execute`. |
| `operations.enable_undo` | bool | `true` | **Inactive**: every executed move is journaled regardless. |
| `metadata.image.enabled` | bool | `true` | Master switch for image capture metadata. |
| `metadata.image.spotlight` | bool | `true` | Read capture metadata from Spotlight first. |
| `metadata.image.exif_fallback` | bool | `true` | Read EXIF from the file when Spotlight has gaps. |
| `metadata.privacy.send_capture_time_to_jev` | bool | `true` | Send the capture time to Jev. |
| `metadata.privacy.send_gps_to_jev` | bool | `false` | Send GPS coordinates to Jev. Off by default. |
| `metadata.weather.enabled` | bool | `false` | Reserved; stays disabled. |
| `discovery.roots` | absolute path, or a comma-separated list | empty | Persistent Discovery scope (for example `/Volumes/Archive`). An empty value clears it. |
| `language` | BCP 47 tag | `en` | Response language for `label` titles. |

`config set` replaces the value rather than merging into it. `discovery.roots`
requires absolute paths; a directory that does not exist is not an error (an
external volume is often not mounted). `config show` marks the two
`operations.*` keys as inactive (`inactive_settings` in JSON) and prints
`(none configured; Discovery searches the home directory)` for an empty roots
list.

## Examples

```bash
kaseifu config show
kaseifu config set jev.model jev-latest
kaseifu config set language ja
kaseifu config set discovery.roots "/Volumes/Archive,/Volumes/Shared"
kaseifu config set discovery.roots ""        # back to the home directory
```

## Output

`config show` in JSON: `jev{endpoint, model}`, `classifier.thresholds{...}`,
`operations{dry_run, enable_undo}`, `inactive_settings[]`, `language`,
`discovery{roots[]}`, `metadata{image, privacy, weather}`,
`api_key_configured`. The key's value never appears.

`config set` prints `{"updated": "<key>"}`.

## Exit codes

| Code | When |
|---|---|
| 0 | Settings shown or written. |
| 1 | Unknown key, rejected value (a relative root, an unknown mode, a malformed tag), or a write failure. |
| 2 | Usage error. |

## Constraints

- Unknown keys are rejected rather than stored.
- The API key cannot be set this way.
- The precedence is CLI flag, then environment, then this file plus the
  Keychain, then the application defaults; `classify`, `organize` and `watch`
  report the result, `config show` prints it.
