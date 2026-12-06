[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu cluster`: file one directory's flat files into the folders they belong in.

# kaseifu cluster

Status: **implemented** (`src/main.rs::handle_cluster`, `src/cluster/`).

```bash
kaseifu cluster [OPTIONS] <DIR>
```

Files the regular files sitting directly in one directory into folders chosen by
type and name. It moves files; it never renames one.

## Arguments

| Argument | Required | Meaning |
|---|---|---|
| `<DIR>` | yes | The directory whose files are grouped. It is not moved. A leading `~` means the home directory, even when the shell did not expand it (`~someone/...` is left to the shell). |

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--create-dir` | flag | off | Build the named folders instead of filing only into directories that already exist. |
| `--by-date` | flag | off | Third mode: file every member into `<base>/YYYY-MM-DD`, one folder per day, one level below the base. Implies folder creation. |
| `--min <N>` | integer | `2` | Smallest group kept (creating mode). Smaller groups stay in place as `ungrouped`. |
| `--max <N>` | integer | `20` | Largest group; a bigger type is split. |
| `--by-type` | flag | off | Skip the token pass: one folder per kind. Needs `--create-dir`. |
| `--name-source <NAME>` | `type`, `auto`, `model` | `type` | Where folder names come from. `type` never calls a model. Needs `--create-dir`. |
| `--include-folders` | flag | off | Treat the direct child folders as members too. |
| `--recursive` | flag | off | Collect files from subdirectories as well; the directories stay. |
| `--to <BASE>` | directory | (none) | Use one directory instead of the OS standard folder for each kind. A leading `~` is expanded. |
| `--in-place` | flag | off | Create the folders inside `<DIR>`. Conflicts with `--to`; needs `--create-dir` or `--by-date`. |
| `--execute` | flag | off | Create the directories and move the files. Conflicts with `--dry-run`. |
| `--dry-run` | flag | (the default) | Say so explicitly. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode. JSON requires `--format json`. |

## Examples

```bash
kaseifu cluster ~/Desktop/misc                    # dry run, nothing created
kaseifu cluster ~/Desktop/misc --execute          # file the files
kaseifu cluster ~/Desktop/misc --create-dir --min 3 --max 12
kaseifu cluster ~/Desktop/misc --create-dir --by-type
kaseifu cluster ~/Desktop/misc --create-dir --in-place
kaseifu cluster ~/Downloads --by-date --execute
kaseifu cluster ~/Desktop/misc --to "~/Archive"
```

## Destinations

The kind root is the OS standard folder for the file's kind: `~/Pictures`
images, `~/Documents` documents, `~/Downloads` archives, `~/Movies` video,
`~/Music` audio, and `~/Documents` for a kind the table does not name. The type
folder is the extension and nothing else (`~/Pictures/png`, `~/Documents/html`).

| Mode | Destination |
|---|---|
| default (no `--create-dir`) | `<kind root>/<extension>` when it exists, else `<kind root>` flat; creates nothing |
| `--create-dir` | `<kind root>/<extension>/<group name>`, or flat in the type folder when the group name is the type name |
| `--to BASE` | the same, under `BASE` |
| `--in-place` | the same, inside the scanned directory |
| `--by-date` | `<base>/YYYY-MM-DD`, local calendar day, one level |

Every regular file with an extension is typed by that extension, whatever it is.
A file with **no** extension has no type folder and goes flat into the kind root:
it does not become a `misc` bucket. The kind root comes from the extension's
category:

| Category | Extensions (examples) | Kind root |
|---|---|---|
| image | `png` `jpg` `jpeg` `heic` `gif` `webp` `tiff` `tif` `bmp` `svg` | `~/Pictures` |
| document | `md` `pdf` `doc(x)` `txt` `rtf` `pages` `key` `ppt(x)` `odt` `numbers` `xls(x)` | `~/Documents` |
| archive | `zip` `tar` `gz` `bz2` `7z` `rar` `dmg` | `~/Downloads` |
| data, code, an unnamed type, a folder | `csv` `json` `yaml` `toml` `rs` `py` `js` `html` `css`, `ttf`, … | `~/Documents` |
| audio | `mp3` `wav` `flac` `m4a` `aac` `ogg` | `~/Music` |
| video | `mp4` `mov` `m4v` `avi` `mkv` `webm` | `~/Movies` |

A type the table does not name (`.ttf`, `.webloc`, `.psd`) therefore still gets a
type folder of its own (`~/Documents/ttf`) **when the run creates folders or
that folder already exists**; in the default mode with no type folder present
its files go flat into the kind root.

## Output

The text report is line-oriented and stable: one block per destination with the
count and size, up to three examples, the moves numbered from 1, then
`ungrouped`, `undated`, `already in the destination`, `directories left alone`,
`naming` and `mode` rows. A name already taken at the destination is skipped for
that file only, with the reason on its own `!` line, and the rest of the run
continues.

JSON (`--format json`) is one `cluster` object:

| Key | Content |
|---|---|
| `directory` | The scanned directory. |
| `destination_mode` | `default_dirs`, `to` or `in_place`. |
| `destination_base` | The `--to` directory, `null` otherwise. |
| `executed`, `creates_directory`, `by_date` | Flags of this run. |
| `groups[]` | `name`, `date`, `kind`, `extension`, `directory`, `destination_base`, `create_directories`, `file_count`, `bytes`, `examples`, `candidates`, `name_source`, `assignments[]`, `error`. |
| `assignments[]` | Per file: `source`, `destination`, `operation_id`, `error`. |
| `ungrouped`, `undated`, `already_in_destination` | Source paths left in place, by reason. |
| `directories_left_alone`, `skipped` | Paths never treated as members. |
| `naming` | `mode`, `note`, `jev_groups`, `fallback_groups`. |
| `batch_id` | Additive, after `--execute`. |

`by_date`, `groups[].date` and `undated` are additive: a run without `--by-date`
prints `false`, `null` and `[]`, and every other key keeps its meaning.
`groups[].date` is the folder name (`2026-11-09`), so the text report's date
label, the JSON `date` and the last element of `groups[].directory` are the
same string.

## Exit codes

| Code | When |
|---|---|
| 0 | A dry run, or an executed run that filed everything. |
| 1 | A kind root does not exist (the message asks for `--create-dir`), an executed run had nothing to file, or any file or group failed. |
| 2 | Usage error, including a flag whose prerequisite is missing (`--in-place` without `--create-dir`, `--min` without it). |

## Constraints

- Only regular files directly under `<DIR>` are members. Existing subdirectories
  are reported as `directories left alone` and never touched (`--include-folders`
  treats the direct child folders as members instead; `--recursive` collects
  files from below them while leaving the folders in place).
- `--min` and `--max` belong to the creating mode only. Without `--create-dir`
  every file is filed on its own type and a group of one still moves. With it, a
  group below `--min` stays and is reported as `ungrouped` - which means "no
  folder for it in this mode", not "a file cluster cannot place".
- `--by-date` refuses `--by-type`, `--min`, `--max`, `--include-folders` and
  `--name-source auto|model` rather than ignoring them. It needs no
  `--create-dir` (passing it changes nothing). The date is the file's own
  modification time, then its creation time, as a local calendar day; `now` is
  never used, EXIF capture times and dates in a document's text are not read
  (run `label` on files whose capture time matters), and a file with no usable
  date - unreadable metadata, or a `1970-01-01` timestamp, which is the "the
  clock was never set" sentinel - is left in place and reported as `undated`.
  `--recursive` works as usual, and every date folder sits directly under the
  base, so a second run over a tree it has already filed finds the files where
  it would put them and reports them as `already in the destination`.
- A file already in the folder it would be filed into is left where it is and
  reported as `already in the destination`.
- A date folder an older release made as `2026/11/09` (three levels) is neither
  renamed nor converted: this mode only creates and reuses `YYYY-MM-DD`
  folders. Its files are filed like any other member, so they move only when
  the scan reaches them (`--recursive`) and they have a usable date.
- Membership is decided without a model: a file's type and the tokens of its
  name. With `--name-source auto` or `model` the model only chooses a folder
  name among deterministic candidates, and the type name is used when no key
  resolves. On a measured 37-file Desktop folder the type names were stable
  while the model's choices drifted towards language or project names, which is
  why `type` is the default and `auto` the opt-in.
- `--execute` moves the files as one journal batch, so `undo --batch <id>` puts
  them back and removes the folders that run created.
