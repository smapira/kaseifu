# Usage

One section per task: what the command is for, an example, and the caveats that
change the outcome. Exhaustive options, defaults, exit codes and JSON shapes are
in the [CLI reference](../reference/cli.md).

[Back to the README](../../README.md) · [Guides](README.md) · [Configuration](configuration.md)

## Inspect a file

Print the context the pipeline builds for a file — the read-only view of what
Discovery and the classifier will see.

```bash
kaseifu inspect ~/Desktop/example.pdf
```

No key, no network, no change on disk. → [options](../reference/cli/inspect.md)

## Classify a file (dry run)

Run the whole decision — observe, normalize, discover, Jev — and print the
decision without moving anything.

```bash
kaseifu classify ~/Desktop/example.pdf
kaseifu classify ~/Desktop/example.pdf --explain
```

`classify` and `organize` take one regular file; a folder is refused before the
policy, the key and the journal are touched. `--explain` adds the confidence, the
margin and the effective thresholds, and says how much more confidence a move
would have needed when the verdict lands just below the auto-move thresholds.
`--keywords KEY` (repeatable, several values per occurrence) adds your words to
the material sent to Jev — never to the Spotlight search, so the candidate list
does not change — and the report shows them. → [options](../reference/cli/classify.md)

## Organize a file

Same decision as `classify`, but it can execute the move. Dry run by default.

```bash
kaseifu organize ~/Desktop/example.pdf                  # prints what would happen
kaseifu organize ~/Desktop/example.pdf --execute        # moves it (journaled)
kaseifu organize ~/Desktop/example.pdf --execute --yes  # no confirmation
kaseifu organize ~/Desktop/example.pdf --format json
```

The JSON object carries `decision`, `policy`, `candidate_path`, `mode` and
`outcome`; the outcome says `would_move`, `moved`, `refused` or unplanned, with a
machine `kind` and a human `reason`. `--keywords` cannot be combined with
`--select` or `--to`, which never consult Jev.

A destination inside another working copy of the same repository is reported as
REVIEW — an automatic move would leave the file untracked in that checkout — with
`kind: destination_in_another_checkout` and exit code 0, like every REVIEW. The
comparison is the git common directory, so a submodule or a separate clone is a
different repository and is unaffected. → [options](../reference/cli/organize.md)

## Choose the destination yourself

Jev's answer is a suggestion. `--select` shows the discovered candidate folders
instead: each with its score and related-file count, and asks for a number.

```bash
kaseifu organize ~/Desktop/example.pdf --select
kaseifu organize ~/Desktop/example.pdf --select --execute --yes
```

Jev is never consulted in this flow, so it needs no API key and no network.
`q` or Ctrl+C cancels with nothing changed. The move is journaled as a human
decision: the plan is marked `[MANUAL]`, no classifier confidence is recorded, and
`undo` reverses it. Destinations that can never be used (`~/Library/**`, caches,
system trees) are not offered and are refused by the plan even if one arrives
another way. Without a terminal `--select` fails with guidance;
`--select --format json` prints the candidate list instead of prompting.

When you already know the destination, `--to <dir>` skips the menu entirely:

```bash
kaseifu organize ~/Desktop/example.pdf --to ~/Documents/Receipts --execute
```

The directory must exist and be outside the excluded shapes (and not the file's
own folder); a refusal names the reason and moves nothing.
→ [options](../reference/cli/organize.md)

## Move a file or a folder (no decision)

`organize` refuses folders on purpose. When the destination is already known,
`move` is the plain move — nothing is classified and no key is read.

```bash
kaseifu move ~/Desktop/spec --to ~/Documents/archive             # dry run
kaseifu move ~/Desktop/spec --to ~/Documents/archive --execute   # move it
kaseifu move ~/Desktop/a.txt ~/Desktop/b.txt --to ~/Documents/Inbox --create-dir --execute
```

The destination must exist unless `--create-dir` is passed, which creates it and
any missing parent after checking the never-a-destination rules on every level. A
collision is never overwritten, and a folder cannot move into its own subtree.
Several paths form one journal batch: each is reported on its own, one failure
does not roll the others back, and the run exits non-zero when any path failed. A
move across volumes copies the tree, verifies the copy (file count and bytes) and
only then removes the source. → [options](../reference/cli/move.md)

