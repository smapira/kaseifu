[Back to the README](../../README.md) · [Reference index](README.md) — how candidate discovery works: the query, the search, the scoring, the limits.

# Candidate discovery

Status: **implemented** (`src/discovery/`, `src/platform/macos/spotlight.rs`).

Discovery answers one question: **which existing directories are plausible
destinations for this file?** It reads nothing from the file's meaning and asks
no model. Its output is a ranked list of `CandidateDestination` values (id, path,
score, evidence count, reasons, origin) plus one index fact, `target_indexed`.

```text
NormalizedFileContext
  → query terms            (body first, then file name and metadata)
  → mdfind search          (scoped, 10,000-hit window)
  → per-hit file score     (filename, tokens, extension)
  → aggregate by directory (max + top-3 mean, age bonus, path shape)
  → cap at 50              (after ranking)
  → standard-folder prior  (one extra candidate, score 0.0)
```

## Scope

| Precedence | Source |
|---|---|
| 1 | `--roots DIR` (repeatable) on `organize`, `classify`, `watch`, `discover` |
| 2 | `[discovery] roots` in the configuration |
| 3 | the home directory |

`mdfind` takes one `-onlyin` scope per invocation, so a multi-root search runs
once per root and concatenates the results in root order, bounded by the hit
window across all of them. When the home directory cannot be resolved the search
runs unscoped rather than returning nothing.

**An external volume is searched only when it is named.** The scope decides what
is *searched* and nothing else: `watch --path DIR` still monitors exactly the
directories it was given, and states both in its start banner. The diagnostic
`discover` does not read the configuration, only its own `--roots`.

## Query terms

The product rule (`src/discovery/query_terms.rs`) is: **the target's own body
when it yields terms, otherwise the file name and metadata.** There is no flag
and no setting for it.

```rust
query_terms = if body yields a non-empty term list { body } else { name-and-metadata }
```

`QueryTerms` carries the source (`body` or `name-and-metadata`) so a diagnostic
can name it. Its `Debug` output prints the source and the term count only - never
a term, because a term can be a word from the user's document.

### The body rule, exactly

Applied to the text `repo_policy::extract_text` returns:

| Step | Rule |
|---|---|
| 1. Markup | A tag-shaped span (`<`, optional `/` `!` `?`, an ASCII letter, a run without `<` or `>`, then `>`) is removed. A comment (`<!--` … `-->`) is its own span. Text that only looks like markup (`< 5`, `a < b`) stays text. |
| 2. Entities | An entity-shaped span (`&`, two to ten ASCII alphanumerics or `#`, then `;`) is removed. |
| 3. Replacement | Every removed span becomes **one space**, so a tag between two words can never join them. |
| 4. Normalization | NFKC, then full Unicode lowercase (`to_lowercase`, so final sigma and `ß`/`ss` stay distinct). |
| 5. Runs | Cut at every non-alphanumeric character **and** at every change of script: Han, Hiragana, Katakana, and the rest (Latin, digits and any other alphanumeric script share one class, so `report2026` stays one term). `ー` and `々` cannot start a word and extend the run they follow (`コーヒー`, `日々`); with no run to extend they separate. |
| 6. Hiragana | Hiragana-only runs are **dropped**. Particles, auxiliaries and okurigana collect there (`に`, `の`, `います`) and match every document; the cost is that a Hiragana-only content word (`かんたん`) is lost. A run with Han in it keeps its Han part (`飲みます` keeps `飲`). |
| 7. Stopwords | English function words dropped **before** the cap. The list is 129 sorted lowercase entries; a test pins both properties so an edit cannot silently stop matching. |
| 8. Cap | At most **3** terms when the body yielded a Han or Katakana run, at most **20** otherwise. Frequency descending, ties broken by the term in byte order (code point order for UTF-8). A shorter list is never padded. |
| 9. Han-only body | When the body has Han runs and **no Hiragana and no Katakana** (Chinese, or a Japanese heading without kana), each Han run of two or more characters yields its **two-character bigrams** instead of one whole-run term (issue #62). A one-character run stays itself. |
| 10. Thai | A run containing a Thai character (U+0E00–U+0E7F) is **dropped** (issue #62): Spotlight segments Thai differently on the index side and the query side, so the term cannot match. A Thai-only body therefore yields no term and falls back to the file name and metadata. |
| 11. Short function words | A run made only of Arabic letters and at most **2** characters, or only of Cyrillic letters and at most **1** character, is **dropped** (issue #64). Measured 2026-12-12 with one topic per language (3 documents each, the third being the false-positive check): keeping the particle gave 1 of 3 and dropping it 2 of 3 for both Arabic (`في`) and Russian (`о`), while Vietnamese (`đá`) did not move (2 of 3 either way) and therefore keeps its terms. The threshold is the measured one per script, and numerals or longer content words are untouched. |

Han, Katakana and Latin terms are used **whole**, and there is no word
segmentation. The reason is measured, not stylistic:

- A term matches when the index holds it as a word. A slice that starts mid-word
  never matches: `京都` does not match a body containing `東京都`, and `ーヒ` does
  not match `コーヒー`. That is why an earlier bigram plan was withdrawn, and why
  the bigrams of rule 9 are only used where the whole-run term was measured to
  fail as well.
- A space-separated query is **ANDed**, and each term is segmented again, so the
  **term count** is what makes a query strict. On a four-document corpus a
  two-term query returned two files, a three-term query returned one, and a
  seven-term bigram query returned none. That is why a non-alphabetic body is
  capped at three.
- A body query that returns **no file at all** is asked once more with its first
  **3** terms (issue #67, decided 2026-12-12). The retry is taken only when all
  three hold: the first attempt returned no file, the terms came from the body,
  and the query carried more than three terms. It never repeats, and it never
  widens an input that already matched - so an unrelated document cannot start
  appearing out of a query that was working - at the cost of one extra `mdfind`
  call on the inputs that returned no candidate. Name-and-metadata queries are
  never retried: their terms are a short file name already. The boundary is the
  measured one (`../plans/dev/20261212f-issue67-body-term-limit.md`): on the #66
  corpus the sibling appeared at three terms and disappeared at five, and a cap
  of five left the test split at 2 of 6 while three reached 4 of 6.
- A bare `||` is not an OR here (`東京 || 会社` matched nothing), but ORing one
  `kMDItemTextContent == '<term>'` condition per term is: on the same corpus the
  three ANDed terms returned no sibling document (0 of 3) and the same three
  terms ORed returned all three and two of three. A body written in Han or
  Katakana therefore uses the OR form; ASCII-only bodies keep the word query.
- Rule 9 was measured on 2026-12-12: for a Han-only body the whole-run term
  retrieved none of its siblings (0 of 1) while three bigrams retrieved the
  sibling that shares a two-character word (1 of 1) and added no unrelated
  document. The same bigrams on a kana-free Japanese heading retrieved 3 of 4
  documents against 2 of 4 for the whole run.
- Rule 10 was measured on the same day: the whole-body Thai term matched none of
  seven Thai documents, not even the one it came from, and a prefix wildcard was
  erratic (2 of 3 siblings at four characters, 0 of 3 at seven, one query
  matching five of six documents), so no prefix length could be shipped. Numbers
  and the rejected options are in
  `../plans/dev/20261212b-issue62-non-spacing-scripts.md` §10.

The measurements and the decision record are in
`../plans/dev/20261205c-non-ascii-proposal.md`; the rule they revise is
`../plans/dev/20261201b-discovery-body-term-normalization.md`.

There is no case folding table and no word segmentation (the only Unicode
dependency available is `unicode-normalization`); both costs are recorded in the
decision record. Scripts that mark no word boundary are therefore handled by
rules 9 and 10 rather than by a tokenizer. Measured 2026-12-12 on an isolated
indexed volume: a Thai body of `รายงานประจำปีสำนักงานกรุงเทพ` matched nothing at
all, `== 'ประจำปี'` matched nothing even when that word was the whole document,
while `== 'สำนักงาน'` matched every document containing it. Since no term this
rule can derive is reliable for Thai, rule 10 drops it and the body falls back to
the file name and metadata.

The **policy** path reads through the same reader, so `match_text_contains` widened
with it (issue #63): the four document formats below are substring matches too.
The match itself is still a literal, case-sensitive `contains`, not a tokenizer.

### The reader (`repo_policy::extract_text`)

| Property | Rule |
|---|---|
| Plain formats | `.txt`, `.md`, `.markdown` (extension compared case-insensitively), read as UTF-8 bytes. |
| Document formats | `.pdf`, `.docx`, `.html`, `.htm`, `.rtf` are read by running the macOS Spotlight importer on that one file (`mdimport -t -d3`), which returns the file's own text without adding it to the index. Measured 2026-12-12: `mdls -name kMDItemTextContent` returns `(null)` for every format even when the file is indexed and searchable, so the index cannot be read back; the importer can. |
| Size | Text and Markdown: at most 1 MiB (`MATCH_TEXT_MAX_BYTES`), checked from metadata first and again on the read. A document container: at most 20 MiB of input (`IMPORTER_INPUT_MAX_BYTES`), checked from metadata before the importer runs, and at most 1 MiB of extracted text. |
| Time | A document container: 15 s (`IMPORTER_TIMEOUT`). A cold importer can need several seconds on the first file of a run; the cap covers that start. The importer process is killed and reaped, so a hung extraction cannot stall a `select` panel or a batch. |
| Encoding | Text and Markdown: a byte-order mark wins (UTF-8, UTF-16LE, UTF-16BE); valid UTF-8 needs no guess; Shift_JIS and EUC-JP are decoded when the detector names one of them; a NUL byte or a body that is mostly control characters is refused as binary. Western single-byte guesses are refused on purpose. A document: whatever the importer returns, decoded from its escaped attribute value. |
| Shape | A regular file (a symbolic link is followed to its target). |
| Everything else | An image, audio, video, a spreadsheet, an archive or an unknown type is `UnsupportedFormat`, decided from the name before the file is touched. Images stay out of scope: the image importer reported `kMDItemTextContent = "<null>"` for a picture with drawn text, and OCR is a different cost class. |

### Every refusal

A refused read is not an error: it means "no body terms", and the fallback runs.
A body that was read but has no eligible term after the stopword filter falls
back too. The two are kept apart in code because they are different facts about
the file.

| Refusal | Cause |
|---|---|
| `UnsupportedFormat` | Not one of the text or document extensions: an image, audio, video, a spreadsheet, an archive, an unknown type. No byte of it is read. |
| `NotAFile` | The path is a directory, socket or similar. |
| `TooLarge` | Above 1 MiB of text, or above 20 MiB of container input, from metadata or on the read. |
| `Unreadable` | Metadata, open or read failed (missing, permission). |
| `NotUtf8` | Text that is not UTF-8 and not a legacy encoding this reader is confident about (a Western single-byte guess is refused here). |
| `Binary` | Bytes that look like an image, archive or PDF: a NUL, or a decoded body that is mostly control characters. Refused rather than guessed into a body (issue #65). |
| `Empty` | Nothing to read: an empty text file, or a document whose importer reported no text (a scanned PDF without a text layer, an image-only document). |
| `ImporterUnavailable` | The platform importer could not be started, or its output did not carry a text attribute this reader understands. The output shape is parsed minimally on purpose: a future macOS that prints something else falls back to the file name instead of failing the run. |
| `Timeout` | The importer did not answer within 15 s, and its process was killed. |

### The fallback rule

File name and metadata terms come from the normalized semantic signals
(`M:`, `K:`, `F:`, `X:`, `FB:` prefixes, or the raw signal). A term is dropped
when any of the 34 boilerplate entries (extension names, `screenshot`, `library`,
`trash`, preview words, …) occurs anywhere inside it. The **set** is stable; the
**order** is `HashSet` iteration order, so two runs on one input can build the
query string in a different order. The benchmark's `metadata-sorted` variant
exists to remove that non-determinism; the product path does not call it.

## The search

| Target | `mdfind` query |
|---|---|
| A file whose terms are not body terms, or whose body is ASCII only | The terms joined by spaces (AND semantics), searched within the scope. |
| A body written in Han or Katakana | One `kMDItemTextContent == '<term>'` condition per term, ORed, within the scope. |
| An image (`.jpg`, `.jpeg`, `.png`, `.heic`, `.heif`, `.hif`, `.tif`, `.tiff`, `.webp`) | `kMDItemContentTypeTree == 'public.image'` AND one `kMDItemFSName == '*term*'c` condition per usable term, ORed together |

The image row's conditions are built only from terms that occur in the file's own
name and are query-safe (letters, digits and `. - _ @ # +`); the conditions are
ORed because the words describe a series, and requiring all of them returns only
the target itself.

An image target uses an attribute expression because `mdfind` refuses a query
that mixes bare words with attributes (`Failed to create query`). The name-based
form applies the image scope inside Spotlight, because a Rust-side filter would
only ever see the truncated hit list. When no query-safe name term exists, the
image falls back to the plain word query.

The Han/Katakana body row exists because the AND form asks for every term at
once: on the measured corpus it returned no sibling document for either Japanese
body (0 of 3), while the same terms ORed returned all three and two of three
(`../plans/dev/20261205c-non-ascii-proposal.md` §10). Each condition matches like
the bare word it replaces. Only body terms take this shape - name and metadata
terms are searched across all fields, so a content predicate would narrow them
by mistake - and a term the query language would misread (anything outside
letters, digits and `. - _ @ # +`) keeps the whole query in the word form rather
than being dropped.

A hit is dropped when its parent directory is one a person could not have picked
(system tree, app bundle, Library tree, cache or temporary area, hidden name,
machine-generated folder name; `src/discovery/destinations.rs` is the single
authority), when the path no longer exists, or when it is the target itself. The
first rule is applied before any filesystem call; on a measured real photo it
dropped 2,276 of 3,526 hits.

## Scoring

### One hit

| Component | Weight | Measure |
|---|---|---|
| Filename similarity | 0.60 | Normalized stem compared by normalized edit distance: `1 - levenshtein / longer length` (full-width folding, lowercase, separators unified first) |
| Token similarity | 0.25 | Jaccard over the stem tokens |
| Extension match | 0.15 | 1.0 for an equal extension, 0.0 otherwise, 1.0 for both absent |

The file score is the weighted sum, clamped to 0-1.

### One directory

`0.85 × best file score + 0.15 × mean of the top three`, clamped to 0-1, plus
an age bonus of up to `0.10` (median evidence age, linear to 365 days; a median
age under a day is ignored), then the path-shape adjustment.

| Path-shape coefficient | Shipped value | Effect |
|---|---|---|
| `depth_per_level` | `0.015` | Subtracted once per level below the home directory beyond the first **3** levels, counted at most 8 times |
| `worktree` | `0.18` | Subtracted once when an ancestor holds `.git` (a checkout, a linked worktree and its subdirectories) |
| `known_dir` | `0.10` | Added once for the OS standard folder of the target's own type |

These are **implemented** in the product path, which always applies the shipped
values (`ShapeCoefficients::default()`). Penalties are capped and the score is
clamped, so a penalised directory stays a candidate: the rule is a subtraction,
never an exclusion. Rank order: score descending, then the older median evidence
timestamp first, then the path ascending.

### Calibration status

The three coefficients have been calibrated only against a **synthetic fixture**
(`kaseifu-bench calibrate`: 16 files, 4 labelled inputs, 12 coefficient arms).
The shipped values sit at that fixture's ceiling (nDCG@5 1.000, top-1 1.00), and
each arm's ladder drops only below a threshold (depth < 0.015, worktree < 0.09,
known-dir < 0.10). The **real-index calibration is still open**: the only
thousands-scale index available in the benchmark guest is the benchmark corpus
itself, which has no owner-labelled "correct folder" for any file, so the values
were not re-measured or changed. Treat them as fixture-calibrated, not
user-index-calibrated.

## Index dependency

Discovery reads the Spotlight index; it never walks the filesystem looking for
candidates.

| What macOS does | What kaseifu does |
|---|---|
| Imports new and changed files asynchronously, in the background | Reports `Index  not indexed yet; candidates may be incomplete` when the target has no usable entry, and sets `target_indexed` to `false` (`null` when no search ran) |
| Leaves a stale entry for a path that has gone | Drops the hit: `exists()` decides, so a stale entry can never become a candidate |
| Omits hidden paths (any `.`-prefixed component) and excluded areas (`/tmp`, the privacy list) from search | Nothing: `mdls` may still print values for those files, but search does not return them |
| Provides content-derived attributes per type importer | Nothing: a missing value stays missing. `inspect` shows the gaps; EXIF is read from the file as an image fallback |

`mdls` showing a value does not mean `mdfind` finds the file. A file created,
copied or moved seconds ago may not be found at all: about 4 s was measured on
an idle machine, and later under load or after bulk copies. `mdimport <file>`
forces an import; `KASEIFU_DEBUG=1` shows where the query terms came from, how
many there are and how many hits came back.

Destination existence is always read from the filesystem (`stat`), never from the
index: an index entry for a missing path can neither become a candidate nor cause
a `destination already exists`.

## Limits and privacy

| Limit | Value |
|---|---|
| Raw Spotlight hits fetched and scored | 10,000 (`mdfind` has no result limit; truncating before ranking made the result depend on hit order) |
| Candidate destinations returned | 50, after ranking (this is what bounds the Jev payload and the `discover` listing) |
| Body query terms | 20, or 3 when the body contains a Han or Katakana run |
| Second attempt (issue #67) | One per input at most: a body query with more than 3 terms that returned no file is asked once more with its first 3 terms |
| Body text read | 1 MiB, plain text and Markdown only |
| Search scope | `--roots`, else the configured roots, else the home directory |

The body is read **on the local machine only**. It is not sent to Jev, not
written to a log, and not printed: `KASEIFU_DEBUG=1` prints the source, the term
count, the hit count and the candidate counts. The standard-folder prior is the
one candidate with score 0.0, no evidence rows and `origin: prior`; it exists so
an unindexed file is still negotiable, and it only points at a folder the OS
defines for that type.

## Product path and benchmark systems

The benchmark can pin one query rule or one ordering at a time. That is a
research surface, not a product feature. The second attempt (issue #67) sits in
the shared scan, so a pinned body arm carries it too; the `metadata` arm never
retries, because name-and-metadata terms are not a body query.

| Name | Where it exists | What it is |
|---|---|---|
| product default (no flag) | **implemented** | Body terms first, file name and metadata as the fallback. Measured on the TREC pilot: see [benchmark.md](benchmark.md). |
| `body` | **benchmark-only** | The unsanitized body rule (issue #47 V1): the target's `<TEXT>` body, no markup rule, no fallback. |
| `body-sanitized` | **benchmark-only** | The #51 rule exactly as described above, applied to the `<TEXT>` section only, no fallback. |
| `metadata` | **benchmark-only** | File name and metadata terms only: the product default before 2026-12-02. |
| `metadata-sorted` | **benchmark-only** | `metadata` with the term order sorted (V2). Implemented, unmeasured. |
| `metadata-word-filter` | **benchmark-only** | `metadata` with whole-word boilerplate filtering (V3). Implemented, unmeasured; adopting it in the product would change `normalize_terms` and is a separate decision. |
| `--discovery-rank same-parent-first` | **benchmark-only** | Reorders candidates that share the input's parent directory first; the candidate set is unchanged (V4). Implemented, unmeasured. |
| `--shortlist` | **benchmark-only** | Score only a frozen Spotlight candidate list with BM25 or TF-IDF instead of the whole corpus. |
| BM25, TF-IDF | **benchmark-only** | Scorers over the corpus inside `kaseifu-bench`. They are not used by `kaseifu` and are not selectable in any product command. |

**Not implemented.** RAKE and YAKE keyword extraction are absent from the source
and from the dependencies, and no learned ranker exists; there is no keyword
extractor or reranker to enable. Discovery ranks with the fixed formula above
and selects nothing with a model.
