[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu completions`: print a shell completion script, or install the zsh one.

# kaseifu completions

Status: **implemented** (`src/main.rs::handle_completions`, `src/completion/`).

```bash
kaseifu completions <SHELL> [--install [--dir <PATH>]]
```

Without `--install` the script goes to stdout and nothing is written; any shell
the generator supports can be printed that way. `--install` writes the zsh
script into the first writable completion directory.

## Arguments

| Argument | Required | Values |
|---|---|---|
| `<SHELL>` | yes | `bash`, `elvish`, `fish`, `powershell`, `zsh` |

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--install` | flag | off | Write the zsh script into the detected directory. zsh only. |
| `--dir <PATH>` | directory | (none) | Explicit target for `--install`. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode for `--install`. |

## Target detection

Each candidate must already exist and be writable; the first that qualifies wins.

1. `--dir <PATH>`
2. `KASEIFU_COMPLETION_DIR`
3. `/opt/homebrew/share/zsh/site-functions`
4. `/usr/local/share/zsh/site-functions`
5. `~/.zprezto/modules/completion/external/src`
6. `${XDG_DATA_HOME:-~/.local/share}/zsh/site-functions`
7. `~/.zsh/completions`

## Examples

```bash
kaseifu completions zsh
kaseifu completions zsh --install
kaseifu completions zsh --install --dir ~/.zsh/completions
kaseifu completions zsh > /tmp/_kaseifu && zsh -n /tmp/_kaseifu
```

## Output

`--install` in JSON: `shell`, `path`, `status` (`installed` or `unchanged`).
Without `--install` the script itself is the whole output, on stdout.

## Exit codes

| Code | When |
|---|---|
| 0 | The script was printed, or installed / already up to date. |
| 1 | `--install` with a shell other than zsh, or no writable directory was found. |
| 2 | Usage error. |

## Constraints

- Only the zsh script is installed; the others are print-only.
- `--dir` and `KASEIFU_COMPLETION_DIR` are used as given: when they cannot be
  written to, the command fails instead of silently falling back.
- The file is named `_kaseifu`, so `compinit` picks it up and no `.zshrc` change
  is needed.
- Only the zsh script hides the debug-only `discover` command: `clap_complete`
  renders hidden subcommands in every shell it supports, so kaseifu removes them
  from the zsh output after generation.
- After an upgrade, any other command refreshes a stale or missing script on a
  best-effort basis; failures never change that command's exit code or output,
  and `KASEIFU_NO_COMPLETION_UPDATE` (non-empty) turns the refresh off.
