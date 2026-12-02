# Architecture

## Core pipeline

```text
macOS filesystem
        |
        v
Change / Target File
        |
        v
Context Builder
        |
        +--- std::fs
        +--- read_dir
        +--- xattr
        +--- Spotlight metadata
        |
        v
FileContext
        |
        v
Evidence Store
        |
        v
Candidate Discovery
        |
        +--- directory topology
        +--- Spotlight search
        +--- similar files
        |
        v
CandidateDestination[]
        |
        v
Local deterministic rules
        |
        v
Jev semantic decision
        |
        v
Policy Engine
        |
   +----+-----+
   |          |
 AUTO       REVIEW
   |
   v
Transactional Move
   |
   v
SQLite History
   |
   v
Undo
````

## Pipeline as implemented

The diagram above is the intended shape. This is the same pipeline as the code
runs it, with the stage that owns each step.

| Stage | What happens | Code |
|---|---|---|
| File | The one path a run is about. `organize`, `classify` and `move` take one; `watch` gets them from events. | `src/main.rs` |
| Repository policy (first) | For `organize` only: the nearest `.kaseifu.toml` at or above the file's directory is evaluated **before** the API key and before any search. A matching rule decides the file on its own. | `src/repo_policy/`, `src/operations/plan.rs` |
| Context Builder | `std::fs` metadata, `read_dir`, xattr, Spotlight metadata (`mdls`) into a `FileContext`. | `src/context/` |
| Normalize | Noise filtered (binary xattr ignored, only known attributes kept), metadata turned into `M:`/`K:`/`F:`/`X:`/`FB:` signals, image capture metadata assembled (Spotlight first, EXIF as the fallback for images). | `src/normalize/`, `src/context/image_metadata.rs` |
| Candidate Discovery | Query terms (body, else name and metadata), scoped `mdfind`, per-hit scoring, aggregation by parent directory, path-shape adjustment, cap at 50, standard-folder prior. | `src/discovery/` |
| Jev | One choice question over the validated candidate IDs. The adapter builds the request, applies the image privacy switches and validates the answer's shape. | `src/classifier/jev.rs`, `src/classifier/pipeline.rs` |
| Policy / rules | The local verdict: AUTO MOVE, REVIEW or LEAVE from the confidence and margin thresholds, in Rust. A repository rule short-circuits this stage. | `src/policy/decision.rs`, `src/operations/plan.rs` |
| Journaled move | The plan is validated again (destination exists, not guarded, no collision), a `pending` journal row is written, the rename happens, the row is marked success or failure. | `src/operations/mover.rs` |
| Undo | The newest successful row is reversed from the journal alone; collisions stop it. | `src/operations/undo.rs` |

Steps that run without the classifier: `move` (no discovery, no Jev),
`cluster` (type and name tokens, no Jev unless a folder name is asked for), and
`label` (the on-device model, never Jev).

## Module map

| Module | Owns |
|---|---|
| `src/context` | Phase 1 observation: `FileContext` from the filesystem, directory entries, xattr, Spotlight attributes, image and video capture metadata, and the path-shape rules a rename target shares. |
| `src/normalize` | Phase 2: drops noise, keeps known xattr keys only, derives semantic signals, records provenance, assembles image metadata. |
| `src/discovery` | Phase 3: search scope, query terms, `mdfind` query construction, hit scoring, directory aggregation, path-shape coefficients, destination eligibility, the similar-file scan and `target_indexed`. |
| `src/classifier` | Phase 4: the Jev HTTP adapter and its request/response shape, the pipeline that assembles a decision context, the `--keywords` decorator, and the local rule helpers. |
| `src/policy` | The AUTO MOVE / REVIEW / LEAVE decision and its thresholds. |
| `src/operations` | Phase 5: plan building, the single mover, `organize`, manual `select`, `relocate` (batched `move` and `cluster` moves, cross-volume copy), the other-working-copy check, and undo. |
| `src/watch` | Phase 6: event filtering, debounce, dedupe, stability, and the loop that runs the organize pipeline per file. |
| `src/repo_policy` | The `.kaseifu.toml` reader: glob compilation, matching, destination templates, and the text reader (`extract_text`) it and Discovery share. |
| `src/benchmark` | The TREC Robust04 harness and the Phase 9 performance measurements, built as the separate `kaseifu-bench` binary. |

Support modules: `src/cluster` (folder grouping and naming), `src/rename`
(naming rules, document, image, video, folder and batch perception),
`src/storage` (SQLite journal), `src/config` (resolution order, user TOML,
Keychain), `src/auth` (key storage and acquisition), `src/semantic` (the
Foundation Models bridge), `src/platform` (Spotlight, FSEvents, user folders),
`src/completion`, `src/skill`, `src/doctor.rs`, `src/uninstall.rs`,
`src/presentation` (renderers), `src/models` (shared types).

## Evidence sources

| Source           | Origin                    |
| ---------------- | ------------------------- |
| FS               | Rust std::fs              |
| DIR              | Rust read_dir             |
| XATTR            | macOS extended attributes |
| SPOTLIGHT_META   | mdls / Spotlight metadata |
| SPOTLIGHT_SEARCH | mdfind / Spotlight index  |
| CONTENT          | extracted file contents   |
| DERIVED          | locally calculated value  |

## Trust boundary

Jev never receives unrestricted filesystem control.

The local application:

1. collects evidence;
2. discovers existing directories;
3. generates candidate destination IDs;
4. validates candidate paths.

Jev only chooses among those IDs.

The Rust process owns filesystem mutations.

## Supported formats and classification scope

**Classified today: image files.** `.jpg`, `.jpeg`, `.png`, `.heic`, `.heif`,
`.hif`, `.tif`, `.tiff`, `.webp` are observed like any other file, and they also
get capture time, camera and (when the privacy setting allows it) location
handling. Everything else is classified from its name and Spotlight metadata
alone - no body, no EXIF, no OCR.

**Video is not classified.** `.mp4`, `.mov` and the other containers are neither
read for capture time nor GPS, so their capture metadata never reaches Jev and a
video may look untouched next to a well organised photo series. `label` does
rename video; that is a different command with its own perception path.

| Consumer | What it reads from the file itself |
|---|---|
| Discovery query terms | `.txt`, `.md`, `.markdown` as UTF-8 up to 1 MiB; everything else is not opened |
| Repository policy `match_text_contains` | the same three extensions, same limit |
| Image capture metadata | Spotlight attributes first, then EXIF inside the file for `.jpg`, `.jpeg`, `.tif`, `.tiff`, `.heic`, `.heif`, `.hif`, and PNG dimensions for `.png` |
| `label` | documents `.txt .md .pdf .html`; images `.jpg .jpeg .png .heic .heif .tif .tiff .webp`; video `.mp4 .mov .m4v .3gp .3g2`; folders (bounded child read) |
| `cluster` | nothing: it groups by extension and by the tokens of the file name |

The classifier receives no file content: see [reference/safety.md](safety.md)
for exactly what a Jev request contains. The benchmark's `--jev-include-body` is
the one deliberate exception, and it is a research run.

## Phase designs

The design record for each phase lives in [`design/`](../design/README.md):
[`01-observe.md`](../design/01-observe.md), [`02-normalize.md`](../design/02-normalize.md),
[`03-discover.md`](../design/03-discover.md), [`04-jev.md`](../design/04-jev.md),
[`05-execute.md`](../design/05-execute.md), [`06-automate.md`](../design/06-automate.md),
plus the data model ([`07-data-model.md`](../design/07-data-model.md)), the CLI
([`08-cli.md`](../design/08-cli.md)) and the roadmap
([`09-roadmap.md`](../design/09-roadmap.md)). `09-roadmap.md` tracks what is
implemented; the status section of `design/README.md` predates the
implementation and is kept as history.