## Group a flat folder into the folders its files belong in

`cluster` takes the files sitting directly in one directory and files them into
the OS folder for their type, creating nothing unless asked.

```bash
kaseifu cluster ~/Desktop/misc                       # dry run
kaseifu cluster ~/Desktop/misc --execute             # file the files
kaseifu cluster ~/Desktop/misc --create-dir          # build type folders too
kaseifu cluster ~/Desktop/misc --create-dir --min 3 --max 12
kaseifu cluster ~/Desktop/misc --create-dir --by-type
kaseifu cluster ~/Desktop/misc --to ~/Archive        # one destination directory
kaseifu cluster ~/Desktop/misc --create-dir --in-place
```

The standard folder is `~/Pictures` for images, `~/Documents` for documents,
`~/Downloads` for archives, `~/Movies` for video and `~/Music` for audio. The
type folder is the extension and nothing else (`~/Pictures/png`), because the
standard folder already says what the files are. An extension the table does not
name is not turned into a `misc` bucket: the file goes flat into its standard
folder, and its extension still names a `--create-dir` group. A kind whose
standard folder does not exist is an error that names the path and asks for
`--create-dir`; nothing moves. A file already in the folder it would be filed
into is left there and listed as `already in the destination`. A leading `~` in
`<dir>` or `--to` means the home directory — for `cluster` only, because
expanding it in `move --to` or `organize --to` would change what an existing
script's argument means. Every created level is removed again by `undo --batch`.
→ [options](../reference/cli/cluster.md)

Dates can be used instead of types (`cluster --by-date`), which files a folder's
files into one `YYYY-MM-DD` folder per day, one level below the base, from each
file's date and leaves undated files in place with a reason.
→ [options](../reference/cli/cluster.md)

## Upload files and folders to Amazon S3

`upload` copies files and folders into a bucket and leaves the local copies
where they are. Nothing is classified, and the only key rule is
`<prefix>/<relative path>`: a folder keeps its own name.

```bash
kaseifu upload ~/Pictures/2024 --to s3://bkt/backup            # dry run, nothing sent
kaseifu upload ~/Pictures/2024 --to s3://bkt/backup --execute  # send it
kaseifu upload ~/Desktop/report.pdf --to s3://bkt/reports --execute
```

The dry run is the confirmation: it prints the bucket, the key, the size, the
content type and, when the flag or the environment gave one, the region, and it
reads no credential and sends nothing. Nothing is prompted.

An object that already exists is **not** replaced: each file is sent with
`If-None-Match: *`, so that one file fails and the others still go.
`--overwrite` replaces it, and a replaced object cannot be brought back.

Credentials come from the AWS default chain (environment variables, `~/.aws`
with `AWS_PROFILE`, SSO, an instance role). kaseifu never takes a key as a flag
and never prints one; when the chain finds none, the error names what to set and
nothing is sent. The region is `--region`, else `AWS_REGION` or
`AWS_DEFAULT_REGION`, else the one your AWS profile resolves when the transfer
starts (the report then states the region that run actually used).

Symbolic links are not followed and are reported as `skipped`; a folder with
nothing to send is `empty`; a file over 5 GiB fails with the reason (one `PUT`
per file, no multipart). Two paths that land on the same key stop the run before
any transfer. The local files are never moved or deleted, no journal row is
written, and **`undo` never deletes an uploaded object**.
→ [options](../reference/cli/upload.md)

## Repository policy

A repository can pin a placement in a `.kaseifu.toml` file committed next to
its code. kaseifu reads the nearest `.kaseifu.toml` at or above the file's directory (stopping at
your home directory) and the first matching rule decides before Discovery and
before any model call, so `organize` works in a governed repository without an
API key.

```toml
[[rule]]
name = "site-owned-content"                       # optional label (default: rule #N)
match_glob = "content/{project}/sites/{site}/**"  # whole path, relative to the policy root
destination = "sites/<site>/content/"             # <site> reads the capture
reason = "content filed under a site folder belongs to that site"
```

