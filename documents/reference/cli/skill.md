[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu skill`: place or check the agent skill file this binary carries.

# kaseifu skill

Status: **implemented** (`src/main.rs::handle_skill`, `src/skill/`).

```bash
kaseifu skill show
kaseifu skill install (--to <DIR> | --scan <DIR>) [--write [--force]]
kaseifu skill check --path <FILE>
```

The skill is one file an agent in another repository reads to call kaseifu. It is
embedded in the binary, so `show` prints it and `install` / `check` place or
compare a copy.

## Show

`kaseifu skill show` prints the embedded file to stdout, byte for byte: it is
the same file `install --write` places. It reads no repository copy, so an
edited or stale one cannot change the answer, and it writes nothing. The file
itself is the output, so `--format` does not apply.

The top-level `kaseifu --help`, `kaseifu -h` and `kaseifu help` name this
command, so the skill is reachable without a repository copy.

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--to <DIR>` | directory | (one of `--to`/`--scan` required) | The repository to place the skill in. |
| `--scan <DIR>` | directory | (one of `--to`/`--scan` required) | Every repository at or below `DIR` that already holds a copy. |
| `--write` | flag | off | Write the file. Without it the command previews and writes nothing. |
| `--force` | flag | off | Replace a copy that differs from the embedded skill. Requires `--write`. |
| `--path <FILE>` | file | (required by `check`) | The copy to compare. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode for `install` and `check`. `show` prints the file verbatim. |

## Examples

```bash
kaseifu skill show                                            # print the embedded file
kaseifu skill install --to .                                  # preview
kaseifu skill install --to . --write                          # place .github/skills/kaseifu/SKILL.md
kaseifu skill install --to . --write --force                  # replace an edited copy
kaseifu skill check --path .github/skills/kaseifu/SKILL.md
kaseifu skill install --scan ~/Code --write
```

`kaseifu skill show > SKILL.md` writes the same bytes as `skill install --to .
--write`, without touching a repository.

## Output

`skill show` prints the embedded Markdown file itself; it is not a report.

`skill install` in JSON: `skill{action, target, status, detail, embedded_sha256}`.
`status` is `preview`, `installed`, `up_to_date` or `refused`.

`skill check` in JSON: `skill{action, target, status, detail, embedded_sha256, file_sha256}`;
`status` is `match` or `stale`.

## Exit codes

| Code | When |
|---|---|
| 0 | The file was shown, the copy matches, was placed, was already current, or the run previewed. |
| 1 | A copy differs and `--force` was not given, a write failed, or a `--scan` left at least one repository refused or unreadable. |
| 3 | `skill check` only: there is no file at that path. |
| 2 | Usage error, including both `--to` and `--scan` or neither. |

The three-way code is the point of `check`: a CI step can tell "this repository
never had a copy" (3) from "this copy must be refreshed" (1) without reading the
text.

```yaml
- run: kaseifu skill check --path .github/skills/kaseifu/SKILL.md
```

## Constraints

- Nothing is written without `--write`, and a copy that already matches is left
alone whatever the flags say.
- `show` writes nothing at all and never reads a repository copy; the bytes are
the embedded skill, which is also what `install --write` places.
- `--scan` walks the directory lexically, skips `.git`, never follows a symbolic
  link, stops six directories below the scanned one, and only touches
  repositories that already hold a copy. A new repository is `--to`.
- The canonical file is `src/skill/kaseifu/SKILL.md` (embedded with
  `include_str!`); the repository's own copy at
  `.github/skills/kaseifu/SKILL.md` is kept byte-identical by a test. Refresh a
  copy with the binary instead of editing it by hand.
