[Back to the README](../../README.md) · [Reference index](README.md) — the trust boundary: what may move a file, what leaves the machine, and what fails closed.

# Safety model

Every rule below is **implemented**. Where a rule is enforced by a flag rather
than by code, the flag is named.

## Trust boundary

Jev never receives unrestricted filesystem control.

1. The local Rust process collects evidence from the filesystem and Spotlight.
2. It discovers existing directories and generates candidate destination IDs.
3. It validates candidate paths.
4. Jev chooses among those IDs only.

The Rust process owns every filesystem mutation. A destination the local process
did not discover cannot be selected by the classifier: an answer naming an
unknown ID is a `PlanError::UnknownCandidate`, not a move. A repository policy
rule names its own destination, and that destination is validated by the same
plan builder before anything moves.

## Dry run by default

Nothing moves unless a command is told to move.

| Command | Moves when |
|---|---|
| `organize` | `--execute` |
| `watch` | `--execute` |
| `move` | `--execute` |
| `cluster` | `--execute` |
| `upload` | `--execute`; the dry run sends nothing and reads no credential |
| `label` | `--execute` |
| `undo` | **immediately**: reversing a journaled move is the command's purpose |
| `uninstall` | `--execute` for files; `--purge` / `--remove-key` for the rest |
| `skill install` | `--write` (and `--force` to replace a differing copy) |
| `completions --install`, `config set`, `auth set-key` | on invocation; they write their own file or the Keychain, never a user file |

`--dry-run` exists so a script can say what it means; it is the default and
conflicts with `--execute`. A dry run still reads, searches and classifies, so
its output is the real plan.

## What is sent to Jev

One request per decision, to the configured endpoint, with the configured model.

| Sent | Content |
|---|---|
| Target | File name, extension, file type. |
| Image metadata | Capture time (default on), camera make/model, pixel dimensions, GPS coordinates (default **off**). |
| Semantic signals | The derived signals the local pipeline computed (`M:`, `K:`, `F:`, `X:`, `FB:`), plus `user: <KEY>` for each `--keywords` value. |
| Choices | One description per candidate: the directory path, how many related files it holds, and the evidence rows that produced it. |

| Never sent | Why |
|---|---|
| The file's body | The product path never attaches it. Only the benchmark's `--jev-include-body` does, and that is a research run. |
| The target's full path | Only the file name travels; candidate directory paths do travel, because they are the options. |
| Candidate file bodies | Candidates are directory descriptions. |
| The API key | It is a header, never a payload field, and is never printed. |
| Journal contents, qrels, topics, another file's evidence | Not part of any request. |

The two image privacy switches are settings, not flags:
`metadata.privacy.send_capture_time_to_jev` (default `true`) and
`metadata.privacy.send_gps_to_jev` (default `false`). A value the model would
need is never guessed to fill a gap.

## File bytes sent to Amazon S3 (`upload`)

