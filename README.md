# Kaseifu — Semantic File Organizer

![Kaseifu hero](assets/hero.png)

A macOS-first semantic file organizer written in Rust.

The goal is to answer:

> Where does this file belong?

using the context already available on the user's Mac.

## Quick Start

Install, then run one command:

```bash
cargo install kaseifu
kaseifu classify ~/Desktop/example.pdf
```

Or with Homebrew (builds from source):

```bash
brew tap routeflags/tap
brew trust --formula routeflags/tap/kaseifu
brew install kaseifu
```

Homebrew treats a non-official tap as untrusted, so the `brew trust` line
is what lets it load the formula. `brew install routeflags/tap/kaseifu` in
one step works too, without the trust line. The tap installs from source
(about three and a half minutes on CI) and is checked end to end by the
`Homebrew acceptance` workflow on every manual run and weekly.

Both methods install two binaries: `kaseifu` and `kaseifu-bench`.

`classify` decides where the file belongs and moves nothing. When no API key
is configured yet and stdin is a terminal, kaseifu asks for it with hidden
input and stores it where `KASEIFU_KEY_SOURCE` keeps keys (the macOS Keychain
by default, `.env` in `env` mode). No environment variables or `.env` file are
required; without a terminal (scripts, CI) a missing key fails immediately
(non-zero exit) and names the commands that need no key (`kaseifu inspect`,
`kaseifu doctor`) plus `kaseifu setup`.

```bash
kaseifu                                            # a bare run prints a short guide and does nothing else
kaseifu doctor                                     # check configuration, API key, Spotlight, journal, completions
kaseifu setup                                      # the setup wizard does the same configuration up front
kaseifu organize ~/Desktop/example.pdf --execute   # move a file (without --execute it is a dry run)
```

Building from source instead of installing from crates.io:

```bash
git clone https://github.com/smapira/kaseifu.git
cd kaseifu
cargo install --path .
```

A source build (both `cargo install --path .` and Homebrew) needs Xcode 26
or later: `build.rs` compiles the Swift bridge, and the `@Generable` macro
plugin that Swift bridge needs ships inside Xcode (selected via
`xcode-select`; the build fails if only Command Line Tools are selected).
Homebrew also pulls build-only dependencies (`llvm` among them, `rust`
1.98.x), so the first install is not small.

