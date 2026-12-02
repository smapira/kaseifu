# Media files as inputs to `match_text_contains`: decided out, with a seam (#42)

Last updated: 2026-12-01. Status: decided; one seam type plus tests, no format
implemented.

Issue: [#42](https://github.com/smapira/kaseifu/issues/42), which stays open as
the decision record (GitHub issues are canonical; this file is the repository
side of the same decision). Shipped neighbour: [#41](https://github.com/smapira/kaseifu/issues/41)
(`src/repo_policy/mod.rs`, `tests/v125_repo_policy_content_test.rs`). Constraint
set it must respect: `20261201c-repo-policy-sibling-evidence.md`.

## 0. The decision in one paragraph

**No media format is added to `match_text_contains` in this release.** The field
still reads `.txt`, `.md` and `.markdown` as UTF-8 and nothing else. Every
image, PDF, audio, video, office document and archive is `UnsupportedFormat`,
which is a non-match: the rule that asked does not fire, the next rule is tried,
and the same rule never falls back to its path. What this record *does* add is a
named refusal reason at the extraction seam (`TextRefusal`), so "this file was
refused" and "the text was there and did not contain the substring" are
distinguishable in code and in tests, and a future format has a shape to plug
into instead of a quiet extension list. No dependency was added, no network call
was added, and no user-visible output changed.

The evidence set stays what #41 and the sibling decision left it: the committed
policy text, the workspace-relative path, and - only for a rule that opts in -
the candidate file's own text. Media extraction does not enlarge that set; it
would only change what "the candidate's own text" can mean.

## 1. The eleven decisions

Each row is the choice, then the reason. "Defers" means the answer for this
release is no, and §3 states what would reopen it.

| # | Question | Decision |
|---|---|---|
| 1 | Supported formats and order of work | Text and Markdown only, unchanged. No media format. PDF is a *document* format, not media, and is still unsupported. If one is ever added the order is fixed: PDF text layer, then caption/subtitle files as plain text, then OCR, then speech-to-text |
| 2 | Extraction approach per format | Today: the whole file as UTF-8 bytes, no parsing. PDF: embedded text layer only, never a render-and-OCR fallback in the same step. Images: OCR; container metadata (EXIF/XMP/PNG `tEXt`) is **rejected as evidence**, not deferred. Audio/video: caption track or speech-to-text. HTML/office/archives: out of scope |
| 3 | Quality and confidence | Nothing to measure today. Any future extractor must return the file's own authored text and keep #41's literal comparison; a low-confidence extraction is "could not evaluate", i.e. a non-match, never a partial match. A confidence floor is recorded together with the measured corpus that justifies it, not guessed here |
| 4 | Size, duration, performance | Existing 1 MiB cap unchanged. For a future format the cap applies to the extracted text and a separate cap applies to the compressed input. Recorded for that day: 200 PDF pages, 90 s wall clock per file, 30 s of audio/video, 1 OCR frame per second, memory no more than the text cap; per file, sequential, no parallelism. Exceeding any of them refuses the whole file |
| 5 | Error and no-match | Every refusal is a non-match, the run continues, the next rule is tried, no path-only fallback of the same rule, no partial text decides anything, an empty body is a refusal, and the format is decided before the file is opened so the answer does not depend on its contents. The reason is distinguishable at the seam, not in the output |
| 6 | Privacy and safety | Local only. No temporary file, no new persistence. Media bytes, extracted text, the refusal reason and any match position never reach the report, the JSON, the journal or a log. No decoder sandbox exists and none is claimed, which is itself a reason to defer recognisers |
| 7 | External services | None now, and none by default ever. The rule evaluation makes no request. A future service is allowed only with a recorded decision covering what is sent, terms, minimisation, an explicit opt-in, residency, credentials, cost and rate limits, error behaviour and an offline guarantee |
| 8 | I/O and caching | Unchanged: at most one read of the candidate per evaluation, the reader seam consulted once per opted-in rule, nothing kept past the call, no persistent cache and no match-result cache. A future extractor runs inside that single memoised read, refusal included |
| 9 | Explainability | Unchanged: rule label, `match_glob`, destination and the author's `reason`; JSON `rule` keeps exactly `name, match_glob, destination, reason`. No excerpt, offset, page or timestamp - not for a future format either. A refusal prints nothing. Dry run and execute share the one decision path |
| 10 | Compatibility and rollout | No change for a policy that already opts in: same formats, same read-once contract, same report, same journal `rule:<label>`. No new key, flag or schema marker. A future format is gated per format, with its minimum version and the same fail-closed note for older binaries |
| 11 | Test seam and fixtures | `RuleText` for "a path-only rule reads nothing", `LocalRuleText` for the single read, and `repo_policy::extract_text` returning `Result<String, TextRefusal>` for the reason. Fixtures are synthetic bytes built in the test, carrying a real signature and the needle itself |

### 1.1 Why no format is implemented now

The rule from the issue is "no new crate dependency". Checked against
`Cargo.toml`, the tree has no PDF parser, no image decoder beyond the
hand-written EXIF and PNG-dimension reader in `src/context/exif.rs`, and no
recogniser of any kind. So the options are:

- **PDF text layer** needs a parser (`Cargo.toml` has none). Deferred.
- **Image text** needs OCR (no dependency, no assumed `tesseract` binary).
  Deferred.
- **Audio/video text** needs demuxing for a caption track or a recogniser.
  Deferred.
- **Image container metadata** is the only zero-dependency option, because
  `src/context/exif.rs` already parses EXIF and PNG sizes for the classifier.
  It is rejected rather than deferred for four reasons: the metadata is written
  by a camera, an editor or another tool rather than by the author making a
  claim about the file; it is copied and forged easily, so a stale camera or
  location field misroutes every file that carries it; it holds third-party
  personal data (GPS, device identity, timestamps) that would become the
  decision's input, and a literal substring match on it would let a rule key on
  a person's location; and the reader returns typed fields, not prose, so there
  is no authored phrase for a literal substring to find.
- **Hand-writing a PDF text extractor** is possible in principle and out of
  proportion: it would be a new parser with no test corpus behind it, and a
  half-correct extractor produces false positives, which is the one outcome
  this field must not have.

Nothing in the tree is therefore implemented for media, and this record says so
instead of shipping a format that cannot be honest about its extraction.

## 2. What stays exactly as #41 decided

Pinned by the existing suites, not re-decided here:

- the three text extensions and the case-insensitive comparison of the
extension;
- one literal, case-sensitive substring, no trim, no folding, no normalisation;
- AND with `match_glob` and every `match_contains`;
- the 1 MiB cap checked from metadata before the open and again on the read;
- one read per evaluation, no persistent cache;
- a refused read is a non-match, never a path-only match and never "no content
  condition";
- the report shape (four JSON keys) and the journal id;
- the sibling-file decision (no sibling, no directory listing, no other file).

## 3. What would reopen a format

A format comes back only through its own recorded decision. The bar, in order:

1. **A named repository and a named file** whose placement depends on media
   text and cannot be expressed by a `match_glob` rule today. A hypothetical is
   not the bar; the #41/#16 sibling record sets the same standard.
2. **An extractor that needs no new dependency** (a parser already in the tree,
   or one the owner accepts adding with its licence, size and build cost), that
   returns the file's own text rather than metadata, and that does not spawn a
   binary unless the decision says so explicitly.
3. **A measured quality story**: a synthetic-but-realistic fixture set, the
   observed false-positive and false-negative rates, and only then a confidence
   floor for that format.
4. **A privacy answer** for the specific content type, including whether the
   extracted text may live in memory only (the default) and how a temp file
   would be created and removed if the parser needs one.
5. **The limits from decision 4 stated as in force** for that format, and the
   tests that prove a file at the limit is refused rather than truncated.
6. **Explainability unchanged**: the hit still prints four fields. A page
   number, timestamp or excerpt requires reopening decision 9 first, in the
   same deliberate way the sibling record requires for naming a sibling file.

Per format, the reopening condition is narrower:

| Format | Reopens when |
|---|---|
| PDF text layer | A named brief whose site is stated only on a page and whose path cannot say it; plus a parser without a new dependency or an accepted one |
| Scanned PDF / image OCR | The same case for a scan; plus a local recogniser with a measured accuracy story and an accepted per-page cost |
| Caption/subtitle file (`vtt`, `srt`) | A named repository where the sidecar itself is the candidate to route. It is plain text, so the work is one entry in the extension list plus the README wording - which is why it waits for a case rather than being added speculatively |
| Audio/video (speech or caption track inside the container) | A named recording whose placement depends on what is said in it; needs demuxing or a recogniser, plus the privacy answer for voice |
| Image container metadata | An author writing the site into a named metadata field, accepting that the field is forgeable and may carry other people's personal data |
| HTML, office, archives | Not in any release under this field: markup or a zip member would need its own extraction contract, and a literal substring over markup matches attributes and template boilerplate |

## 4. The seam: `TextRefusal`

What the code gained (behaviour-preserving, `src/repo_policy/mod.rs`):

```rust
pub enum TextRefusal {
    UnsupportedFormat,
    NotAFile,
    TooLarge,
    Unreadable,
    NotUtf8,
    Empty,
}

pub fn extract_text(file: &Path) -> std::result::Result<String, TextRefusal>
```

`LocalRuleText` now calls `extract_text(...).ok()`, so the rule-level contract is
byte-for-byte the one #41 shipped: `None` means "not evidence", and
`Rule::matches` turns it into a non-match. The reasons exist so that

```text
refused          -> Err(TextRefusal::UnsupportedFormat)      // a .png
present, absent  -> Ok(body) with body.contains(needle) == false
```

are two distinguishable facts, and so that a new format has to answer "which
content did you extract, and why did you refuse" rather than returning `None`
from an `if` chain. There is deliberately **no media variant**: a format nobody
decided cannot be named, so "no default media format list is assumed" is
structurally true and the extension list stays the only gate.

Why the reason does not travel further: decision 9 keeps the report at four
fields, and #41 decided that a refused read is a non-match so that no rule can
depend on "could not evaluate" and no author is tempted to read "the tool could
not open it" as permission to fire. A third user-visible state would reopen
that decision, and it is not reopened for media either. The acceptance
criterion "distinguishable, per the recorded decision" is therefore met at the
extraction seam (and pinned by tests), not in the output.

The extension check runs before the file is touched, so a `.png` that does not
exist and a `.png` that is 4 GiB both refuse as `UnsupportedFormat`: the format
verdict does not depend on the file's contents, and no media byte is read to
decide it.

## 5. Tests, scenario by scenario

New: `tests/v137_repo_policy_media_scope_test.rs` (integration) plus unit tests
in `src/repo_policy/mod.rs`.

| Acceptance scenario | Pinned by |
|---|---|
| The text and Markdown release in #41 is unchanged | `v111_repo_policy_test` (17), `v125_repo_policy_content_test` (8), the 12 `repo_policy` unit tests from #41, all untouched and green |
| No media format is silently assumed supported | unit `a_media_format_is_refused_before_the_file_is_touched` (PNG, PDF, MP4, MP3 carrying the needle, all `UnsupportedFormat`); integration `v132_a_media_candidate_is_never_a_silent_path_only_match` (a policy whose only rule opts in decides *nothing* for five media candidates: `Ok(None)`, not the rule) |
| Path-only rules never trigger media extraction | unit `a_path_only_rule_reads_nothing_from_a_media_file` (the recording reader is called 0 times for a `.mp4` and a `.png`); integration `v132_a_path_only_rule_performs_no_media_read` (the same through `repo_policy::load` + `matching_rule`) |
| A failed extraction is never reported as a content match, and is distinguishable from an absent substring | unit `a_refusal_is_distinguishable_from_an_absent_needle` (`Err(UnsupportedFormat)` for the `.pdf`, `Ok` + `!contains` for the text, same non-match for the rule); integration `v132_a_media_refusal_is_not_the_needle_being_absent` through the public `extract_text` |
| Declared limits stop unbounded work | unit `every_refusal_has_a_named_reason` (over the cap, empty, non-UTF-8, missing, directory); #41's `v125_an_oversized_file_is_never_content_matched`. No media limit is in force because no media format is read, and this record says so rather than testing a number nothing enforces |
| Reports do not leak media content | integration `v132_a_media_candidate_reports_the_path_rule_and_not_the_bytes` (CLI, dry run and JSON: the path-only rule decides, the content rule is never named, the needle never appears) |
| External services are optional, default local | no test asserts a network call because there is none; the media tests run with no key configured and no network, which is the offline guarantee for this release |
| Implementation starts only after the design is recorded | this file, with §3 naming the reopening conditions for every format |
| Tests are deterministic and use no user media | every fixture is bytes written by the test, sandboxed under `target/`, with the extension-typed signatures inline; no committed binaries, no absolute paths outside the sandbox, no network |

## 6. Verification

Run 2026-12-01 in the plan's own worktree, on the tree this record describes.

```text
cargo fmt --all -- --check
  exit 0
cargo clippy --all-targets --all-features -- -D warnings
  exit 0
cargo test --all-targets --all-features
  exit 0; 91 test binaries, 1332 passed, 0 failed
cargo test --all-features --lib repo_policy
  test result: ok. 31 passed; 0 failed   (26 before this record; +5)
cargo test --all-features --test v137_repo_policy_media_scope_test
  test result: ok. 4 passed; 0 failed
cargo test --all-features --test v125_repo_policy_content_test
  and --test v111_repo_policy_test: unchanged and green
```

The new tests, by name:

| Test | What it pins |
|---|---|
| unit `a_media_format_is_refused_before_the_file_is_touched` | PNG, PDF, MP4 and MP3 fixtures carrying the needle are all `UnsupportedFormat`, while the same bytes as `.md` are `Ok` text - so the refusal is about the format, not the bytes |
| unit `every_refusal_has_a_named_reason` | the six reasons: `.mov` → `UnsupportedFormat`, a directory named `notes.md` → `NotAFile`, over the cap → `TooLarge`, empty → `Empty`, non-UTF-8 → `NotUtf8`, missing → `Unreadable` |
| unit `a_refusal_is_distinguishable_from_an_absent_needle` | `Err(UnsupportedFormat)` for the `.png` versus `Ok` + failing `contains` for the text, and the rule returns `None` for both (no third user-visible outcome) |
| unit `a_path_only_rule_reads_nothing_from_a_media_file` | a rule without the field decides `.mp4`, `.png` and `.pdf` with the recording reader called 0 times |
| unit `the_local_reader_reuses_a_refusal_within_one_evaluation` | a refusal is memoised like a text: a file rewritten to be valid between two calls of one evaluation is still refused, so K opted-in rules cost one refusal. Verified by mutation - restoring the early return that skipped the memo write makes this test fail |
| integration `v132_a_media_candidate_is_never_a_silent_path_only_match` | a policy whose only rule opts in decides *nothing* for five media candidates (`Ok(None)`), i.e. no path-only fallback of that rule |
| integration `v132_a_path_only_rule_performs_no_media_read` | the same through `repo_policy::load` + `matching_rule`, with a panicking recording reader: zero calls |
| integration `v132_a_media_refusal_is_not_the_needle_being_absent` | the distinction through the public `extract_text` |
| integration `v132_a_media_candidate_reports_the_path_rule_and_not_the_bytes` | CLI dry run in text and JSON: the path rule is named, the opted-in rule is never named, the needle never appears |

Disk: `cargo clean` was run in this worktree only, after capturing the results
above (free space is tight). No other worktree's `target/` was touched.

## 6.1 Files changed

| File | Change |
|---|---|
| `documents/plans/dev/20261201d-repo-policy-media-scope.md` | this record (new) |
| `src/repo_policy/mod.rs` | module doc points here; `TextRefusal` + `extract_text` added; `read_supported_text` folded into them; five unit tests |
| `src/repo_policy/toml.rs` | the field's doc comment says no media format is read, with a pointer here |
| `tests/v137_repo_policy_media_scope_test.rs` | four integration tests (new) |

No behaviour change for any policy: the same formats, the same read-once
contract, the same report shape, the same journal id. No dependency, no network,
no new key.

## 7. Records this decision touches

- `src/repo_policy/mod.rs`: module documentation now points here for media
  instead of saying "another issue covers them", and the refusal reasons are a
  type.
- `src/repo_policy/toml.rs`: one clause added to the field's doc comment so the
  schema doc and the module doc agree on media.
- `README.md` (line ~572), `.github/skills/kaseifu/SKILL.md`,
  `src/skill/kaseifu/SKILL.md`, `CHANGELOG.md`: **checked, unchanged**. They
  already say the reader takes UTF-8 plain text and Markdown and does not read
  PDF, images or video, which is exactly what this record decides. The SKILL
  files and `CHANGELOG.md` also carry unrelated uncommitted work in this
  worktree, so they are not touched.
- `20261128b-repo-policy-content-matching.md`: not touched; it is the dated
  record of the #41 implementation and this record contradicts none of it.
- `20261201c-repo-policy-sibling-evidence.md`: not touched; decision 2 (no
  sibling evidence) is the input here, and the media answer keeps the same
  evidence set.
