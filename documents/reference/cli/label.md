[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu label`: propose a content-based name and, on request, rename.

# kaseifu label

Status: **implemented** (`src/main.rs::handle_rename`, `src/rename/`).

```bash
kaseifu label [OPTIONS] [TARGET]
```

The canonical name is `label` (it also names folders). `rename` is a hidden
transitional alias: it parses and runs, and does not appear in `kaseifu --help`.
With no `TARGET` and no management flag, the command prints its usage and exits 0.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `[TARGET]` | no | A document, an image, a video or a folder. |

Accepted targets: documents `.txt`, `.md`, `.pdf`, `.html`; images `.jpg`,
`.jpeg`, `.png`, `.heic`, `.heif`, `.tif`, `.tiff`, `.webp`; videos `.mp4`,
`.mov`, `.m4v`, `.3gp`, `.3g2`; any folder kaseifu is allowed to rename. Any
other type is refused with the reason (exit 1).

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--execute` | flag | off | Perform the rename. Conflicts with `--dry-run`. |
| `--dry-run` | flag | (the default) | Say so explicitly. |
| `--recursive` | flag | off | Rename what is inside the folder instead of the folder. |
| `--yes` | flag | off | Skip the batch confirmation. Requires `--recursive`. |
| `--pattern <PATTERN>` | `P01`-`P12` or a slug | stored default (`P02`) | Naming rule. |
| `--template <TEMPLATE>` | string | (none) | Custom template with `{variables}`; overrides `--pattern`. |
| `--preset <NAME>` | string | (none) | A stored preset. |
| `--prefix <TEXT>`, `--suffix <TEXT>` | string | (none) | Values for `{prefix}` / `{suffix}`. |
| `--project <TEXT>` | string | model value | Value for `{project}`. |
| `--seq <N>` | integer | (none) | Value for `{seq}`. |
| `--date-format <FORMAT>` | see below | `YYYY-MM-DD` | How `{date}` is rendered. An unknown format is an error. |
| `--patterns` | flag | off | List builtin patterns and stored presets. |
| `--list-presets` | flag | off | List stored presets only. |
| `--save-preset <NAME>` | string | (none) | Save the given rule as a preset. |
| `--delete-preset <NAME>` | string | (none) | Delete a stored preset. |
| `--show-default` | flag | off | Show the stored default rule. |
| `--set-default <RULE>` | string | (none) | Set the default rule (pattern id, slug, preset name or `preset:NAME`). |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

A management flag (`--patterns`, `--list-presets`, `--save-preset`,
`--delete-preset`, `--show-default`, `--set-default`) cannot be combined with a
`TARGET`. Presets live in the same SQLite database as the journal, so no new
configuration file appears.

## Presets

| ID | Slug | Template |
|---|---|---|
| `P01` | `ai` | `{title}` |
| `P02` | `date-title` | `{date}_{title}` (shipped default) |
| `P03` | `title-date` | `{title}_{date}` |
| `P04` | `prefix-title` | `{prefix}_{title}` |
| `P05` | `title-suffix` | `{title}_{suffix}` |
| `P06` | `category-title` | `{category}_{title}` |
| `P07` | `date-category-title` | `{date}_{category}_{title}` |
| `P08` | `seq-title` | `{seq}_{title}` |
| `P09` | `date-seq-title` | `{date}_{seq}_{title}` |
| `P10` | `project-title` | `{project}_{title}` |
| `P11` | `meta` | `{date}_{device}_{title}` (documents are held back: they have no device) |
| `P12` | `custom` | none; requires `--template` |

Template variables: `title`, `category`, `project`, `prefix`, `suffix`, `date`,
`seq`, `parent`, `device`, `file_type`. Date formats: `YYYY-MM-DD`,
`YYYYMMDD`, `YYYY-MM`, `YYYY`, `YYYY年MM月DD日`.

## Examples

```bash
kaseifu label ~/Desktop/report.pdf
kaseifu label ~/Desktop/report.pdf --execute
kaseifu label ~/Documents/untitled-folder
kaseifu label ~/Pictures/inbox --recursive
kaseifu label ~/Desktop/report.pdf --pattern prefix-title --prefix WORK
kaseifu label --save-preset work --pattern prefix-title --prefix WORK
kaseifu label ~/Desktop/report.pdf --preset work
kaseifu label --set-default work
```

## Output

JSON with a single target is one object: `target`, `current_name`, `pattern`,
`proposal`, `date_source`, `status` (`proposed`, `executed`, `held`, `noop`),
`reason`, `operation_id`, plus `perception` for images and videos, `video` for
videos, and `directory` for folders. `date_source` names where the date came
from: `created`, `modified`, `exif`, `document` or `now`.

A `--recursive` batch prints one object with `status`, `target`, `proposals`,
`conflicts`, `held`, `noop`, `truncated`, `applied`, `undo_last` and `items`;
each item reuses the single-target key names.

## Exit codes

| Code | When |
|---|---|
| 0 | A proposal, a performed rename, `held` (with the reason), or `noop`. |
| 1 | A type the command does not name, the on-device model is unavailable, a management flag failed, or a rename failed. |
| 2 | Usage error. |

## Constraints

- **No model, no rename.** The name comes from the on-device model (Apple
  Foundation Models); without it the command exits 1 and never falls back to
  another model.
- **Folders are named from what is inside them.** The folder's own children are
  read (at most 200 entries) and only a bounded sample travels: at most 12 file
  names and 8 folder names, each cut to 48 characters, plus the file type
  distribution and a `truncated` flag when the read hit its cap. The read never
  recurses into a child folder. The folder's current name is the string being
  replaced, so it is not sent as evidence. An empty folder, or one whose
  contents share no theme, is reported as `status: held` with the reason instead
  of being renamed after a guess.
- Missing values hold the proposal back: an empty required variable, a name
  collision, a dangerous name (`/`, `..`, an extension change) or a document
  that looks like a prompt-injection payload is reported as `status: held` with
  the reason. Nothing is repaired or invented.
- Names stay shell friendly: the stem is cut to 80 characters at a word
  boundary, whitespace runs become `_`, the extension never changes.
- Folders kaseifu must not touch are refused with the reason: the volume root,
  system trees themselves, the home directory, the working directory and their
  ancestors, app bundles, the macOS Library tree, OS areas, cache and temporary
  areas, hidden folders. A folder *inside* a system tree stays renameable.
- `--recursive` is bounded: at most three levels deep and at most 50 targets, one
  numbered line each. Two items that would write the same name (including names
  differing only in case) are both held, and ready items are applied children
  first.
- An executed rename is one journal row per target and `undo` reverses it,
  including a folder rename.
- On a terminal, `--recursive --execute` asks `Apply changes? [y/N]` first
  (`--yes` skips it). A run without a terminal, or with `--format json`, never
  asks, so a pipeline cannot hang.
