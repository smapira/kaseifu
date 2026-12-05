# Configuration

Everything kaseifu reads from the environment or from files, in the order it
resolves them.

[Back to the README](../../README.md) · [Guides](README.md) · [Installation](installation.md) · [Troubleshooting](troubleshooting.md)

## API key sources

The key is resolved from exactly one place per invocation, chosen by
`KASEIFU_KEY_SOURCE`:

| `KASEIFU_KEY_SOURCE` | Key comes from | When it applies |
|---|---|---|
| `auto` | `JEV_API_KEY` (environment or `.env`) first, then the macOS Keychain | default for release builds |
| `env` | `JEV_API_KEY` (environment or `.env`) only | default for debug builds; the Keychain is never read or written |
| `keychain` | the macOS Keychain only; `JEV_API_KEY` is ignored | for checking the stored entry |

The variable itself is read from the process environment first, then from the
project-local `.env`; an unknown value is rejected with an error.

Commands that call Jev (`classify`, `organize`, `watch`) resolve the key first.
When nothing is configured and stdin is a terminal, they prompt with hidden
input and store the key where the mode keeps keys: the Keychain for
`auto`/`keychain`, the `.env` for `env` (created with mode 0600 when missing; an
existing `JEV_API_KEY=` line is replaced and every other line kept). Without a
terminal the command fails with "no API key configured" and names the commands
that need none (`inspect`, `doctor`) plus `kaseifu setup`. The key is never
printed, logged or put into JSON, and an empty or interrupted entry stores
nothing.

In `env` mode `setup`, `auth set-key` and `auth remove-key` never touch the
Keychain; register a keychain entry with the release build, or with
`KASEIFU_KEY_SOURCE=auto kaseifu setup`.

```bash
kaseifu auth set-key      # read the key interactively and store it
kaseifu auth status       # where the key resolved; never the key itself
kaseifu auth remove-key   # delete the stored key (asks first)
```

`auth status` reports `Source: env` / `.env` / `keychain` / `not configured`
and the effective mode; `doctor` shows the same source as its `API Key` check.

## Settings file

User settings live in `~/Library/Application Support/kaseifu/config.toml`.
`setup` writes the endpoint, the model and the language there, and `config`
reads and writes the file:

```bash
kaseifu config show
kaseifu config set jev.model jev-latest
kaseifu config set jev.endpoint <url>
kaseifu config set language ja
kaseifu config set discovery.roots /Volumes/Archive
kaseifu config set discovery.roots "/Volumes/Archive,/Users/shared"
kaseifu config set discovery.roots ""        # back to the home directory
```

The API key cannot be set this way. An unknown key is rejected rather than
stored.

| Setting | Default | Effect |
|---|---|---|
| `jev.endpoint` | `https://api.typesafe.ai/v1/systemone` | Jev API endpoint (base or full URL) |
| `jev.model` | `jev-latest` | model alias sent to the API |
| `classifier.thresholds.auto_move_confidence` | 0.85 | minimum confidence for an automatic move |
| `classifier.thresholds.auto_move_margin` | 0.40 | minimum margin over the second candidate |
| `classifier.thresholds.review_confidence` | 0.60 | below this the file is left in place |
| `operations.dry_run` | `true` | **inactive**; moves are controlled by `--execute` |
| `operations.enable_undo` | `true` | **inactive**; every executed move is journaled |
| `metadata.image.*`, `metadata.privacy.*` | see `config show` | image metadata collection and what may be sent to Jev |
| `discovery.roots` | unset (home) | persistent Discovery scope |

The two `operations.*` keys are accepted so existing files keep loading and have
no effect; `config show` marks them `inactive` (`inactive_settings` in
`--format json`). The rename language defaults to `en`.

## Discovery scope

The scope decides where the search looks, not what `watch` monitors.
Precedence, highest first:

1. `--roots DIR` on the command line (that run only)
2. `[discovery] roots` in `config.toml`
3. your home directory (the default)

The value is one absolute directory or a comma-separated list; an empty value
clears it, and a directory that does not exist is not an error (an external
volume is often unmounted). Another volume is never searched unless it is named
here or on the command line.

```toml
[discovery]
roots = ["/Volumes/Archive", "/Users/shared"]
```

What the query does with those roots, and how terms are chosen, is in
[Discovery](../reference/discovery.md).

## Repository policy

A `.kaseifu.toml` committed next to a repository's files decides placements
before Discovery and before any model call. It is opt-in, needs no API key, and
kaseifu never rewrites it: `kaseifu policy add --write` appends one rule and
leaves every byte already in the file alone, and a run without `--write` writes
nothing. Rules, captures, and the text condition are in
[Usage](usage.md#repository-policy) and
[Safety](../reference/safety.md#repository-policy-as-an-opt-in-shortcut).

## Files kaseifu owns

| File | Path |
|---|---|
| Settings | `~/Library/Application Support/kaseifu/config.toml` |
| Journal (undo history, label presets, default naming rule) | `~/Library/Application Support/kaseifu/kaseifu.db` |
| Key | macOS Keychain, service `com.routeflags.kaseifu.jev`, account `default` |
| Completion script | the first writable completion directory (`completions --help` lists them) |

`doctor` prints the resolved journal path. [Installation](installation.md#uninstall)
says which command removes each of them.

## Developer environment

`.env` files, local builds, mocks and the full resolution order for developers
are in [Development](../reference/development.md).