Everything else is below: [How it works](#how-it-works) explains the
pipeline, [Usage](#usage) lists every command with its options, and
[Configuration](#configuration) covers the settings.

## How it works

kaseifu observes a file, discovers candidate destinations from your existing directory structure and Spotlight index, asks a semantic classifier (Jev) which destination fits best, and — if confidence is high enough — moves the file. Every move is journaled and undoable.

### Pipeline

```text
File
 ↓
Context Builder          (metadata, xattr, Spotlight)
 ↓
Normalize                (filter noise, unify representations)
 ↓
Candidate Discovery      (directory topology, Spotlight search, similar files)
 ↓
Jev                      (semantic classification over validated candidates)
 ↓
Policy Engine            (auto-move vs. review vs. refuse)
 ↓
Transactional Move       (atomic rename + SQLite journal)
 ↓
Undo                     (restore from journal)
```

### Signals

| Signal | Source |
|---|---|
| Filesystem metadata | `std::fs`, `read_dir` |
| Directory topology | parent/child directory analysis |
| Spotlight metadata | `mdls` attributes |
| Spotlight search | `mdfind` index queries |
| Extended attributes | macOS xattr (`com.apple.FinderInfo`, etc.) |
| Similar existing files | fingerprinting + candidate scoring |
| Content extraction | optional content analysis |
| Semantic classification | Jev API |

### What kaseifu classifies

Today's supported target is image files: `.jpg`, `.jpeg`, `.png`, `.heic`,
`.heif`, `.hif`, `.tif`, `.tiff` and `.webp`. Each of them is observed like
any other file, and images additionally get capture time, camera and (when
allowed) location handling. Everything else is classified by name and Spotlight
metadata only. The one exception is the candidate search: a plain-text or
Markdown target also searches the words of its own body (see
[Spotlight indexing](#spotlight-indexing)), which is a query rule and changes no
classification input.

Video files (MP4, MOV, and other video containers) are not classified yet:
their capture time and GPS are neither read nor sent to Jev, so a video may
look untouched even when it sits next to a well organized photo series.
Whether to support video is a separate decision, not a hidden setting. (The
`label` command renames videos: see its section below.)

### Spotlight indexing

Discovery uses the macOS Spotlight index, which macOS updates in the
background, so results depend on its current state:

- Spotlight indexing is asynchronous, so a file that was just created, copied
  or moved may not appear in `mdfind` (the search Discovery uses) yet: about
  4 s measured on an idle machine, and later under load or after bulk copies.
  A very recent file may not be found at all.
- Attributes come from per-type importers. Names and sizes are immediate, but
  content-derived values (EXIF capture time, GPS, camera, pixel size) can be
  missing for a given file. Missing means missing: kaseifu never guesses, and
  reads EXIF from the file as a fallback for images.
- Search does not return hidden paths (any `.`-prefixed path component, such
  as a `.delta/` worktree) or excluded areas (`/tmp`, the Spotlight privacy
  list). `mdls` can still print values for those files, so "`mdls` shows it"
  does not mean "search finds it".

Discovery builds its search query from the file's own text when that text
yields words. A `.txt` or `.md` file is read locally as UTF-8 up to 1 MiB; SGML
markup and entity references are removed, the text is normalized (NFKC, lower
case), English stopwords are dropped, and up to 20 of the most frequent
remaining words are searched. Everything else falls back to the file name and
Spotlight metadata: a PDF, an image or any other format (none of them is read),
a file that is missing, unreadable, oversized or not UTF-8, and a body with no
usable word. A file with no text therefore searches exactly what it searched
before this rule existed. The body is read on your machine only - it is not sent
to Jev and never written to a log.

The search is scoped to your home directory: `mdfind` runs with
`-onlyin <home>`, so a repository checkout or a system folder cannot win a
match against a file that lives in your home. Pass `--roots DIR` (repeatable)
to `organize`, `classify` or the diagnostic `discover` to search named
directories instead - an external volume is searched only when you name it.

`watch` takes the same `--roots`, and it also reads the scope from the
configuration, so a watched run keeps searching a named directory without
repeating the flag. The order is always the same: `--roots` on the command
line, else `[discovery] roots` in the configuration, else your home directory
(see [Config](#config)). The scope decides only where the *search* looks:
`watch --path DIR` still monitors exactly the directories it was given, and
`watch` states both in its start banner.

If a run finds no candidates, the file is probably not indexed yet: run
`KASEIFU_DEBUG=1 kaseifu classify <file>` to see where the query terms came
from, how many there are and the hit count, wait for the index, or force an
import with `mdimport <file>`. The debug output names the term source and the
count; it never prints a term that came from a document body.

`organize` also states the same thing when it applies: if Spotlight has no
entry for the file itself yet (typically seconds after it was created, copied
or moved), the verdict carries one extra row,
`Index  not indexed yet; candidates may be incomplete`, and `--format json`
adds `target_indexed` (`true` / `false` / `null`, where `null` means no search
ran). The row is a disclosure only - the policy, the planned destination and
`--execute` behave exactly as before. Destination existence is always read from
the filesystem (`stat`), never from the index, so an index entry for a path
that is gone can neither become a candidate nor cause a
`destination already exists`.

### Trust boundary

Jev never receives unrestricted filesystem control. The local Rust application:

1. Collects evidence from the filesystem and Spotlight.
2. Discovers existing directories and generates candidate destination IDs.
3. Validates candidate paths.

Jev only chooses among those validated IDs. The Rust process owns all filesystem mutations.

## Usage

### Inspect a file

Print the `FileContext` JSON that forms the basis of candidate discovery and classification.

```bash
kaseifu inspect ~/Desktop/example.pdf
```

### Classify (dry run)

Run the full decision pipeline — observe, normalize, discover, Jev — and print the decision without moving anything.

```bash
kaseifu classify ~/Desktop/example.pdf
```

Like `organize`, it takes one regular file: a folder is refused.

`--explain` adds the numbers behind the verdict: the confidence, the margin
and the effective thresholds, plus the destination the selection resolved to.
When a decision lands just below the auto-move thresholds, the display also
says how much more confidence or margin a move would need.

### Organize (dry run by default)

Run the full pipeline and print what *would* happen.

```bash
kaseifu organize ~/Desktop/example.pdf
```

`organize` and `classify` decide the placement of one regular file. A folder is
refused before the repository policy, the API key and the journal are touched
(`kaseifu label <folder>` names folders, and `watch --path <dir>` watches a
directory tree).

Pass `--execute` to actually move the file:

```bash
kaseifu organize ~/Desktop/example.pdf --execute
```

`--explain` adds the same threshold view as `classify`, and `--format json`
prints the result as one structured object (`decision`, `policy`,
`candidate_path`, `mode` and `outcome`); the outcome says whether the file
`would_move`, `moved`, was `refused` or could not be planned, with a machine
`kind` and a human `reason`. `--explain` adds an `explanation` object.

`--keywords KEY` (repeatable; one occurrence may take several values) adds
user words to the decision material sent to Jev, never to the Spotlight
search, so the candidate list does not change. The report shows them: a
`Keywords` section in text and Rich output, and the additive `keywords`
object (`provided`, `sent_to_jev`) in `--format json`. A repository rule
still decides first and the report says the keywords were not used;
`--keywords` cannot be combined with `--select` or `--to`, which never
consult Jev. `classify` accepts the same flag.

### Move a file or a folder (no decision)

`organize` decides where a file belongs, and it refuses a folder on purpose.
When you already know the destination, `move` is the plain move:

```bash
kaseifu move ~/Desktop/spec --to ~/Documents/archive            # dry run
kaseifu move ~/Desktop/spec --to ~/Documents/archive --execute  # move it
kaseifu move ~/Desktop/example.pdf --to ~/Documents/Invoices --execute
kaseifu move ~/Desktop/a.txt ~/Desktop/b.txt --to ~/Documents/Inbox --create-dir --execute
```

Nothing is classified, so no API key is read and no network is used. The
destination must already exist unless `--create-dir` is passed, which creates it
(and any missing parent) first - the never-a-destination rules are checked on
every level that would be created, so `~/Library/**` or a cache tree is refused
rather than made. A collision is never overwritten, and a folder cannot move into
its own subtree. Several paths go in one run: they are one journal batch, each
path is reported on its own, one failure does not roll the others back, and the
run exits non-zero when any path failed. The journal records `kind` (`file` or
`dir`); `kaseifu undo` reverses the moves and removes a directory kaseifu created
once it is empty (an undo that would remove something in use leaves it alone). A
move across volumes copies the tree, verifies the copy (file count and bytes) and
only then removes the source - a failure leaves the source whole and no partial
copy behind. `--format json` prints one `move` object. One path keeps the keys
issue #22 introduced (`source`, `destination_directory`, `destination_path`,
`kind`, `executed`, `operation_id`); every run also carries `items` and
`create_directories`, and a run of several paths carries `batch_id` and
`created_directories` instead of the single-path scalars.

### Group a flat folder into the folders its files belong in

`cluster` takes the files sitting directly in one directory and files them into
the OS folder for their type, **without creating anything**:

```bash
kaseifu cluster ~/Desktop/misc                    # dry run, nothing is created
kaseifu cluster ~/Desktop/misc --execute          # file the files
kaseifu cluster ~/Desktop/misc --create-dir        # build named folders too
kaseifu cluster ~/Desktop/misc --create-dir --min 3 --max 12   # groups of at least 3, split big types
kaseifu cluster ~/Desktop/misc --create-dir --by-type           # one folder per kind
kaseifu cluster ~/Desktop/misc --to ~/Archive      # file everything under one directory
kaseifu cluster ~/Desktop/misc --create-dir --in-place          # folders inside misc
```

`~/Pictures` for images, `~/Documents` for documents, `~/Downloads` for archives,
`~/Movies` for video, `~/Music` for audio. **The type folder is the extension and
nothing else** - `~/Pictures/png`, `~/Documents/html` - because the standard
folder already says what the files are; an `images` or `documents` level would
repeat it. A type the table does not name (psd, ttf, webloc, an extension I do
not know, a file with no extension) is not turned into a `misc` bucket: it has no
type folder, and the file goes **flat into its standard folder**
(`~/Documents/noto-a.ttf`). Its extension still names the group, so `.xlsx` lands
in `~/Documents/xlsx/` when that folder exists and in `~/Documents/` when it does
not. A kind whose standard folder does not exist is an error that names the
path and asks for `--create-dir`; nothing moves. A file that already sits in the
folder it would be filed into - its type folder when that exists, its standard
folder otherwise - is left where it is and listed as
`already in the destination`.

A type is a chain of one folder: the extension under the standard folder. A run
with no flags files into it when it already exists - `~/Pictures/png` - and into
`~/Pictures` when it does not, creating nothing. So `~/Desktop/misc` never
becomes a tree of folders on the Desktop, and a folder someone already made for
those files is used.

`--create-dir` builds the folders: each group is created under its type folder
(`~/Pictures/png/at-screenshot`, `~/Documents/html/instagram`) and its files move
in. A group whose name is the type name lands flat in the type folder
(`~/Movies/mp4/clip.mp4`) instead, because a folder called `mp4` inside `.../mp4`
adds nothing - with the default `--name-source type` that
is every group, so `--name-source auto` is what gives the folders a name of their
own. A folder (`--include-folders`) has no extension, so it has no type folder
and is filed flat in its standard folder, like a file nothing types at all.
`--to <base>` replaces the standard folder with
one directory, and `--in-place` replaces it with the scanned directory for a
folder reorganised in place; the two cannot be combined. Every created level is
removed again by `undo --batch`.

A leading `~` in `<dir>` or `--to` means the home directory, so a quoted path in
a script (`--to "~/Archive"`) does not create a folder named `~` next to you.
Only `~` and `~/...` are expanded; `~someone/...` is left to the shell. This
covers `cluster` only - `move --to` and `organize --to` take the path as written,
because expanding it there would change what an existing script's argument means.

A name already taken at the destination is skipped for that file only, with the
reason on its own `!` line: the rest of the run still happens, and the exit code
says something was left behind.

`--by-type` skips the token pass and keeps every file of one kind together, which
is what covers a folder of unrelated one-off images or archives (the default
splits them by shared name tokens, and files with no shared token fall into
`ungrouped`). It composes with `--min`/`--max` as usual, and like them it needs
`--create-dir`.

`--min` and `--max` belong to the creating mode only. Without `--create-dir`
there is no folder to fill, so every file is filed on its own type - a group of
one still moves, and nothing is left as `ungrouped`. With `--create-dir` a
group below `--min` stays where it is and is reported as `ungrouped`, so the
same folder can file 130 files by default and 62 with `--create-dir` when most
of the types are one file each. Do not read an `ungrouped` count as "a file
`cluster` cannot place"; it means "no folder for it in this mode".

`--name-source` decides where the folder names come from. The default is
`type`: the deterministic name of the file kind (`images`, `documents`,
`archives`), with no model call, no key and no network. `auto` uses the model
when a key resolves and the type name otherwise; `model` requires the model and
still falls back to the type name, with the reason, when no key resolves. On a
measured 37-file Desktop folder the type names were stable while the model
choices drifted towards language or project names (`japanese`,
`rakuichi-rakumon`), which is why `type` is the default and `auto` is the
opt-in.

Membership is decided without a model: a file's type and the tokens of its name.
Only regular files directly under the directory are members; existing
subdirectories are listed as `directories left alone` and never touched
(`--include-folders` treats the direct child folders as members instead;
`--recursive` collects files from below them while leaving the folders in
place). The model, when a key resolves, only chooses a folder name among
deterministic candidates; without a key, without a network, or on any
unexpected answer the type-based name is used. `--execute` moves the files as
one journal batch, so `undo --batch <id>` puts them back and removes the folders
it created.

The text report is line-oriented and stable:

```text
destination: OS standard folders (no directory is created)
png -> /Users/me/Pictures (34 files, 25.7 MB)
  examples: IMG_8478.png, IMG_8479.png
1. /Users/me/Desktop/misc/IMG_8478.png -> /Users/me/Pictures/IMG_8478.png
  ! refusing to overwrite /Users/me/Pictures/IMG_8479.png; nothing was changed
html -> /Users/me/Documents/html (11 files, 3.2 MB)
  examples: instagram-a.html, instagram-b.html
ungrouped: 2 files
  - /Users/me/Desktop/misc/README (left in place)
already in the destination: 1 files
  - /Users/me/Documents/already-filed.pdf (left in place)
directories left alone: 1
  /Users/me/Desktop/misc/sub1
naming: none (no folder is created)
mode: dry-run (nothing moved; pass --execute to file these)
```

With `--create-dir` the block is the folder being made, with the `create
directory:` row `move` also prints:

```text
cluster: at-screenshot (9 files, 12.4 MB)
  examples: at-1.png, at-2.png, at-3.png
  create directory: /Users/me/Pictures/png/at-screenshot
1. /Users/me/Desktop/misc/document/at-1.png -> /Users/me/Pictures/png/at-screenshot/at-1.png
```

`--format json` prints one `cluster` object: `directory`, `destination_mode`
(`default_dirs` / `to` / `in_place`), `destination_base` (the `--to` directory,
`null` otherwise), `creates_directory`, `executed`, `by_date`, `groups` (`name`
- `null` when no folder is created, or when the run files by date - `date` (the
`YYYY/MM/DD` bucket, `null` outside `--by-date`) `kind` (what the files are,
`null` when nothing names them), `extension` (the type folder), `directory`,
`destination_base`, `create_directories`, `file_count`, `bytes`, `examples`,
`candidates`, `name_source`, `assignments`), `ungrouped`, `undated`,
`already_in_destination`, `directories_left_alone`, `skipped`, `naming` and,
after `--execute`, `batch_id`. `by_date`, `date` and `undated` are additive: a
run without `--by-date` prints them as `false`, `null` and `[]`, and every other
key keeps the meaning it had.

`--by-date` is an opt-in third mode: instead of grouping by name tokens and
type, it files every member into a folder named by its own date.

```bash
kaseifu cluster ~/Downloads --by-date                    # preview the date tree
kaseifu cluster ~/Downloads --by-date --execute          # build it and move
kaseifu cluster ~/Desktop/misc --by-date --to ~/Archive  # one tree instead of two
kaseifu cluster ~/Desktop/misc --by-date --in-place      # the tree inside misc
```

The folder is `YYYY/MM/DD`, zero-padded and nested (`2026/11/09`), so a year or
a month view is free and every listing is chronological. `<base>` follows the
same rules as the other modes: the standard folder for the file's kind by
default (`~/Pictures/2026/11/09` for a photo, `~/Documents/2026/11/09` for a
note - one date can therefore name one folder per kind), `--to <base>` for one
tree, `--in-place` for the scanned directory itself.

**The date is the file's own, and it is never guessed.** The modification time
answers first, the creation time when that is unusable, and the calendar day is
taken in your local time zone at the moment the run happens (a photo taken at
00:30 lands on the day you remember, not the UTC one). Both are filesystem
dates: `cluster` runs offline, so EXIF capture times, a video's recording time
and dates found in a document's text are not consulted - run `rename` on files
whose capture time matters. A file with no usable date (unreadable metadata, or
a timestamp on 1970-01-01, which is the "the clock was never set" sentinel) is
left where it is and reported as `undated`; `now` is never used, because a
guessed date is a wrong destination and would differ between two runs.

The mode builds folders by definition, so it does not need `--create-dir`
(passing it changes nothing). It reuses an existing date folder instead of
making a second one, never overwrites a name that is already taken, refuses a
regular file where a date folder has to go, and files the moves as one journal
batch, so `undo --batch <id>` puts every file back and removes only the folders
that run created and only while they are empty. `--recursive` works as usual
(the tree stays rooted at the base, so a second run finds the files where it
would put them and reports them as `already in the destination`, including with
`--in-place`). `--by-type`, `--min`, `--max`, `--include-folders` and
`--name-source auto|model` describe a grouping this mode does not do and are
refused rather than silently ignored. Without `--by-date`, `cluster` is exactly
as it was: same preview, same JSON keys, same destinations, same journal rows.

The block for one date is the folder, its absolute path, the levels to create
and the numbered moves:

```text
2026/11/09 -> /Users/me/Pictures/2026/11/09 (2 files, 12.4 MB)
  examples: IMG_8478.png, IMG_8479.png
  create directory: /Users/me/Pictures/2026/11/09 (with 2 parent folders)
1. /Users/me/Desktop/misc/IMG_8478.png -> /Users/me/Pictures/2026/11/09/IMG_8478.png
2. /Users/me/Desktop/misc/IMG_8479.png -> /Users/me/Pictures/2026/11/09/IMG_8479.png
undated: 1 files
  - /Users/me/Desktop/misc/README (left in place: no usable date)
naming: date (YYYY/MM/DD from each file's modified date, local time)
mode: dry-run (nothing moved; pass --execute to file these groups)
```

### Choose the destination yourself

Jev's choice is a suggestion; `--select` lets you pick from the candidate
folders Discovery found instead:

```bash
kaseifu organize ~/Desktop/example.pdf --select
kaseifu organize ~/Desktop/example.pdf --select --execute --yes
```

The menu lists each candidate with its score and related-file count, and asks
for a number. Jev is not consulted in this flow, so it works without an API
key, without the Keychain and without the network. `q` (or Ctrl+C) cancels
with nothing changed. `--execute` performs the move after a confirmation
(`--yes` skips it), and the move is recorded as a human decision: the plan is
marked `[MANUAL]`, the journal keeps no classifier confidence for it, and
`undo` reverses it like any other move. Destinations that can never be used
(`~/Library/**`, caches, system trees) are not offered and are refused by the
plan even if one arrives from somewhere else. Without a terminal, `--select`
fails with guidance; `--select --format json` prints the candidate list
instead of prompting. When you already know where the file belongs,
`--to <dir>` skips the menu entirely (non-interactive, no confirmation):

```bash
kaseifu organize ~/Desktop/example.pdf --to ~/Documents/Receipts
kaseifu organize ~/Desktop/example.pdf --to ~/Documents/Receipts --execute
```

The destination must be an existing directory outside the excluded shapes
(`~/Library/**`, caches, system trees, the file's own folder); a refusal
names the reason and moves nothing. Executed moves are journaled on the
same `[MANUAL]` path as `--select`, so `undo` reverses them, and
`--format json` prints one `organize_to` object.

### Another working copy of the same repository

A destination can belong to a different checkout of the repository the file
lives in - most often the primary checkout of a linked worktree, because
Spotlight never returns the hidden worktree path itself. An automatic move
there would leave the file as an untracked file in that other checkout, so
`organize` (and `watch`) reports it as **REVIEW**: `destination is in another
working copy of the same repository: <folder>`, `kind`
`destination_in_another_checkout` in `--format json`, exit code 0 like every
other REVIEW.

`--to` and `--select` name the path themselves, so they stay allowed and print
one warning line instead (`Warning: another working copy of the same repository
(<checkout root>); undo reverses the move`); `--to --format json` adds one
`checkout` object inside `organize_to`. The comparison is the git common
directory, so a submodule or a separate clone of the same repository is a
different repository and is unaffected.

### Repository policy (`.kaseifu.toml`)

A repository can pin a placement decision in a file committed next to its code.
kaseifu reads the nearest `.kaseifu.toml` at or above the file's directory (the
search stops at your home directory), and the first matching rule decides the
file before Discovery and before any model call:

```toml
[[rule]]
name = "site-owned-content"                       # optional label (default: rule #N)
match_glob = "content/{project}/sites/{site}/**"  # the whole path, relative to the policy root
destination = "sites/<site>/content/"             # <site> reads the capture of the same name
reason = "content filed under a site folder belongs to that site"
```

`?` matches one character, `*` anything but `/`, `**` anything including `/`,
`{name}` one path segment as a named capture, and `<name>` in `destination`
reads that capture (the braces are the pattern spelling only: a `{name}` in a
destination is refused instead of quietly becoming a directory name). Rules are
tried in file order and the first match wins.

The pattern must match the whole path, written relative to the directory that
holds the policy file: `content/{project}/**` covers everything under
`content/<project>/` and nothing outside it, so a file under `sites/` is never
matched by it. `match_contains` (one string or a list; every string must appear)
sees the same relative path - directory names and the file name, never the file
body. A rule hit skips Discovery and the classifier, so `organize` works in a
governed repository without an API key, and the report names the rule, its
pattern, the resolved destination and its reason (the `rule` object in
`--format json`).

When the site is not in the path - a project folder whose content belongs to one
site - name the project in the pattern and pin the destination instead:

```toml
[[rule]]
name = "hearing-blog-to-thch-vape"
match_glob = "content/cannabis-rescheduling-hearing-2026/**"
destination = "sites/thch-vape/content/"
reason = "this project is commissioned for thch-vape"
```

If the project is only recognisable from the document's own words, one rule can
opt in to reading the file: `match_text_contains` takes one literal string that
the text must contain. It is an extra condition, so the pattern (and any
`match_contains`) still has to match first, and a rule without the field reads
nothing at all:

```toml
[[rule]]
name = "hearing-blog-to-thch-vape"
match_glob = "content/cannabis-rescheduling-hearing-2026/**"
match_text_contains = "commissioned for thch-vape"
destination = "sites/thch-vape/content/"
reason = "this project is commissioned for thch-vape"
```

The text condition is deliberately narrow. It applies to UTF-8 plain text and
Markdown only (`.txt`, `.md`, `.markdown`); PDF, images and video are not read,
and OCR is not involved. The comparison is a case-sensitive literal substring -
no trimming, case folding or Unicode normalisation. A file it cannot read (an
unsupported format, an unreadable file, one larger than 1 MiB, an empty one)
means the rule does not match: it never falls back to the pattern alone, and the
next rule is tried. The file is read at most once per decision, and the text is
never printed, logged or reported - the output still shows the rule, its pattern,
the destination and the `reason` you wrote, so say in `reason` that the content
condition is what decides it. A kaseifu that predates this field refuses a policy
that uses it (unknown key) and moves nothing, so upgrade every machine that runs
against the repository before committing the rule.

Everything a rule may do stays bounded like a classifier move: the destination
must already exist, must not be a folder kaseifu never moves into
(`~/Library/**`, caches, system trees) and must not already hold a file with that
name. A destination written as an absolute path, or with a `.` or `..` element,
is rejected when the policy is read: the run fails (exit 1) naming the policy
file and the rule, and nothing moves. A destination that resolves outside the
workspace that holds the policy file - through a symbolic link - is planned as
REVIEW instead. A broken policy file is an error that names the file and the rule
and moves nothing, `--to` and `--select` still win over a rule, `classify` and
`inspect` remain classifier views, and kaseifu never writes, creates or reformats
`.kaseifu.toml`.

### Label a file or folder (AI naming)

Propose a content-based name, and apply it on request:

```bash
kaseifu label ~/Desktop/report.pdf            # dry run: print the proposal
kaseifu label ~/Desktop/report.pdf --execute  # rename it (journaled, undoable)
kaseifu label ~/Documents/untitled-folder     # a folder, named from its contents
kaseifu label ~/Pictures/inbox --recursive    # everything inside it, one preview
```

The previous `rename` spelling still works as a hidden alias.

The name comes from the rule you pick, and the rule's variables come from the
file itself: the on-device model supplies the title and category, the file
supplies size, extension, parent directory and dates, and images and videos
also get scene labels from on-device Vision (images directly, videos through a
few representative frames). Rules are the built-in presets `P01`-`P12` or your
own template:

```bash
kaseifu label ~/Desktop/report.pdf --patterns
kaseifu label ~/Desktop/report.pdf --pattern date-category-title
kaseifu label ~/Desktop/report.pdf --template "{date}_{title}"
kaseifu label ~/Desktop/report.pdf --pattern prefix-title --prefix WORK
```

Presets are stored in the same SQLite database as the journal, so no new
configuration file appears:

```bash
kaseifu label --save-preset work --pattern prefix-title --prefix WORK
kaseifu label ~/Desktop/report.pdf --preset work
kaseifu label --set-default work     # later renames need no flags
kaseifu label --patterns             # builtins plus stored presets
kaseifu label --delete-preset work
```

Behaviour worth knowing:

- **Documents, images, videos and folders.** Documents are txt, md, pdf and
  html; images are jpg, jpeg, png, heic, heif, tif, tiff and webp; videos are
  mp4, mov, m4v, 3gp and 3g2; folders are any directory kaseifu may rename.
  Other types are refused with the reason.
- **Folders are named from what is inside them.** kaseifu reads the folder's own
  children (names, file types, and the bounded text of up to three document
  children) and names the collection from that: `新しいフォルダ/` with invoices,
  a contract and a payment sheet becomes `請求・契約関連書類/`. The folder's
  current name is the string being replaced, so it is not sent to the model as
  evidence. The read is bounded: at most 200 entries are read, at most 12 file
  names and 8 folder names reach the model, and the reading never recurses into
  a child folder (a grandchild is never opened). An empty folder (or one with
  nothing but system files) and a folder whose contents share no theme are
  reported as `status: held` with the reason instead of being renamed after a
  guess.
- **Folders kaseifu refuses to touch.** The volume root, the system trees
  themselves (`/System`, `/usr`, `/tmp`, ...), the home directory, the working
  directory (and their ancestors), app bundles (`Foo.app`,
  `Photos.photoslibrary`), anything inside the macOS Library tree, OS areas
  (trash, Spotlight index), cache and temporary areas, and hidden folders.
  A folder *inside* a system tree stays renameable, so a scratch folder under
  `/tmp` or `$TMPDIR` works.
- **Images are described on device.** Apple Vision labels the scene (`outdoor`,
  `moon`, ...) and the model turns those into the title, so `IMG_1234.png` can
  become `2026-10-14_夜空の月.png`. The image is opened read-only and never
  modified.
- **Videos are sampled, not decoded.** AVFoundation reads the container's own
  metadata (duration, resolution, frame rate, recording date) and extracts
  3-5 representative frames, chosen by length (10% to 90% of the clip); each
  frame is classified with the same Vision recipe and the labels are merged.
  The video is opened read-only, is never re-encoded and no frame is written
  to disk. Videos whose frames cannot be perceived (unreadable containers,
  audio-only files) are reported as `status: held` with the reason instead of
  being renamed after a guess.
- **Dates.** Images prefer the EXIF capture time (the Spotlight EXIF value,
  then the EXIF inside the file); videos prefer the container's own recording
  date; documents prefer the creation time, then the modification time, then a
  date found in the text; folders use their own creation and modification times
  (a folder has neither a capture time nor a text body). `--date-format` picks
  the rendering, and the display reports `date_source` so you can see which one
  was used (`now` means the last resort was used, and is reported as such).
- **Missing values hold the proposal back.** A rule whose required variable is
  empty, a name collision, a dangerous name (`/`, `..`, an extension change) or
  a document that looks like a prompt-injection payload is reported as
  `status: held` with a reason; nothing is silently repaired or invented.
- **Names stay shell friendly.** The stem is cut to 80 characters at a word
  boundary, whitespace runs become `_`, and the extension never changes.
- **A whole folder at once (`--recursive`).** `kaseifu label <folder>
  --recursive` renames what is inside the folder instead of the folder itself:
  at most three levels deep and at most 50 targets, one numbered line each,
  with the proposal, conflict and held counts above them. Two items that would
  write the same name (including two names that differ only in case, which on
  the default macOS volume is one file) are both held, so a batch never
  half-writes a name. Ready items are applied children first, because renaming
  a folder moves everything inside it, and those rows undo in the reverse
  order. The run says what it could not do: `bounded:` appears when the tree
  held more targets than the cap, and a target kaseifu refuses is one `held`
  line instead of a failed run. On a terminal `--execute` asks
  `Apply changes? [y/N]` first (`--yes` skips the question, and a run without a
  terminal never asks, so a pipeline cannot hang).
- **Journal and undo.** An executed rename is one journal row, and
  `kaseifu undo` reverses it exactly like an organize move. That includes a
  folder rename (the folder and its children move back under the old name) and
  the case where a folder was renamed around child files: undo always reverses
  the newest operation first, so a parent folder is renamed back before any row
  recorded under its old name is reached, and those rows resolve again. kaseifu
  never rewrites journal rows; when a recorded path cannot be found and no row
  explains where it went (a rename done by another tool, or an interrupted
  operation), the undo refuses with that path and changes nothing.
- **No model, no rename.** Without Apple Intelligence the command exits with
  `model unavailable: ...`; it never falls back to another model.
- `--format json` (with or without `--execute`) prints one object: `target`,
  `current_name`, `pattern`, `proposal`, `date_source`, `status`, `reason`,
  `operation_id`, `perception` for images and videos (the labels, or why they
  are missing; still images also carry bounded `text` read from print inside
  the picture, withheld with a reason when it looks like an instruction),
  `video` for videos (the measured metadata and the frame count),
  and `directory` for folders (the entry counts, whether the read hit its cap,
  and the file type distribution). A `--recursive` batch prints one object with
  `status`, `target`, `proposals`, `conflicts`, `held`, `noop`, `truncated`,
  `applied`, `undo_last` and `items`, where each item reuses the single-target
  key names. `undo --format json` prints one object (`restored`, `failures`,
  `status`, `pending_warning`). `watch --format json` prints one JSON object per
  line (the stream never ends, so there is no wrapping array). JSON goes to
  stdout and diagnostics to stderr, so piping stdout through a JSON parser
  never sees warning text.

### Undo

Restore the most recent move:

```bash
kaseifu undo
```

Restore the last N moves:

```bash
kaseifu undo --last 3
```

`--last N` counts the newest rows, whatever they belong to. A rename batch
prints its own id when it applies (`batch: kaseifu undo --batch <id>`), and
`undo --batch <id>` reverses exactly that batch's moves newest-first, leaving
later single renames alone.

The journal lives at `~/Library/Application Support/kaseifu/kaseifu.db`
(absolute, independent of the working directory; `doctor` prints the resolved
path). If a move was interrupted before its result could be written — for
example killed between the rename and the journal update — the journal keeps
a `pending` row: `undo` reports it before restoring, and `doctor` shows the
count with the age and the current location of each pending file. Pending
rows are never repaired, deleted or undone automatically: the journal cannot
tell an interrupted move apart from one still in flight, so only you can
judge the on-disk state. The old CWD-relative journal (`./data/kaseifu.db`,
used by earlier builds) is not migrated or deleted; `doctor` reports it when
it is still there.

### Watch

Watch directories and automatically organize new or changed files. Dry run by default.

```bash
kaseifu watch --path ~/Downloads --path ~/Desktop
```

Pass `--execute` to actually move files:

```bash
kaseifu watch --path ~/Downloads --execute
```

Events are filtered, debounced, deduplicated, and stability-checked before the pipeline runs.

### Setup

Interactive first-time configuration. General settings go to
`~/Library/Application Support/kaseifu/config.toml`, the API key goes to
the macOS Keychain (never to a file, never to shell history):

```bash
kaseifu setup
```

In `env` mode the Keychain step is skipped and setup points at `.env`
instead (see "API key source" below).

### Auth

Manage the stored API key:

```bash
kaseifu auth set-key      # read the key interactively, store it in the Keychain
kaseifu auth status       # show whether a key is stored (never the key itself)
kaseifu auth remove-key   # delete the stored key (asks first)
```

`auth status` also reports where the key resolved (`Source: env` / `.env` /
`keychain` / `not configured`) and the effective `KASEIFU_KEY_SOURCE` mode.
The same source appears in `doctor` as the `API Key` check. In `env` mode
these commands are fast and never trigger a Keychain approval dialog,
because the Keychain is not consulted at all in that mode.

### Config

Show or update general settings (the API key cannot be set this way):

```bash
kaseifu config show
kaseifu config set jev.model jev-latest
kaseifu config set jev.endpoint [REDACTED]
kaseifu config set language ja
kaseifu config set discovery.roots /Volumes/Archive
kaseifu config set discovery.roots "/Volumes/Archive,/Users/shared"
kaseifu config set discovery.roots ""        # back to the home directory
```

The rename response language defaults to English (`en`). Set it to another
language tag (for example `ja`) with `kaseifu config set language <tag>`;
`kaseifu config show` prints the effective value.

`[discovery] roots` is the persistent Discovery scope. `watch` searches those
directories instead of your home directory, which is how an external volume or
a shared folder becomes a permanent part of the search without a flag. The
value is one absolute directory or a comma-separated list of them, an empty
value clears it, and a directory that does not exist is not an error (an
external volume is often not mounted). Precedence, highest first:

1. `--roots DIR` on the `watch` command line (this run only)
2. `[discovery] roots` in `~/Library/Application Support/kaseifu/config.toml`
3. your home directory (the default; nothing changes when the key is unset)

Another volume is never searched unless it is named here or on the command
line. `organize`, `classify`, `select` and the diagnostic `discover` keep
taking `--roots` for a single run, and their default scope is unchanged.

A hand-written file uses the same shape:

```toml
[discovery]
roots = ["/Volumes/Archive", "/Users/shared"]
```

### Doctor

Diagnose configuration and environment without touching the network:

```bash
kaseifu doctor
```

Add `--check-connection` to also probe endpoint reachability. The first line
is the verdict (`Ready: yes`, or `Ready: no (N check(s) failed: ...)`), and
every `FAIL` row names the next action, e.g. `(next: kaseifu setup)` or
`(next: kaseifu completions zsh --install)`, so a failure is never a dead
end. The `API Key` check reports the resolved source
(`provided via environment (JEV_API_KEY)` / `provided via .env` /
`resolved from macOS Keychain` / a clear failure when nothing is configured).
The `Journal` check prints the resolved journal path, the number of recorded
operations and any `pending` rows (with the current state of the files they
name); `Legacy Journal` reports a leftover `./data/kaseifu.db` from an older
build together with its recorded operation count — `0 operation(s) recorded;
safe to delete` means the file holds nothing, anything else may be undo
history. Both checks are read-only: `doctor` never creates, modifies or
deletes a journal (the old one is reported, never migrated).

### Uninstall

Remove what kaseifu installed. The default is a dry run: it lists every
target with its size and deletes nothing.

```bash
kaseifu uninstall
kaseifu uninstall --execute
```

`--execute` deletes the zsh completion script. The user configuration and the
journal are kept unless `--purge` is passed; purging the journal deletes the
undo history with it, so the command says so before anything happens. The API
key in the macOS Keychain is kept unless `--remove-key` (or `--purge`) is
passed, which asks for confirmation (`--yes` skips the prompt). In `env` mode
the Keychain is never read or deleted:

```bash
kaseifu uninstall --purge --execute
kaseifu uninstall --remove-key --yes
```

An old `./data/kaseifu.db` in the current directory is only deleted by
`--execute --purge`, and only when it can be read as a journal; journals in
other directories are never touched. Files kaseifu moved are out of scope
(restore them with `kaseifu undo` first), and the `kaseifu` command itself is
left in place: remove it with `cargo uninstall kaseifu`, which also stops the
completion script from being regenerated on the next run. `--format json`
prints the same target list as structured output.

### Debug

Enable debug output with the `KASEIFU_DEBUG` environment variable:

```bash
KASEIFU_DEBUG=1 kaseifu classify ~/Desktop/example.pdf
```

### Shell completion

Print the zsh completion script (stdout only — nothing is written):

```bash
kaseifu completions zsh
```

Install it into the first writable completion directory:

```bash
kaseifu completions zsh --install
```

The target directory is detected in this order; every candidate must already
exist and be writable:

1. `--dir <PATH>`
2. `KASEIFU_COMPLETION_DIR`
3. `/opt/homebrew/share/zsh/site-functions`
4. `/usr/local/share/zsh/site-functions`
5. `~/.zprezto/modules/completion/external/src`
6. `${XDG_DATA_HOME:-~/.local/share}/zsh/site-functions`
7. `~/.zsh/completions`

No `.zshrc` change is required: the Homebrew and Prezto directories are
already on `fpath` on those setups, and the file is named `_kaseifu` so
`compinit` picks it up. `--dir` and `KASEIFU_COMPLETION_DIR` are used as
given: when they cannot be written to, the command fails instead of silently
falling back. `--install` supports zsh only.

After upgrading kaseifu, the installed script is regenerated automatically the
next time any command runs when the file is missing or still carries an older
version marker. Every failure (no directory, no permission, concurrent write)
is ignored so the command you ran is not affected, and `KASEIFU_NO_COMPLETION_UPDATE`
(non-empty) turns the automatic update off. `kaseifu doctor` reports the state
as `installed`, `stale`, or `missing` together with the directory it refers to.

Verify a generated script before installing it:

```bash
kaseifu completions zsh > /tmp/_kaseifu
zsh -n /tmp/_kaseifu
```

Other shells (`bash`, `fish`, `elvish`, `powershell`) can be printed as well.
Only the zsh script is installed, and only the zsh script hides the
debug-only `discover` command: `clap_complete` renders hidden subcommands in
every shell it supports (upstream
[clap-rs/clap#1335](https://github.com/clap-rs/clap/issues/1335)), so kaseifu
removes them from the zsh output after generation.

### Agent skill file

kaseifu ships an agent skill: the one file an agent in another repository reads
to call kaseifu (classify first, move only with `--execute`, parse with
`--format json`). It is embedded in the binary, and `kaseifu skill` places it
and compares copies with it:

```bash
kaseifu skill install --to .                                 # preview: writes nothing
kaseifu skill install --to . --write                         # place .github/skills/kaseifu/SKILL.md
kaseifu skill install --to . --write --force                 # replace a copy that was edited
kaseifu skill check --path .github/skills/kaseifu/SKILL.md   # match = 0, stale = 1, no file = 3
kaseifu skill install --scan ~/Code --write                  # every repository below that holds a copy
```

`--write` creates the `.github/skills/kaseifu` directory chain. A copy that
differs from the embedded skill is refused unless `--force` asks for the
replacement, so an edited copy is never overwritten by accident. `--scan` walks
the directory lexically, skips `.git`, never follows a symbolic link, stops six
directories below the scanned one (which reaches `.delta/worktrees/<id>/<repo>`),
and only touches repositories that already hold a copy; a new repository is
`--to`. All three verbs answer `--format json` as well.

One CI step keeps a copy honest:

```yaml
- run: kaseifu skill check --path .github/skills/kaseifu/SKILL.md
```

The exit code is the report that step reads: 0 when the copy matches, 1 when it
is stale (refresh it with `--write --force`), and 3 when there is no file at that
path at all - "this repository never had a copy" is a different repair from
"this copy must be refreshed", and a CI step can tell them apart without
reading the text.

The canonical file is `src/skill/kaseifu/SKILL.md` in this repository (embedded
with `include_str!`), and the repository's own copy at
`.github/skills/kaseifu/SKILL.md` is kept byte-identical by a test. Refresh a
copy with the binary instead of editing it by hand.

## Configuration

Settings resolve in this order: CLI flags (`--jev-endpoint`, `--jev-model`)
win over environment variables, which win over the user configuration file
plus Keychain, which win over application defaults. The legacy
`JEV_API_BASE_URL` variable still works as a fallback for `JEV_API_URL`.

### API key source (`KASEIFU_KEY_SOURCE`)

The API key is resolved from exactly one place per invocation:

| `KASEIFU_KEY_SOURCE` | Key comes from | Notes |
|---|---|---|
| `auto` | `JEV_API_KEY` (environment or `.env`) first, then the macOS Keychain | Default for release builds |
| `env` | `JEV_API_KEY` (environment or `.env`) only | Default for debug builds; the Keychain is never read or written |
| `keychain` | the macOS Keychain only | `JEV_API_KEY` is ignored; for verifying the Keychain path |

The variable is read from the process environment first, then from the
project-local `.env`; unknown values are rejected with an error. In `env`
mode `setup`, `auth set-key` and `auth remove-key` do not touch the
Keychain and instead explain that development uses `JEV_API_KEY` in `.env`
or the environment (register the Keychain entry with the release-build
kaseifu, or with `KASEIFU_KEY_SOURCE=auto kaseifu setup`).

Commands that call Jev (`classify`, `organize`, `watch`) resolve the key
first. When nothing is configured and stdin is a terminal, they prompt for
it with hidden input and store it where the mode keeps keys: the macOS
Keychain for `auto`/`keychain`, the project-local `.env` for `env` (created
with mode 0600 when missing, an existing `JEV_API_KEY=` line is replaced and
every other line is kept). In `env` mode the Keychain is still never read or
written. Without a terminal the command fails with the usual
"no API key configured" error and names the commands that need no key
(`inspect`, `doctor`) plus `kaseifu setup`. The key value is never printed,
logged or put into JSON, and an empty or interrupted entry stores nothing.
`watch` asks before it starts watching, never while it runs.

| Setting | Default | Description |

| Setting | Default | Description |
|---|---|---|
| `jev.endpoint` | `https://api.typesafe.ai/v1/systemone` | Jev API endpoint (base or full URL) |
| `jev.model` | `jev-latest` | Model alias sent to the API |
| `classifier.thresholds.auto_move_confidence` | 0.85 | Minimum confidence for automatic moves |
| `classifier.thresholds.auto_move_margin` | 0.40 | Minimum margin over second-best candidate |
| `classifier.thresholds.review_confidence` | 0.60 | Below this, the file is left in place |
| `operations.dry_run` | `true` | **Inactive** — accepted so existing files keep loading; moves are controlled by `--execute` |
| `operations.enable_undo` | `true` | **Inactive** — every executed move is journaled and undoable regardless |

The two `operations.*` settings are accepted for compatibility but have no
effect: `organize` and `watch` move files only with `--execute`, and every
executed move is journaled so `undo` can reverse it. `config show` marks both
keys as inactive (`inactive_settings` in `--format json`).

Developer setup (`.env` files, environment variables, local builds, tests,
CI, API mocks, resolution order) lives in `documents/development.md`.

## Project structure

```
src/
├── main.rs              # CLI entry point (clap)
├── lib.rs               # Library root
├── auth/                # Keychain access + interactive prompts (v3.3)
├── benchmark/           # TREC related-document harness + Phase 9 measurements (kaseifu-bench)
├── completion/          # zsh completion generation + installation
├── config/              # User TOML + resolution order (v3.3)
├── doctor.rs            # Environment diagnostics (v3.3)
├── context/             # FileContext builder (Phase 1)
├── normalize/           # Normalization layer (Phase 2)
├── discovery/           # Candidate discovery (Phase 3)
├── classifier/          # Jev integration + pipeline (Phase 4)
├── models/              # Shared data types
├── operations/          # Organize, plan, move, undo (Phase 5)
├── policy/              # Auto/review/refuse decisions
├── platform/            # macOS-specific code (FSEvents)
├── rename/              # Naming rules, document + image + video + folder + batch
├── repo_policy/         # Repository policy rules (.kaseifu.toml)
├── semantic/            # Foundation Models bridge + semantic provider (Phase 0-2)
├── skill/               # Embedded agent skill (SKILL.md) + install/check/scan
├── storage/             # SQLite history + cache
└── watch/               # FSEvents watcher + coordinator (Phase 6)

swift/
└── kaseifu_fm_bridge.swift  # C ABI bridge to Apple Foundation Models (build.rs)

config/
└── default.toml         # Built-in defaults (documentation; not read at runtime)

schemas/
├── file-context-v1.json
├── candidate-destination-v1.json
├── jev-decision-v1.json
└── fm-rename-v1.json    # Rust <-> Swift Foundation Models contract

documents/
├── ARCHITECTURE.md
├── JEV.md
├── MACOS.md
├── benchmark-environment.md   # Guest VM setup + how to run the TREC benchmark
├── development.md
└── design/              # Per-phase design documents
```

The Foundation Models bridge (the AI rename foundation, phases 0-2) is compiled
by `build.rs` when the machine has a Swift compiler and a macOS 26 SDK; it is
weak-linked, so the binary still starts on older systems and answers with an
explicit `unavailable: <reason>` instead of falling back to another model.
Without a Swift toolchain (or on an SDK where `import FoundationModels`
fails to typecheck) the build falls back to a Rust stub with the same C ABI
that reports `unavailable: foundation-models-sdk-missing` /
`swift-toolchain-missing`. Command Line Tools alone are a separate case:
their SDK typechecks that import, but the `@Generable` macro plugin ships
only with Xcode, so the bridge fails to compile (tracked as
`documents/plans/dev/issues/open/20261016-open-build-rs-sdk-probe.md`).
Because the bridge uses the OS Swift concurrency runtime, the binary requires
macOS 12.0 or later. To see what the bridge answers on this machine:

```bash
cargo run --example fm_bridge_smoke
```

Real inference runs there only with Apple Intelligence enabled; the test suite
stays model-independent (`cargo test --test v090_fm_bridge_test -- --ignored`
runs the inference path manually).

The TREC evaluation harness is a separate research binary (`kaseifu-bench`) that
measures related-document selection against the official Robust04 qrels. It is
not part of the user workflow:

```bash
cargo build --release --bin kaseifu-bench
./target/release/kaseifu-bench --help
```

The document corpus comes from NIST (the qrels are public). When a dataset is
missing the harness stops and says so; it never fabricates or substitutes data,
and it only ever reads the corpus.

The 100-input pilot that compares methods on this harness is charted in
[TREC benchmark pilot](#trec-benchmark-pilot).

The same binary carries the Phase 9 measurements (`kaseifu-bench perf`): the
FFI round trip, one generation per call with and without a reused inference
session, whether reuse bleeds one file into the next, folder sampling cost, a
video's perception cost, and the peak resident set size. It is a research
command: it needs Apple Intelligence, it writes only to a temporary directory
that it removes, and it never touches your files.

```bash
cargo build --release --bin kaseifu-bench
./target/release/kaseifu-bench perf --generations 5
./target/release/kaseifu-bench perf --generations 5 --reuse-session --bleed
./target/release/kaseifu-bench perf --video ~/Movies/clip.mov
```

## TREC benchmark pilot

How the guest VM is built, how the index is verified, and how the comparison is
run: [documents/benchmark-environment.md](documents/benchmark-environment.md).

The first chart compares related-document ranking by Hit@1: the share of
evaluated inputs whose top pick is a judged-relevant document. The six systems
ran on the same **condition-A** workspace — one flat directory with the
document's `DOCNO` as the file name — over the 100-input, seed-42 qrels-derived
D2D pilot at candidate depth `K = 100`; Spotlight and the Jev rerank used the
top 20 candidates.

The four-condition scatter matrix also covers a 100-directory layout (B, D) and
opaque file names (C, D). Every system was measured on A–D after the guest index
was rebuilt, behind a readiness gate that passed on all four conditions:
`check-index --samples 100` reported `ready=true` with 100/100 name and 100/100
content probes and no reasons, and `verify-scatter` checked all 528,155 files per
condition with zero missing, size, digest, mtime, filename or extra-file
mismatches. BM25, TF-IDF and Random produced byte-identical candidate sets on
all four conditions, Spotlight stayed within its ±0.02 ordering noise, and
Kaseifu Discovery's coverage fell from 0.24 with `DOCNO` names to 0.00 with
opaque names (Hit@1 was 0.00 in every condition); those runs used the file name
and metadata terms, which is no longer the product default. Jev answered `NONE`
on every eligible input under opaque names, and BM25 stayed the stronger reranker
of the frozen Spotlight list in all four conditions. The guest volume expansion
the B–D work relied on was authorized in advance, which the owner confirmed on
2026-12-02 (the aggregate report's section 3.1 records when the repository alone
could not settle it). The table below is a condition-A result, not an A–D average.
See the [aggregate report](documents/plans/dev/20261128-trec-pilot-condition-a-results.md)
for the gates, the per-K comparison, the A–D matrix and the measured costs.

![Horizontal bar chart of Hit@1 on the TREC Robust04-derived D2D pilot: BM25 44%, TF-IDF 40%, Spotlight 16%, Kaseifu Discovery with body terms 14%, Random 0%, Kaseifu Discovery with file name and metadata terms 0%, and Jev with body rerank 0%.](assets/trec-pilot-hit1.svg)

Each bar is the share of the 100 inputs whose first result was a known
qrels-derived positive. Kaseifu Discovery appears twice: with the standardized
body-term rule it found a known positive first on 14 inputs, and with file name
and metadata terms it found none (Candidate Hit@100 was also 0, with candidates
returned for 24 inputs and none for 76). Both arms pin one rule each, chosen on
the command line. The product default is now the body rule *with* the file name
and metadata fallback (see [Discovery query terms](#discovery-query-terms)) and
was measured separately afterwards: with no flag it found a known positive first
on 14 of 100 condition-A inputs (Hit@1 0.14), returned candidates for 25 and
none for 75, and built its query from the target's body on all 100 inputs. B, C
and D measure 0.12, 0.13 and 0.13 with the same coverage; the aggregate report's
[section 17](documents/plans/dev/20261128-trec-pilot-condition-a-results.md#17-issue-44-the-product-default-discovery-measurement-on-ad-2026-12-02-third-round)
has all four rows. This is a Discovery-stage result, not a test of Kaseifu's
full destination decision.

| Method | Hit@1 | Percent | Information source |
|---|---:|---:|---|
| BM25 | 0.44 | 44% | Input and corpus body text |
| TF-IDF | 0.40 | 40% | Input and corpus body text (cosine similarity) |
| Spotlight | 0.16 | 16% | Body terms against the Spotlight index |
| Kaseifu Discovery (body terms) | 0.14 | 14% | `<TEXT>` body terms under the #51 rule only (no fallback), over Spotlight candidates |
| Random | 0.00 | 0% | One seeded draw; no text |
| Kaseifu Discovery (file name and metadata terms) | 0.00 | 0% | File name and metadata terms only, over Spotlight candidates |
| Jev | 0.00 | 0% | Target `<TEXT>` body; reranks the Spotlight top-20 candidates |

- **Sample:** 100 inputs from the frozen D2D manifest, seed 42, candidate depth
  `K = 100`. Ground truth is qrels-derived positive judgments; unjudged
  documents are not counted as negative.
- **Information sources differ** (table, right column): BM25 and TF-IDF read
  corpus bodies, Spotlight queries its own full-text index, Kaseifu Discovery's
  two rows read either file names and metadata or the target's body, and Jev
  reranks a Spotlight candidate set. These are end-to-end pipeline results, not
  retrieval quality under equal information, and this is an exploratory pilot,
  not full-population performance. BM25 and TF-IDF read body text only and
  Random draws without text, so all three produced byte-identical candidate sets
  across the four A–D scatter conditions (verified by sidecar hash); only
  condition A is charted.
- **Jev eligibility:** 71 of 100 inputs have a non-empty Spotlight top-20
  candidate set; the other 29 are reported separately rather than dropped. The
  current-build runs on all four conditions made 284 requests, reported 752,383
  input tokens and $0.031600086 of spend against a $0.105249522 upper bound,
  with 0 failures and 0 requests without a body. Jev answered `NONE` on 65 of
  the 71 eligible inputs on A, 63 on B and all 71 on C and D. An earlier A/B
  pair used a 100-input denominator (189,286 and 189,329 tokens, $0.007950012
  and $0.007951818); the two conventions are not mixed in one figure.
- **Same-candidate comparison:** on the identical Spotlight top-20, BM25 scored
  Hit@1 0.23 on A, 0.21 on B, 0.23 on C and 0.24 on D, TF-IDF 0.17, 0.17, 0.18
  and 0.19, and Jev chose a relevant document in none of the four conditions. A
  perfect reranker of that list could reach 0.40/0.39/0.40/0.39. The option is
  `kaseifu-bench run --system bm25 --shortlist <sidecar>`; it is rejected for
  other systems.
- **Empty candidate sets:** the file-name path produced no candidate for 76 of
  100 inputs under `DOCNO` names (coverage 0.24) and for all 100 under opaque
  names (coverage 0.00); with body terms it produced none for 27 inputs under the
  unsanitized rule and 73 under the #51 rule, in every condition. Spotlight
  produced none for 29 inputs in every condition (coverage 0.71).

Candidate Hit@K shows how deep the first judged-relevant document sits; BM25 and
TF-IDF score every corpus document positive, so their top-K is a slice of the
whole corpus, while Jev can offer at most 20 candidates.

![Line chart of Candidate Hit@K at K = 1, 5, 10, 20, 50 and 100 on the condition-A pilot: BM25 44-93%, TF-IDF 40-84%, Spotlight 16-46%, Random and Kaseifu Discovery with default terms 0%, Jev 0-5%.](assets/trec-pilot-candidate-hitk.svg)

Each point is the share of inputs with at least one known positive in the first
K candidates. Higher values mean a positive appeared within a shorter candidate
list; this is Candidate Hit@K, not conventional Recall@K. Jev stops at K=20
because it receives at most 20 candidates.

Per-input latency on the same condition-A run, log scale. Latency was measured
at one corpus size only (528,155 documents) and on a 4-vCPU test VM; this is not
a scaling curve and the absolute values are environment-specific.

![Grouped horizontal bar chart on a log scale of mean and p95 per-input latency: random 4/7 ms, Kaseifu Discovery 228.8/265 ms, Jev 107.5/173 ms, TF-IDF 83.7/104 ms, Spotlight 491/1082 ms, BM25 1473/2463 ms.](assets/trec-pilot-latency.svg)

For each system, the two bars show mean and p95 time per input; lower is
faster. The log scale means equal visual distances represent ratios, not equal
millisecond increments. These measurements are from one 528,155-document corpus
on a 4-vCPU test VM, not a multi-size scaling comparison.

### Discovery query terms

The chart and table show Discovery twice, because issue #51 decided the rule for
building a Discovery query from the document's own `<TEXT>` body. Since
2026-12-02 that rule is the product standard, on the owner's instruction: a run
with no flag builds its query from the target document's own body when the body
yields terms, and from the file name and metadata when it does not. The rule
removes SGML markup and entity references, replacing each with a space; applies
NFKC and full lowercase; keeps non-ASCII words; drops English stopwords before
the cap; and takes the 20 most frequent remaining terms with ties broken by term
order. The body is read only for plain text and Markdown in UTF-8 up to 1 MiB; a
PDF, an image or any other format is not read, and a file that is missing,
unreadable, oversized or not UTF-8, or whose body yields no eligible word, gets
the file-name query instead.

The benchmark can still pin each rule alone: `--discovery-terms body-sanitized`
is the #51 rule with no fallback (the arm measured below), `--discovery-terms
body` is the unsanitized V1 rule of #47, and `--discovery-terms metadata` is the
file name and metadata rule the product used before 2026-12-02.

Measured on the frozen 100-input manifest, seed 42, candidate depth `K = 100`,
100 evaluated inputs in every cell. The flag rows pin one rule each on the
command line; the first row is the product default with no flag, measured on
2026-12-02:

| Discovery query | Hit@1 A / B / C / D | Coverage A / B / C / D | Inputs with no candidate |
|---|---|---|---|
| Product default (no flag: body first, file name and metadata as fallback) | 0.14 / 0.12 / 0.13 / 0.13 | 0.25 in every condition | 75 in every condition |
| File name and metadata (flag `--discovery-terms metadata`) | 0.00 / 0.00 / 0.00 / 0.00 | 0.24 / 0.24 / 0.00 / 0.00 | 76 / 76 / 100 / 100 |
| `<TEXT>` body, unsanitized (flag `--discovery-terms body`) | 0.15 / 0.16 / 0.17 / 0.17 | 0.73 in every condition | 27 in every condition |
| `<TEXT>` body, #51 rule (flag `--discovery-terms body-sanitized`) | 0.14 / 0.12 / 0.13 / 0.14 | 0.27 in every condition | 73 in every condition |
| TF-IDF over the full corpus | 0.40 in every condition | 1.00 in every condition | 0 |

- **Body terms are what produce a first hit.** Against the file-name path the
  unsanitized body rule gained a top-1 hit on 15 inputs on A and lost none,
  lifting coverage from 24 to 73 inputs. That is the largest single move in the
  pilot.
- **The #51 rule trades coverage for precision.** Its covered inputs are a strict
  subset of the unsanitized rule's (27 against 73). On A it still produced 14
  top-1 hits: 7 on inputs `body` also hit and 7 on inputs `body` missed. The two
  body rules are therefore close on Hit@1 while differing sharply in how often
  they return anything.
- **Layout barely moves body-term results.** Hit@1 varies by 0.02–0.03 across
  A–D and coverage is identical, which is expected when the query comes from the
  body rather than the name or the layout. That variation is not separated from
  index and run noise, so no layout effect is claimed.
- **The product default was measured separately.** On 2026-12-02, with no flag,
  it recorded the target's body as its query source on all 100 inputs in every
  condition, 20 terms per input and no empty query. It returned a candidate for
  25 inputs and none for 75, with Hit@1 0.14 on A and 0.12, 0.13, 0.13 on B, C
  and D. It is not a re-measurement of either body arm: the product reads the
  whole file as UTF-8 text, while the pinned arms read only the `<TEXT>`
  section, so its queries carry document-number-like tokens and its coverage is
  0.25 rather than 0.27 or 0.73. Condition A's Spotlight index is missing 6,426
  of 528,155 path entries (aggregate report section 15.9), so A's rows here are
  a lower bound; B, C and D are complete.
- **The 50-input subset overstated both body rules.** The same arms scored 0.20
  and 0.22 on the fixed first-50 subset, against 0.15 and 0.14 on all 100
  inputs. The subset stays in the aggregate report as the protocol's calibration
  subset, not as a headline result.

The full tables with per-K thresholds, latency and per-input contingencies are in
the [aggregate report](documents/plans/dev/20261128-trec-pilot-condition-a-results.md)
(sections 14.3, 14.12 and 17). In the tables written before 2026-12-02 and in
the chart labels above, "default" means the file name and metadata rule, which
is not the default any more; section 17 is the measurement of the default that
ships.

## Safety

- **Dry run by default.** Nothing moves unless you pass `--execute`.
- **Validated candidates only.** Jev chooses from directories the local app discovered — it cannot invent destinations.
- **Journaled moves.** Every executed move is recorded in a SQLite database.
- **Undo.** Reverse any move with `kaseifu undo`.
- **Collision detection.** If a file already exists at the destination, the move is refused and flagged for review.
- **Model attribution.** File meaning and attributes (including who or what is pictured) come from Apple's on-device model and the Jev classifier. This tool does not restrict what those models may describe: it validates only the shape of their answers, and nothing moves without review.

## Development stages

All six phases are implemented:

| Phase | Status | Description |
|---|---|---|
| 1 — Observe | ✅ | FileContext generation from filesystem + Spotlight |
| 2 — Normalize | ✅ | Noise filtering, representation unification |
| 3 — Discover | ✅ | Spotlight-based candidate discovery |
| 4 — Jev | ✅ | Semantic classification with validated candidates |
| 5 — Execute | ✅ | Transactional move, journal, undo |
| 6 — Automate | ✅ | FSEvents watcher with debounce, dedup, stability check |

## Code quality

One script runs every quality check, locally and in CI
(`.github/workflows/rust-quality.yml`, macOS runner):

```bash
bash scripts/quality_check.sh
```

| Check | Command | CI gate |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | 1+ violation fails |
| Lint | `cargo clippy --all-targets --all-features -- -D warnings` | 1+ warning fails |
| Tests | `cargo test --all-targets --all-features` | 1 failure fails |
| Complexity | `rust-code-analysis-cli 0.0.25` + `scripts/complexity_report.py` | new/changed fn CC 16+ fails |
| Coverage | `cargo-llvm-cov 0.9.1 --summary-only` | report-only (current line coverage ~71%) |

Complexity analyzer setup (pinned; `--locked` is required):

```bash
cargo install rust-code-analysis-cli --version 0.0.25 --locked
cargo install cargo-llvm-cov --version 0.9.1 --locked
```

Quality policy (project-local thresholds, not official Rust limits):

- CC 1–10 Normal, 11–15 Review (warning), 16+ Refactor.
- Existing high-CC functions are tracked in `reports/quality/baseline.json`
  and never fail CI by themselves; only **new** functions with CC 16+ or
  **worsening** to CC 16+ fail.
- Cognitive complexity, function length, and coverage are
  measured as warnings/reports only (staged rollout).
- Nesting depth is not measurable with the adopted analyzer
  (its metric set has no depth output), so no depth gate is enforced.
- Unmeasurable functions are excluded from statistics — never counted as CC 0.
- No live Jev API key is needed for quality checks; tests use mocks.

Refreshing the reviewed baseline after intentional refactoring:

```bash
bash scripts/quality_check.sh
python3 scripts/complexity_report.py baseline \
  --current reports/quality/complexity.json \
  --out reports/quality/baseline.json
```

Reports land in `reports/quality/` (git-ignored except `baseline.json`)
and are uploaded as CI artifacts.

## License

MIT

---

*Hero artwork: [aahub.org](https://aahub.org)*
