# `cluster --by-date`: file a folder's files into date-named folders (#50)

Last updated: 2026-12-02.

Issue: [#50](https://github.com/smapira/kaseifu/issues/50). Reuses the #25
journal batch (one id per run, `undo --batch`), the #27 destination rules
(kind root / `--to` / `--in-place`), the #28 rule that a run only builds what
it was asked to build, and the #29 already-placed check. Default clustering,
`rename`, `organize` and the journal format are untouched.

## What the mode is

```text
kaseifu cluster <dir> --by-date [--to <base> | --in-place] [--recursive] [--execute]
```

`--by-date` is opt-in. Without it, `cluster` behaves exactly as it does today:
same preview, same JSON keys and meanings, same destination choice, same
journal writes, same exit codes.

With it, membership is the same (the regular files the scan collects), and the
destination of each file is its date folder:

```text
<base>/2026/11/09/<file name>
```

`<base>` is the OS standard folder for the file's kind by default
(`~/Pictures` for images, `~/Documents` for everything else - the #27 table),
`--to <base>` when given (one tree for every kind), and the scanned directory
itself with `--in-place`. The run computes the whole plan first, prints it, and
only `--execute` creates and moves - as one journal batch, so
`undo --batch <id>` puts every file back and removes only the levels this run
created and only while they are empty.

Nothing is decided by a model in this mode: a date folder is named by a date.

## The twelve decisions

Each line is the choice, then the reason.

1. **Date source and precedence: modified time first, then creation (birth)
   time; nothing else; never `now`.** `cluster` runs offline: it has no
   Spotlight terms, no Swift metadata bridge and no document text scan, so EXIF
   capture time, a video's recording time and a date found in the text are not
   available to it without machinery the command deliberately avoids. Of the
   two dates it does have, the modification time is the one a copied, unzipped,
   exported or `cp -p`'d file keeps, while the birth time on macOS is always
   "when it arrived" (a download has both at "now"); so mtime answers "the day
   this file belongs to" and birth answers "the day it appeared here" when
   mtime is unreadable. `now` is refused as a date entirely: it would file a
   file under a day it does not belong to, and the folder would differ between
two runs. `rename`'s resolver value (`rename::rules::ResolvedDate`, the same
   `year/month/day/source` shape and the same `YYYY-MM-DD` vocabulary) is
   reused as the type and provenance of the answer, but the precedence is
   stated here rather than borrowed: `rename` names a file (a wrong date in a
   name is a cosmetic problem and its `now` fallback is harmless), `cluster`
   creates a folder (a wrong date is a destination).
2. **Granularity and format: one folder per day, `YYYY/MM/DD`, zero-padded and
   nested.** The issue's own shape (`2026/11/09/...`); a day is the unit people
   look for in photo, screenshot, export and download dumps, and a nested tree
   collapses to a month or a year view in any Finder/`ls` for free. Zero
   padding keeps every listing in chronological order without a custom sort.
   Three levels per day also keeps the created-directory journal small: shared
   prefixes are recorded once per level per run.
3. **Timezone: local time at run time, applied once when the stored instant
   becomes a calendar date.** A folder named `2026/11/09` must mean the day the
   user remembers, and that is their wall clock: in UTC a photo taken at 00:30
   JST would be filed under the previous day. The same resolved date names the
   folder and appears in the preview, so preview and execute cannot disagree.
   DST needs no extra rule because the conversion only goes instant -> wall
   clock (one instant, one local date); a day that gains or loses an hour still
   has exactly one folder. The visible trade: the same file can land in
   different days when the run happens in different zones, which is what "the
   day it belongs to for this person" means.
4. **Fallback for a missing or unreadable date: an explicit `undated` bucket
   that is reported and left in place - no `undated/` folder is invented and
   the file is never moved.** A file whose metadata cannot be read has no
   evidence at all for a destination; inventing `undated/` would create a
   folder that says only "kaseifu could not read this", and guessing `now` is
   refused by decision 1. Leaving the file where the user put it costs nothing,
   keeps the journal about moves that can be justified, and the report lists it
   per file (`undated: N files`), so nothing is dropped silently. A timestamp on
   `1970-01-01` counts as no date: that is the "the clock was never set"
   sentinel of an unset clock, an archive entry stored with no time and a broken
   copy, and filing a file under `1970/01/01` would be a guess dressed as a
   date. The sentinel is rejected as a whole **local** day, because
   `1970-01-01` in Tokyo starts at `1969-12-31T15:00Z` and a UTC comparison
   would let half of it through. Making the bucket a real folder later is a
   one-line change to the bucket key if the owner wants it.
5. **`--create-dir`: date mode implies folder creation; `--create-dir` is
   accepted and redundant.** A date folder *is* the mode's output, so
   `--by-date` alone previews the folders and `--by-date --execute` creates
   them. Requiring `--create-dir` would turn the preview into a flag error, or
   into a plan that builds folders it then refuses to create - exactly what the
   issue rules out. `--create-dir` is *accepted* rather than refused because
   the two say the same thing; refusing a flag whose promise the mode already
   keeps would be pedantry. Implemented as a clap argument group
   (`--create-dir | --by-date`) that the flags which need a creating mode
   (`--min`, `--max`, `--by-type`, `--name-source`, `--in-place`) require, so
   `--in-place --by-date` works without `--create-dir` while every refusal that
existed before still happens.
6. **`--by-type`: refused with `--by-date`** (clap conflict, exit 2, no plan).
   A date bucket is a fact, not a group the run invents, and nesting the two
   axes (`<kind>/<date>` or `<date>/<kind>`) would make "the folder for this
   date" ambiguous per kind root, while `--min`/`--max` (also refused) could
   not bound it. No acceptance criterion asks for the combination.
7. **`--include-folders`: refused with `--by-date`.** A folder has a timestamp
   but no single "belongs to this day" meaning, and moving a tree under one day
   claims more than the evidence supports; the already-placed rule of this mode
   is defined per file. Folders stay out of the mode (`--recursive` still files
the files below them).
8. **`--recursive`: allowed, and the date tree is rooted at the same base as
   without it** (kind root / `--to` / the scanned directory for `--in-place`),
   never at the scanned subdirectory. One tree per base is what makes a second
   run harmless: the file is already inside the folder the run would choose, so
it is reported as `already in the destination` instead of being re-filed. In
   date mode the already-placed check is applied to `--in-place` as well
   (today's in-place exemption exists because the folders are the point of the
   flag; here it would make `--recursive --in-place` plan `2026/11/09/a.png`
   into `2026/11/09` again).
9. **`--min`/`--max`: refused with `--by-date`** (clap conflict). They bound a
   group the run invents; a lone file on its own day is still a file on that
   day. Applying them would either strand the file as "ungrouped" or split one
   day into `2026/11/09` and `2026/11/09 (2)`, which breaks the determinism
   requirement. Documenting them as ignored would be the silently-ignored flag
   the issue warns about.
10. **Destination root: the #27 kind root per file by default, `--to <base>`
    for one tree, `--in-place` inside the scanned directory; the never-a-
    destination rules and the #29 already-placed rule apply to the date folder
    itself.** The kind root is where this command already files and is what a
    user expects (photos to `~/Pictures`, documents to `~/Documents`); a single
    hard-coded root would misfile documents, and a new root would be a
    destination no other mode shares. The cost is documented: one date may name
    one folder per kind root (`~/Pictures/2026/11/09` and
    `~/Documents/2026/11/09`), and each path is still deterministic and reused.
    `--to` and `--in-place` remain mutually exclusive, as today.
11. **Existing date folders and name collisions: an existing date folder is
    reused (merged) at the same deterministic path; two members of one day that
    share a name are handled by the existing collision rule** - one is planned,
    the other is refused for that file only with `! refusing to overwrite ...`
    and the rest of the batch runs. No timestamped sibling is ever created: a
    variant folder would make the destination of one day depend on what
    happened last run, which contradicts "the same members and the same dates
    produce the same paths on every run". The winner between two same-named
    members is the one that sorts first by absolute source path, so the choice
    is stable across runs and platforms. An existing *regular file* where a
    level of the date folder must go is refused by the existing destination
    check (`destination is not a directory`), and nothing is replaced.
12. **`--name-source`: `auto` and `model` are refused; the deterministic
    default `type` is accepted.** A date folder is never model-named, so
    `auto`/`model` would promise names that cannot happen. `type` cannot be
    refused because it is clap's default for the flag - refusing it would make
    `cluster --by-date` fail unless the user guessed an extra flag - so it is
    documented as naming nothing in this mode, and the report says
    `naming: date (...)` instead.

Nothing was deferred: all twelve are decided above. The one the owner is most
likely to overrule is decision 4 (leave undated files in place instead of
creating `undated/`), then decision 1 (mtime before birth time) and decision 10
(the tree is per kind root, so one date can name several folders).

## Behaviour (BDD)

### Default mode stays unchanged

- Given the current release, when `kaseifu cluster <dir>` runs without
  `--by-date`, then the preview, the JSON keys and their meanings, the
  destination choice, the journal writes and the exit code are identical to
  today, and no date folder appears.
- Given `kaseifu cluster --help`, when read, then `--by-date` is described as
  opt-in and the default clustering is described as unchanged.

### Preview

- Given a directory whose member files have usable dates, when
  `cluster <dir> --by-date` runs, then each date folder is listed as an absolute
  path (with the levels to create), and every file's `source -> destination`,
  and then nothing is created, nothing is moved and the journal has no new row.
- Given the same fixture and dates, when the preview runs twice, then both
  plans name the same folders and the same destinations in the same order,
  including when several files share a day.
- Given a date folder that already exists, when the plan is computed, then the
  destination for that date is the documented path (reused), never a
  timestamped variant.

### Execute

- Given a previewed plan, when `--execute` runs, then the planned folders are
  created, the planned files are moved, and the reported counts match.
- Given an existing file at a planned destination, when `--execute` runs, then
  its bytes are unchanged, the source stays, the collision is reported per
  item, and the rest of the batch runs.
- Given a regular file where a date folder has to be created, when the run
  plans or executes, then it is refused and nothing is replaced.
- Given a run that created folders, when `undo --batch <id>` runs, then every
  moved file returns to its original path and the created date folders are
  removed while empty; pre-existing and non-empty folders stay.

### Dates

- Given fixed timestamps, when the plan crosses a year boundary (Dec 31 -> Jan
  1), a month boundary (Jan 31 -> Feb 1), a leap day (Feb 29) and midnight, then
  each file lands in the folder the rule above requires, and the tests pin the
  paths.
- Given a file with a missing or unusable date, when the run plans or executes,
  then the fallback of decision 4 applies, it is reported in its own bucket,
  and it is neither guessed nor dropped.
- Given files whose timestamps differ but fall on the same local day, then they
  share one folder; given files on either side of the boundary, then they do
  not.

### Compatibility

- Given `--format json`, when the date mode runs, then existing keys keep their
  meaning and the new ones are additive (`by_date`, `groups[].date`,
  `undated`).
- Given the repository, when `cargo test` runs, then the new tests pass with
  `tests/v122_cluster_test.rs`, `tests/v123_cluster_destination_test.rs` and
  `tests/v124_cluster_placed_test.rs` untouched.

## Files

| File | Change |
|---|---|
| `src/cluster/date.rs` | new: date resolution (modified, then created), `YYYY/MM/DD` label and directory, the undated bucket word, unit tests for the precedence and the boundaries |
| `src/cluster/mod.rs` | `ClusterOptions.by_date`, `ClusterPlan.by_date`/`undated`, `PlannedGroup.date`/`label()`, `plan_by_date` |
| `src/main.rs` | the `--by-date` flag, the clap group and the conflicts, option validation, the `undated` and `naming: date` rows, the additive JSON fields |
| `src/operations/relocate.rs` | one journal row per created level per batch: two date folders of one run share `<base>` and `<base>/2026/11`, and a second row for a directory would leave `undo --batch` with a row it has already removed |
| `tests/v132_cluster_by_date_test.rs` | new: the BDD scenarios end to end through the binary |
| `README.md`, `CHANGELOG.md`, `src/skill/kaseifu/SKILL.md` (+ its `.github` copy) | what the mode does and does not do |

## Reused machinery (not re-invented)

- `relocate::plan_batch` / `execute_batch_in`: the validator, the journal row,
  the move, the collision refusal and the created-directory removal - one batch
  id per executed run, shared by every date folder of that run.
- `destination_levels`: a level that already exists is reused; a level occupied
  by a regular file is refused; every created level passes the
  never-a-destination rules.
- `remove_created_directories`: `undo --batch` removes only the levels this run
  created and only while they are empty, deepest first.
- `benchmark::is_inside`: the #29 already-placed check, applied to the date
  folder itself.
- `rename::rules::ResolvedDate`: the resolved-date value and its provenance.