`kaseifu upload --execute` is the only path in kaseifu that sends the bytes of a
file to a service (issue #68). Nothing else does: `organize`, `move`, `cluster`,
`label`, `watch` and `undo` are local, and the Jev request carries words, not a
body.

| Sent | Content |
|---|---|
| The file's bytes | The whole file, one `PUT` per file, streamed by the SDK. |
| The object key | `<prefix>/<relative path under the given path>`, plus the bucket. |
| The content type | Inferred from the extension, or `application/octet-stream`. |
| The request signature | Signed by `aws-sdk-s3` with the resolved credentials. |

| Never sent or written | Why |
|---|---|
| An AWS key as a flag | Credentials come from the SDK's default chain only; kaseifu does not look them up itself. |
| A secret in the output | The report names the bucket, the key, the size, the ETag and the reason for a failure. Never a credential value. |
| Any other file | Only the paths named on the command line, and what is inside a folder among them, are read. A symbolic link is not followed. |
| A journal row | An upload copies; nothing local changes, so there is nothing for `undo` to reverse. |

What a run can change outside the machine: a `PUT` with
`If-None-Match: *` creates a new object, and `--overwrite` replaces an existing
one. **`undo` never deletes or restores a remote object**: that cannot be undone,
so removing what was uploaded is a manual step in the bucket. The dry run reads
no credential, builds no client and sends nothing, and it prints the bucket, the
key, the size, the content type and, when the flag or the environment gave one,
the region (a region that lives only in the AWS configuration is resolved by the
SDK at transfer time). kaseifu does not create buckets.

## Local processing and logs

- Evidence, scoring, candidate selection and every path decision are local. The
  network is used for the Jev request, for `upload --execute` (file bytes to the
  named bucket), and for `doctor --check-connection` or
  `setup --check-connection`.
- A document body read for the query rule stays in memory for the query. It is
  not sent to Jev, not written to the journal, not printed and not logged.
- A document container (PDF, DOCX, HTML, RTF) is read by running the macOS
  Spotlight importer on that one file (`mdimport -t -d3`), which extracts text
  locally and does not add the file to the index. Nothing leaves the machine; no
  temporary file is written. The same importer is what policy matching uses, so a
  `match_text_contains` rule can now read those four formats - an intended change
  of issue #63, recorded here because it widens what a policy may key on.
- Images, audio and video are still not read as text: an image has no OCR path in
  the reader, and its evidence stays the capture metadata.
- A text file need not be UTF-8. A byte-order mark wins, valid UTF-8 is used as it
  is, and Shift_JIS or EUC-JP is decoded when the detector names one of them. A
  binary file is refused (`Binary`) rather than decoded into a body, so a policy
  will not match on a decoded archive or image (issue #65).
- `KASEIFU_DEBUG=1` prints to stderr: the query-term source and count, the hit
  count, candidate counts and scores, and the paths involved. It never prints a
  term taken from a document body.
- `classify --verbose` prints what the request contains (target name, extension,
  type, image capture availability, a masked location, semantic signals, user
  keywords, and the candidate paths) to stderr. Coordinates are masked.
- JSON goes to stdout, diagnostics to stderr, so a pipeline that parses stdout
  never sees a warning as data.
- The debug rendering of the query terms and of the decision context is
  redacted by construction: `QueryTerms` shows the source and the count, and the
  request's `target.body` (benchmark-only) shows a character count.

## File-operation permissions

The process touches only these locations outside the files and folders it is
told to move.

| Location | Written by |
|---|---|
| `<home>/Library/Application Support/kaseifu/kaseifu.db` | the journal, on every executed move, rename and undo |
| `<home>/Library/Application Support/kaseifu/config.toml` | `setup`, `config set` |
| the project-local `.env` (`0600`) | key storage in `KASEIFU_KEY_SOURCE=env` mode only |
| the macOS Keychain, service `com.routeflags.kaseifu.jev`, account `default` | `setup`, `auth set-key`, `auth remove-key`, `uninstall --remove-key` (never in `env` mode) |
| the zsh completion script | `completions --install`, and a best-effort refresh after any other command |
| `<repo>/.github/skills/kaseifu/SKILL.md` | `skill install --write` |
| `<repo>/.kaseifu.toml` | `policy add --write` (appends one rule; never rewrites or reformats) |

No command writes to `.kaseifu.toml` on its own: the repository policy file is
input, and only `policy add --write` adds to it - as one appended block, leaving
the existing bytes untouched.

## Repository policy as an opt-in shortcut

A `.kaseifu.toml` at or above the file's directory can pin a pattern to a
destination. A matching rule decides the file **before** Discovery and before any
model call. `organize` evaluates the rule before it resolves the API key, so a
governed repository organises files with no key and no network; `watch` still
resolves the key at startup, because it may meet a file no rule matches.

What keeps a rule as bounded as a classifier move:

| Rule | Effect |
|---|---|
| Destination must be relative to the workspace root | An absolute path, or a `.`/`..` element, is a policy error: exit 1, naming the file and the rule, nothing moves |
| Destination must exist, must not be a guarded shape, must not collide | Refused by the same plan builder the classifier path uses |
| Destination resolving outside the workspace through a symbolic link | Planned as REVIEW |
| `match_text_contains` | Opt-in per rule; a rule without it reads nothing. `.txt`/`.md`/`.markdown` decoded from a byte-order mark, UTF-8, Shift_JIS or EUC-JP at most 1 MiB, and `.pdf`/`.docx`/`.html`/`.htm`/`.rtf` through the macOS Spotlight importer (input at most 20 MiB, extracted text at most 1 MiB, 15 s per file; issue #63/#65). A refused read is a non-match, never a path-only match |
| The body read for a rule | Never printed, logged or reported; the report names the rule, its pattern, the destination and the author's `reason` |
| A policy that uses a field this binary does not know | Rejected when the policy is read: exit 1, nothing moves (fail closed) |

`--to` and `--select` still win over a rule. `classify` and `inspect` remain
classifier views.

## Move safety

| Rule | Behaviour |
|---|---|
| Collision | A file already at the destination path is never overwritten. The move is refused. On the discovered path the report shows it under the REVIEW heading (`outcome.type: unplanable`, `kind: collision`, exit 0); `--to` and `move` exit 1; `cluster` skips that one file and exits non-zero once an executed run left anything behind. |
| Guarded destinations | `~/Library/**`, app bundles, caches and temporary areas, system trees and machine-generated folder names are never destinations. A folder kaseifu may not touch is also refused by `label`. |
| Source side | `move` refuses a source inside a Library tree, a cache or temporary area, a system area or an app bundle. Sources may have hidden or timestamped names, because the user named them. |
| Journal | The row is written **before** the rename (`pending`), then marked success or failure. A move that fails leaves the source in place. |
| Pending rows | Reported by `undo` and `doctor`, with each file's current location. Never repaired, deleted or undone automatically: the journal cannot tell an interrupted move from one in flight. |
| Undo | Reverses the newest successful move first, from the journal alone. A collision stops it. A recorded path that cannot be found and that no row explains makes it refuse that step and change nothing. |
| Cross-volume move | Copy, verify (file count and byte total), then remove the source. A failed copy removes the partial copy and leaves the source whole; a verified copy is not deleted because the removal failed. |
| A folder into its own subtree | Refused. |
| A file in the way of a directory `--create-dir` would create | Refused, never replaced. Every level that would be created is checked. |

## Destructive operations, and the flags they need

| Operation | Flag |
|---|---|
| Move or rename a user file | `--execute` |
| Delete the journal and the undo history | `uninstall --purge --execute` |
| Delete the stored API key | `auth remove-key` or `uninstall --remove-key`, after a confirmation (`--yes` skips it) |
| Replace a modified skill copy | `skill install --write --force` |
| Replace an object in a bucket | `upload --overwrite` (a remote object cannot be brought back) |
| Overwrite the completion script | `completions --install` (only its own file) |

A non-terminal `uninstall --execute --remove-key` (or `--purge`) without `--yes`
fails before the first deletion. Deleting the journal is stated before it
happens. Nothing in this list is reachable from `inspect`, `classify` or
`discover`.

## What safety does not cover

- **Model attribution.** File meaning and attributes (including who or what is
  pictured) come from Apple's on-device model and the Jev classifier. kaseifu
  does not restrict what those models may describe; it validates the shape of
  their answers, and the local policy decides whether anything moves.
- **Content of moved files.** Files are moved byte for byte; kaseifu never
  rewrites, re-encodes or truncates one. Images are opened read-only (`label`
  reads EXIF and Vision labels), and a video is never re-encoded.
- **A file moved by another tool.** The undo refuses and names the path rather
  than guessing.