`?` matches one character, `*` anything but `/`, `**` anything including `/`,
`{name}` one path segment as a named capture, and `<name>` in `destination` reads
that capture. Rules are tried in file order and the first match wins. The pattern
must match the whole relative path; `match_contains` (one string or a list, all
required) sees that same relative path — directory names and the file name, never
the body.

Every value is a TOML string, so it needs a quote: `name = "notes-to-inbox"` and
`name = 'notes-to-inbox'` both parse (the second is a literal string, which is
what a script or a recording tool writes when it cannot type a double quote).
A value without quotes fails to parse; the error names the line and the column,
and one hint line after it names the missing quotes.

`kaseifu policy add` writes a rule for you, so no TOML is typed by hand:

```bash
kaseifu policy add --glob '*.md' --destination inbox/ --name notes-to-inbox
kaseifu policy add --glob '*.md' --destination inbox/ --name notes-to-inbox --write
kaseifu policy list
```

Every value is quoted, the block is appended after the bytes already in the file
(comments, order and quote style survive), the whole file is parsed again before
the run succeeds, and nothing is written without `--write`. `kaseifu policy
list` prints the rules `organize` actually loads. →
[policy options](../reference/cli/policy.md)

One rule may also read the file: `match_text_contains` takes one literal string
the text must contain, as an extra condition on top of the pattern. It applies to
UTF-8 `.txt`, `.md` and `.markdown` only, is a case-sensitive literal substring,
and a file it cannot read (unsupported format, unreadable, over 1 MiB, empty)
means the rule does not match — it never falls back to the pattern alone. The file
is read at most once per decision and the text is never printed, logged or
reported; say in `reason` that the content condition is what decides it. A kaseifu
that predates the field refuses a policy that uses it.

A rule stays bounded like a classifier move: the destination must already exist,
must not be a folder kaseifu never moves into, and must not already hold that
name. An absolute destination, or one with `.` or `..`, is rejected when the
policy is read (exit 1, naming the policy file and the rule) and nothing moves. A
destination that resolves outside the workspace through a symlink is planned as
REVIEW. `--to` and `--select` still win over a rule; kaseifu never writes,
creates or reformats `.kaseifu.toml`. → [options](../reference/cli/organize.md)

## Label a file or folder (AI naming)

Propose a content-based name and apply it on request. The previous `rename`
spelling still works as a hidden alias.

```bash
kaseifu label ~/Desktop/report.pdf                     # dry run: print the proposal
kaseifu label ~/Desktop/report.pdf --execute           # rename (journaled, undoable)
kaseifu label ~/Documents/untitled-folder              # a folder, named from its contents
kaseifu label ~/Pictures/inbox --recursive             # everything inside, one preview
```

The name comes from the rule you pick, and the variables come from the file: the
on-device model supplies the title and category, the file supplies size,
extension, parent directory and dates, and images and videos also get scene
labels from on-device Vision. Rules are the built-in presets `P01`–`P12` or your
own template:

```bash
kaseifu label ~/Desktop/report.pdf --patterns
kaseifu label ~/Desktop/report.pdf --pattern date-category-title
kaseifu label ~/Desktop/report.pdf --template "{date}_{title}"
kaseifu label --save-preset work --pattern prefix-title --prefix WORK
kaseifu label ~/Desktop/report.pdf --preset work
kaseifu label --set-default work
```

Worth knowing before you run it:

- Documents are txt, md, pdf and html; images are jpg, jpeg, png, heic, heif, tif,
  tiff and webp; videos are mp4, mov, m4v, 3gp and 3g2; folders are any directory
  kaseifu may rename. Other types are refused with the reason.
- Folders are named from what is inside: at most 200 entries read, at most 12
  file names and 8 folder names sent, and the read never recurses into a child
  folder. An empty folder, or one whose contents share no theme, is `held` with a
  reason instead of being renamed after a guess.
- The volume root, system trees, your home directory, the working directory and
  their ancestors, app bundles, anything inside the macOS Library tree, OS areas,
  cache and temporary areas, and hidden folders are refused. A folder inside a
  system tree stays renameable.
- Images are labelled on device and opened read-only. Videos are sampled, not
  decoded: 3–5 representative frames, read-only, never re-encoded, and a video
  whose frames cannot be perceived is `held`.
- Dates prefer EXIF capture time for images, the container's recording date for
  videos, creation then modification then text for documents, and the folder's own
  times for folders. `--date-format` picks the rendering and the report names the
  `date_source`.
- A missing required value, a name collision, a dangerous name (`/`, `..`, an
  extension change) or a document that looks like a prompt-injection payload is
  `held` with a reason; nothing is invented. The stem is cut to 80 characters at
  a word boundary, whitespace runs become `_`, and the extension never changes.
- `--recursive` renames what is inside a folder: at most three levels and 50
  targets, `bounded:` in the report when the cap cut the tree, and two items that
  would write the same name are both held so a batch never half-writes. Ready
  items apply children first and undo in the reverse order.
- Without Apple Intelligence the command exits with `model unavailable: ...`; it
  never falls back to another model.

→ [options](../reference/cli/label.md)

## Undo

```bash
kaseifu undo                 # restore the most recent move
kaseifu undo --last 3        # the last three, newest first
kaseifu undo --batch <id>    # exactly one batch, newest first
```

`--last N` counts the newest journal rows whatever they belong to. A label or
cluster batch prints its own id when it applies. An interrupted move leaves a
`pending` row: `undo` reports it before restoring and `doctor` shows the count
with each file's age and location; pending rows are never repaired automatically.
→ [options](../reference/cli/undo.md)

## Watch a directory

Watch directories and organize changed files automatically. Dry run by default.

```bash
kaseifu watch --path ~/Downloads --path ~/Desktop
kaseifu watch --path ~/Downloads --execute
```

Events are filtered, debounced, deduplicated and stability-checked before the
same flow as `organize` runs. `--path` decides what is monitored; the discovery
scope decides where candidates are searched (`--roots`, else `[discovery] roots`,
else your home directory), and the start banner states both. `--format json` emits
one JSON object per line. → [options](../reference/cli/watch.md)

## Shell completion

Print the zsh completion script, or install it into the first writable directory:

```bash
kaseifu completions zsh                 # stdout only, nothing written
kaseifu completions zsh --install       # install into the first writable directory
```

The directory is the first of `--dir <PATH>`, `KASEIFU_COMPLETION_DIR`,
`/opt/homebrew/share/zsh/site-functions`, `/usr/local/share/zsh/site-functions`,
`~/.zprezto/modules/completion/external/src`,
`${XDG_DATA_HOME:-~/.local/share}/zsh/site-functions` and `~/.zsh/completions`
that already exists and is writable. `--dir` and `KASEIFU_COMPLETION_DIR` are used
as given: an unwritable one fails instead of falling back. No `.zshrc` change is
needed, the file is `_kaseifu`, and only zsh can be installed; other shells are
printed only. After an upgrade the installed script is regenerated on the next
command when it is missing or older than the binary;
`KASEIFU_NO_COMPLETION_UPDATE` turns that off. → [options](../reference/cli/completions.md)

## Agent skill file

kaseifu ships the skill an agent in another repository reads to call it, embedded
in the binary:

```bash
kaseifu skill show                                            # print the embedded file (writes nothing)
kaseifu skill install --to .                                  # preview: writes nothing
kaseifu skill install --to . --write                          # place .github/skills/kaseifu/SKILL.md
kaseifu skill install --to . --write --force                  # replace an edited copy
kaseifu skill check --path .github/skills/kaseifu/SKILL.md    # 0 match, 1 stale, 3 no file
kaseifu skill install --scan ~/Code --write                   # every repository below that holds a copy
```

`kaseifu skill show` prints the embedded file, which is also the file
`install --write` places. The top-level `kaseifu --help` and `kaseifu help` name
it, and it never reads a repository copy.

A copy that differs from the embedded skill is refused unless `--force` asks for
the replacement. `--scan` walks lexically, skips `.git`, never follows a symlink,
stops six directories below the scanned one, and only touches repositories that
already hold a copy. A CI step can run `kaseifu skill check --path ...` and use the
exit code: 0 matches, 1 stale, 3 no file — different repairs. → [options](../reference/cli/skill.md)
