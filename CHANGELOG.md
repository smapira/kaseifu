# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **`kaseifu upload` sends files and folders to Amazon S3 and leaves the local
  copy in place (issue #68).** Every destination kaseifu had until now was a
  local directory; the only path off the machine was the Jev request, which
  carries words and never a file body. `upload <PATH>... --to
  s3://<bucket>[/<prefix>]` copies regular files **and folders** (a folder is
  walked, and its own name stays in the key: `upload ~/Pictures/2024 --to
  s3://bkt/backup` sends `backup/2024/a.png` and `backup/2024/sub/b.png`), is a
  dry run by default, and sends only with `--execute`; `--overwrite`,
  `--region` and `--endpoint-url` complete the command. An existing object is
  never replaced: each file is sent with `If-None-Match: *`, so that one item
  fails, the other files still go, and `--overwrite` is the opt-in that
  replaces one - which is why it is opt-in, a replaced object cannot be brought
  back. One `PUT` per file, at most 5 GiB (a larger file fails with the reason;
  multipart is a separate change); buckets are not created. A symbolic link is
  not followed and is reported as `skipped`, a folder with nothing to send as
  `empty` (S3 has no directories), and two paths on one key stop the run before
  any transfer. The dry run is the confirmation, as with `move --execute`: it
  reads no credential, builds no client, sends nothing, and prints the bucket,
  the key, the size, the content type and the region when one is readable.
  Signing, retries and streamed bodies are `aws-sdk-s3`'s (owner decision,
  2026-12-12: "車輪の再発明は不要"); credentials come from that SDK's default
  chain and are never a flag, never printed and never written, with one line of
  guidance when the chain finds none. Nothing is journaled and `undo` never
  deletes a remote object, which the help, the reference page and the agent
  skill all state. `src/upload/{mod.rs,plan.rs,s3.rs}`,
  `src/presentation/renderers/upload.rs`, `src/main.rs`,
  `tests/v145_upload_s3_test.rs`.

## [0.17.0] - 2026-12-12

> **Breaking for scripts that call `kaseifu scan`.** The subcommand is gone
> (issue #49); `watch` is unchanged and `kaseifu skill install --scan DIR` still
> exists.

### Added

- **A body query that matched nothing is asked once more with three terms
  (issue #67).** `mdfind` ANDs the terms it is given, so a long body query is as
  strict as its length: a sibling that shares most of the target's words is
  hidden by the one word it lacks, and the query returned nothing at all. The
  scan now takes one second attempt, and only when all three hold - the first
  attempt returned no file, the query came from the document body, and it
  carried more than three terms. The retry uses the first three terms, which is
  where the measured corpus put the boundary: the sibling appeared at three
  terms and disappeared at five, and raising the cap to five left the test split
  at 2 of 6 while three reached 4 of 6
  (`documents/plans/dev/20261212f-issue67-body-term-limit.md`). It never
  repeats - an input that already matched keeps its full query, so a working
  input cannot start pulling unrelated files - and name-and-metadata queries,
  whose terms are a short file name already, are never retried. The product
  path and the benchmark both scan through `scan_similar_files_with`, so the
  measurement and the shipped behaviour cannot drift apart. The price is one
  extra `mdfind` call, paid only by inputs that returned no candidate at all
  (measured at 100-190 ms).
  `src/discovery/similarity.rs` (`retry_applies`, `scan_similar_files_once`).

- **A document's own text is read through the macOS Spotlight importer, so
  Discovery and `match_text_contains` see PDF, DOCX, HTML and RTF bodies (issue
  #63).** The reader understood only `.txt`, `.md` and `.markdown`, so a PDF's
  words never became query terms and a content rule could not key on them, even
  though Spotlight itself indexes those formats and finds their siblings. The
  text is now asked of the importer for that one file (`mdimport -t -d3`), which
  extracts it locally and does not add the file to the index; `mdls` was measured
  and returns `(null)` for `kMDItemTextContent` even for an indexed file, so the
  index cannot be read back. Caps: 20 MiB of input (checked from metadata before
  the importer starts), 1 MiB of extracted text, 15 s per file; a timeout kills and
  reaps the child. The cap was 5 s until CI showed that a cold importer
  exceeds it on the first document of a run, so it now covers that start. Two refusals are named (`ImporterUnavailable`, `Timeout`) and a
  document with no text layer is `Empty`, so a scanned PDF falls back to the file
  name instead of matching on scraped bytes. Images, audio and video stay out of
  scope (the image importer reports no text for a picture with drawn text) and the
  policy that opts into `match_text_contains` widens with the same reader, which
  is recorded in `documents/reference/safety.md`. `tests/v142_document_body_text_test.rs`.

- **`kaseifu policy add` writes a `.kaseifu.toml` rule, and `policy list`
  reports what it holds (issue #60).** A caller that built the file itself had
  to know that every value is a quoted TOML string; a missing quote surfaced as
  a parser message with no next step. `policy add` takes text, writes every
  value quoted, appends one `[[rule]]` after the bytes already in the file
  (comments, rule order and quote style survive) and writes nothing without
  `--write`. The rule is compiled by the same code that reads a policy and the
  whole file is parsed again before the run succeeds: a rule that would not
  compile, a duplicate label, a destination outside the policy root, or a file
  that already fails to parse is refused and the file is unchanged. The write is
  atomic and re-checked from disk, and a failure restores the previous bytes.
  `policy list` prints the rules `organize` loads. The parse failure from the
  same issue also carries a hint line naming the missing quotes
  (`f2d3ccb`). `tests/v141_policy_add_test.rs`.

- **CLI help points at the embedded agent skill, and `kaseifu skill show`
  prints it (issue #58).** `kaseifu --help`, `kaseifu -h` and `kaseifu help`
  now name the two ways to get the file: `kaseifu skill show` prints it and
  `kaseifu skill install --to <DIR> --write` places it at
  `.github/skills/kaseifu/SKILL.md`. `show` writes nothing and reads no
  repository copy, so an edited or stale copy never changes what it prints; the
  bytes are the embedded skill, which is also what `install --write` places.
  `--format` does not apply to `show` (the file is printed verbatim), so the
  `--format` help names `skill install` and `skill check` instead of all of
  `skill`. `tests/v139_skill_show_help_test.rs`.

- **`cluster --by-date` files a folder's files into date folders (issue #50).**
  The mode is opt-in: without the flag, `cluster` is unchanged (same preview,
  JSON keys and meanings, destination choice, journal rows and exit code). With
  it, every member goes into `<base>/YYYY-MM-DD` - one folder per day, one level
  below the base (issue #61) - where `<base>` follows the existing rules (the OS
  standard folder for the file's kind, `--to <base>`, or the scanned directory
  with `--in-place`) and the date is the file's own
  modification time, its creation time when that is unusable, as a local
  calendar day. Nothing is model-named, so the same members and dates produce
  the same folders and the same order on every run; a file with no usable date
  (`1970-01-01` is the "clock was never set" sentinel) is reported as `undated`
  and left in place instead of being dated with `now`. The mode builds folders
  by definition, so it does not need `--create-dir`; it reuses an existing date
  folder rather than making a timestamped sibling, keeps the never-overwrite
  rule per file, refuses a regular file where a date folder has to go, and
  journals the run as one batch so `undo --batch <id>` restores the files and
  removes only the folders that run created and only while they are empty. A
  directory level that two groups of one run share (`<base>`, or `<base>/png`
  in the type modes) is now journaled once per run instead of once per folder,
  so `undo` never holds a row for a directory it has already removed; the undo
  output and the files are unchanged.
  `--by-type`, `--min`, `--max`, `--include-folders` and
  `--name-source auto|model` do not apply and are refused instead of being
  ignored. The JSON gains `by_date`, `groups[].date` and `undated` (additive).
  `tests/v132_cluster_by_date_test.rs`.

- **A repository policy rule can opt in to the file's own text (issue #41).**
  `match_text_contains` takes one literal string and adds it to the rule's
  conditions: `match_glob` (and any `match_contains`) must still match first, so
  a rule only looks at the body once its path already fits. It is opt-in per
  rule - a policy that never uses the field performs no I/O, exactly as before.
  The text condition is deliberately narrow: UTF-8 plain text and Markdown only
  (`.txt`, `.md`, `.markdown`), a case-sensitive substring with no trimming or
  Unicode normalisation, at most 1 MiB, and no PDF, image, video or OCR support.
  A file that cannot be read is a non-match rather than a path-only match, so the
  next rule is tried and a wrong destination is never used silently. The body is
  read at most once per decision and never printed: the report keeps the rule
  label, pattern, destination and the author's `reason`, so the policy says in
  `reason` that the content condition decides it. A kaseifu that predates the
  field refuses the policy (unknown key) and moves nothing.
  `tests/v125_repo_policy_content_test.rs`.
- **The standard-folder prior says what it is, in the words the classifier reads
  (issue #24).** An unindexed PNG produced 21 candidates with the prior last and
  the classifier answered `NONE`, while an unindexed ZIP produced the prior alone
  and was answered `REVIEW`; the payload described both as
  `Directory: … — 0 related file(s); evidence: standard folder for pictures
  (prior)`, which reads like a folder the index searched and found empty and uses
  a word (`prior`) that says nothing about the file's type. The prior's reason is
  now `standard folder for pictures (type default for png)` - the folder it is,
  and the extension it answers for - and its choice description states its basis
  instead of a related-file count it can never have. When a prior is offered, the
  `destination` question gains one instruction sentence saying that its empty
  evidence says nothing about fit and that it is the choice when no other
  candidate fits the file's subject. Candidates, ids, order, scores and the
  `NONE` option are unchanged, so a recorded decision keeps its meaning; a
  request without a prior is byte-identical to before. Path-shape coefficients
  and thresholds are untouched (that calibration is issue #23).
  `tests/v136_prior_presentation_test.rs`, `tests/v118_known_user_dirs_test.rs`.

- **`kaseifu-bench run` times the body index it builds and records its size
  (issue #44).** A BM25 or TF-IDF run now records
  `diagnostics.body_index` with `build_ms`, `indexed_docs`, `terms`,
  `postings` and `index_bytes`, and prints one `index:` line in the text
  report. `build_ms` is a timer around the corpus read and the index
  construction alone, so index-build time is no longer a subtraction of query
  latency from wall time; `auxiliary.latency_ms` keeps the query figure. The
  byte count is what the built structure holds (term text, posting pairs, the
  per-document arrays and document ids), counted from its own lengths rather
  than the allocator's capacity, so two runs over the same corpus and
  `--bm25-max-docs` record the same value; `max RSS` remains the separate
  process figure. The block is absent for every other system, so their reports
  are unchanged, and a report written before the field parses as before.

### Changed

- **Short function words of Arabic and Russian are dropped from a body query
  (issue #64).** A space-separated query is ANDed, so a two-character Arabic
  particle or a one-character Cyrillic preposition narrowed the result by itself.
  Measured 2026-12-12 on an isolated indexed volume, one topic per language with a
  sibling that shares every content word and lacks only the function word (3
  documents each, the third being the false-positive check): Arabic `في` and
  Russian `о` went from 1 of 3 documents (sibling 0 of 1) to 2 of 3 (sibling 1 of
  1) once the particle was dropped, while no unrelated document was retrieved
  either way. Vietnamese `đá` did not move (2 of 3 both ways), so the accented
  Latin words keep their terms - a rule that changes no score only costs recall.
  The rule is the script-and-length approximation rather than a vocabulary list,
  because both scored the same and a list per language is a maintenance cost: a
  run made only of Arabic letters of at most two characters, or only of Cyrillic
  letters of at most one, is dropped; numerals, mixed runs and longer content
  words are untouched. Measured numbers and the rejected options are in
  `documents/plans/dev/20261212d-issue64-language-stopwords.md`.

- **A text file that is not UTF-8 is decoded instead of refused, so a policy rule
  stops missing silently (issue #65).** `match_text_contains` read only UTF-8, so a
  Shift_JIS or EUC-JP document bound no rule and the miss was invisible; the body
  reader now honours a byte-order mark (UTF-8, UTF-16LE, UTF-16BE, and a UTF-32
  mark is refused rather than read as UTF-16), takes valid UTF-8 as it is, and
  decodes Shift_JIS or EUC-JP when the detector names one of them. Bytes with a NUL,
  or a decoded body that is mostly control characters, are refused as `Binary`, and
  a Western single-byte guess is refused on purpose: decoding anything into text
  would let a rule match on an image or an archive. Dependencies: `encoding_rs` was
  already built for this binary (reqwest uses it for HTTP charsets), and
  `chardetng` (57 KB of source, MIT OR Apache-2.0, no dependencies of its own) picks
  between the two Japanese encodings. Discovery gains only in a **mixed** folder - a
  folder where every document is Shift_JIS has no body text in the Spotlight index
  at all, measured 0 of 2 documents against 2 of 2 as UTF-8, so decoding the target
  cannot add candidates there. Measured on an isolated volume: a Shift_JIS target
  went from no Spotlight candidate to two directories, and the index still carried
  only the UTF-8 bodies (3 of 4 files). `documents/reference/discovery.md` and
  `safety.md` record both effects. `tests/v143_legacy_encoding_test.rs`.

- **A Han-only body is queried with two-character pairs, and a Thai body falls
  back to the file name (issue #62).** A body written only in Han - Chinese, or a
  Japanese heading without kana - was one term (the whole run), which the index
  does not hold as a word: measured on an isolated indexed volume it retrieved
  none of the target's siblings (0 of 1) while three of its two-character pairs
  retrieved the one sharing a two-character word (1 of 1) and added no unrelated
  document. Such a body now yields those pairs, capped at the existing three
  terms and searched with the OR form the rule already used. A run containing
  Thai is dropped instead: the index and the query side segment Thai differently,
  so the whole-body term matched none of seven measured Thai documents - not even
  the one it came from - and every prefix wildcard length measured was erratic
  (2 of 3 siblings at four characters, 0 of 3 at seven, one query matching five of
  six documents), so a Thai-only body falls back to the file name and metadata
  rather than sending a term that cannot match. Japanese bodies with kana are
  unchanged; the rejected prefix option and its numbers are in
  `documents/plans/dev/20261212b-issue62-non-spacing-scripts.md`.

- **A body written in Han or Katakana ORs its terms instead of ANDing them (same
  #55 follow-up).** `mdfind` ANDs the terms it is given, so the three-term rule
  still returned almost nothing: measured on an isolated indexed APFS volume, it
  retrieved no sibling document for either Japanese body (0 of 3), while the
  same three terms, one `kMDItemTextContent == '<term>'` condition each and
  ORed, retrieved all three and two of three. A bare `||` between words is not
  an OR (`東京 || 会社` matched nothing); the attribute form is, and each
  condition matches like the bare word it replaces. Only body terms take the OR
  shape - file-name and metadata terms are searched across every field, so a
  content predicate would narrow them by mistake - a term the query language
  would misread keeps the whole query in the word form instead of being dropped,
  and ASCII-only bodies are untouched, so the measured TREC comparison does not
  move. The query source is now carried into the search
  (`QueryTermSource`), which is how the builder knows a term came from a body.
  `src/discovery/similarity.rs`, `src/discovery/query_terms.rs`,
  `src/discovery/mod.rs`, `src/benchmark/systems.rs`,
  `documents/reference/discovery.md`, `src/skill/kaseifu/SKILL.md`,
  `.github/skills/kaseifu/SKILL.md`.

- **A body written in Japanese is searched as whole script runs, capped at three
  terms (issue #55 follow-up).** The #51 body rule split at non-alphanumeric
  characters only, so a Japanese sentence became one long term; `mdfind` ANDs
  the terms it is given and Spotlight segments each of them again, so such a
  query matched almost nothing. The body is now cut at script boundaries (Han,
  Hiragana, Katakana, Latin/digit), and Han, Katakana and Latin/digit runs are
  used **whole**, never as character bigrams. The reason is measured on an
  indexed APFS disk image: Spotlight matches word prefixes only, so a query that
  starts mid-word never matched (`京都` inside `東京都`, `ーヒ` inside
  `コーヒー`), while word prefixes did (`東京`, `コー`); an earlier bigram plan was
  withdrawn for that reason. Hiragana-only runs are dropped, because particles,
  auxiliaries and okurigana collect there (`に`, `の`, `います`) and match every
  document; the documented cost is that a content word written only in Hiragana
  (`かんたん`) is no longer searched. A body that yields a Han or Katakana run
  carries at most **3** terms (`CJK_BODY_QUERY_TERM_LIMIT`), because the term
  count, not the split, is what makes the AND strict: on the measured
  four-document corpus a two-term query returned two files and a three-term query
  one. (These bodies are ORed instead of ANDed now - see the entry above - and
  the cap is what keeps that OR short.) A Latin/digit-only body keeps the
  20-term limit (`BODY_QUERY_TERM_LIMIT`)
  and its order, so an ASCII body produces exactly the terms it did before. The
  ranking (frequency, then code point) and the English stopword list are
  unchanged, and the policy path was not touched: `match_text_contains` is a
  substring test over the path, not a tokenizer. `src/discovery/query_terms.rs`,
  `src/discovery/mod.rs`, `src/benchmark/systems.rs`,
  `documents/reference/discovery.md`,
  `documents/plans/dev/20261201b-discovery-body-term-normalization.md`,
  `documents/plans/dev/20261205c-non-ascii-proposal.md`,
  `src/skill/kaseifu/SKILL.md`, `.github/skills/kaseifu/SKILL.md`.

- **Discovery queries with the document's own body (issue #51, owner decision).**
  A run with no flag now builds its Spotlight query from the target document's
  own body when that body yields terms, and from the file name and metadata when
  it does not: the body is a `txt`, `md` or `markdown` file in UTF-8 up to 1 MiB
  (the same reader and refusals `match_text_contains` uses, so a PDF, an image,
  an unreadable or oversized file, and an empty file all get the file-name
  query), SGML markup and entity references are removed, the text is normalized
  (NFKC, lower case), English stopwords are dropped, and up to 20 of the most
  frequent remaining words are searched. This is the rule issue #51 decided for
  the benchmark, moved into the product (`src/discovery/query_terms.rs`) and
  shared with the benchmark instead of copied there, because the owner directed
  that the product use it. A file with no text keeps exactly the query it had,
  so its candidates do not change. There is no new setting and no new flag. The
  debug log now reports the term source and the term count instead of the words,
  because a term can be a word from the user's document; the benchmark's
  `--discovery-terms` values keep their meanings, and their help text,
  information source and constraint line now say which rule each one runs
  (`metadata` is the pre-2026-12-02 product rule, `body-sanitized` is the #51
  rule without the fallback). `src/discovery/query_terms.rs`,
  `src/discovery/mod.rs`, `src/discovery/similarity.rs`,
  `src/benchmark/systems.rs`, `src/benchmark/run.rs`, `src/benchmark/cli.rs`,
  `src/benchmark/calibration.rs`, `examples/discovery_body_query.rs`.

### Removed

- **The `scan` subcommand is gone (issue #49).** It printed a target banner and,
  with `--format json`, one document whose status said the scan was not
  implemented: a public command that advertised a directory scan kaseifu cannot
  do, while `watch` already monitors a directory. `kaseifu scan <dir>`,
  `kaseifu scan --help` and `kaseifu --format json scan <dir>` are now an unknown
  subcommand (usage on stderr, exit 2, no banner and no document). This is a
  deliberate CLI break for scripts that called it. `watch` is unchanged, and
  `kaseifu skill install --scan DIR` is a different, implemented flag that stays.
  `tests/v070_zero_config_p1_help_test.rs`,
  `tests/v099_json_undo_scan_watch_test.rs`,
  `tests/v103_debug_scenarios_w2w3_test.rs`,
  `tests/v106_debug_scenarios_w4w5_test.rs`.

### Fixed

- **`undo` restores a move that was made with a relative path (issue #59).**
  The journal stored the source path exactly as the user spelled it, so
  `kaseifu organize note.md --execute` recorded `note.md` beside an absolute
  destination, and the later `kaseifu undo` could not tell which directory that
  meant: it reported an empty path as unusable and left the file in the
  destination. Journal rows now store both paths absolute (not canonicalized:
  symbolic links are kept, `..` is left as written), so a move is reversible
  from any working directory; the same holds for `move`, `cluster`, `label` and
  `organize --to` runs, which record through the same writer. A row written
  before this build still holds the old spelling: `undo` refuses it with the
  recorded value, the journal's other end and the next command, instead of
  guessing a directory from the one it happens to run in (a relative source
  would restore into that directory; a relative destination would move whatever
  sits there).
  `tests/v140_relative_path_undo_test.rs`.

- **A normalized candidate sidecar says what it dropped (issue #32).** The
  file-choice payload and the rerank shortlist already came from one canonical
  builder (manifest order, the input excluded, unknown ids and repeats dropped,
  then the cap), but the normalization was silent: a sidecar holding repeats or
  ids the corpus does not have produced a different candidate count with
  nothing in the output to explain it. The run now records
  `diagnostics.candidate_normalization` with three counts - repeats, unknown
  ids, the input document - and prints one operator line when any of them is
  non-zero. A run that consumed a candidate sidecar always records the field
  (zeros included), so a clean sidecar is still distinguishable from a run that
  took none; a report written before the field exists still parses.
  `tests/v016_trec_jev_file_choice_test.rs`,
  `tests/v133_bench_json_success_test.rs`.
- **A Jev run with nothing to send is refused instead of reported as a zero
  score (issue #33).** `kaseifu-bench run --system jev` skipped every input
  without a candidate set while building its requests, so a broken candidate
  sidecar produced a 0-request preflight with exit 0, the live path accepted it
  (`0 == 0`), and the evaluation loop still recorded a `hit = false` row per
  manifest input: a success report reading `evaluated > 0` with Hit@1 0.0 for a
  run that sent nothing. Both the dry run and the live preflight now refuse a
  plan with no eligible input before writing an artifact or making a call,
  naming the reason (no candidate set, no corpus file, empty manifest) and
  exiting non-zero; a preflight that covers no request no longer counts as
  coverage of a non-empty manifest. A manifest input without a candidate set is
  no longer an evaluated row either: it is skipped and reported in
  `diagnostics.jev_live.inputs_without_candidates`, so a run with some eligible
  inputs still completes and `evaluated` counts only the requests actually
  sent. A document without a `<TEXT>` body stays eligible in body mode and is
  still reported through `inputs_without_body`.
  `tests/v129_jev_no_eligible_input_test.rs`,
  `tests/v016_trec_jev_file_choice_test.rs`.
- **A stopped live Jev run keeps what it completed (issue #30).**
  `kaseifu-bench run --system jev --jev-live` discarded everything it had done
  when it stopped: a fatal authentication/API/server/configuration/
  invalid-response error and three consecutive transport failures returned an
  error, and the run JSON, the CSV and the candidate sidecar were written only
  after a successful return, so how many requests were sent and what they cost
  was lost. A stopped run now writes all three artifacts at the same private
  paths as a completed one, covering exactly the rows it completed, with
  `diagnostics.jev_live.stop_reason` naming why it stopped (`authentication`,
  `api`, `server`, `configuration`, `invalid-response`, `transport-failures`).
  The stop reason and the partial aggregate go to stderr, the exit code stays
  non-zero, and `--format json` still prints exactly one report document on
  stdout. A stop before any row completed leaves `evaluated` at zero and is not
  written as a success. A report written before this change still parses (the
  field defaults to "completed", which is what it was).
  `tests/v128_jev_live_stopped_run_test.rs`,
  `tests/v016_trec_jev_file_choice_test.rs`.
- **A live Jev run verifies its reviewed payload before it touches a key
  (issue #35).** `kaseifu-bench run --system jev --jev-live` resolved
  credentials first - including the Keychain fallback - and compared the
  reviewed preflight only afterwards, so an unreviewed payload or model was
  discovered after the key had been read and after an `auth:` line had
  disclosed where it came from. The preflight (model alias, payload mode, D2D
  manifest, candidate sidecar, every payload hash) is now verified before any
  credential is resolved, using the credential-free model alias the dry run
  builds the bytes with; the identity is re-checked against the resolved alias
  once the key exists, so the gate still covers the alias the call sends. The
  live path also refuses a key source other than `KASEIFU_KEY_SOURCE=env`, so
  `auto` can no longer fall back to the Keychain for a benchmark run, and it
  refuses a metadata-only run: `--jev-include-body` is required. No secret and
  no key material is printed on any of these paths.
  `tests/v127_jev_live_gate_order_test.rs`.
- **Benchmark artifacts name documents, so they are owner-only (issue #36).**
  The run JSON, the per-input CSV and the candidate sidecar were written with
  `std::fs::write`, leaving them `0644` under the usual umask even though they
  name source and predicted doc ids; only the payloads were `0600`. Every run
  artifact now goes through one helper that sets `0600`, tightens a file an
  earlier version left loose before replacing it, and creates `runs/` as `0700`.
  Confirmed against a real run: `runs/candidates-spotlight-*.json` was `0644`.
  `tests/v134_bench_artifact_modes_test.rs` runs the binary with `umask 000` and
  reads the modes back from disk: `0600` for every artifact, `0700` for `runs/`.
- **A `--jev-*` flag outside `--system jev` is a usage error (issue #37).**
  `--jev-dry-run` with `--jev-live`, and `--jev-preflight` without `--jev-live`
  or with `--jev-dry-run`, are refused by clap; a Jev flag given to another
  system is refused before anything is read, naming every flag and the system.
- **A docno cannot break the Spotlight probe (issue #38).** The gate built
  `kMDItemFSName == "<name>"` from the scattered file name without escaping, and
  the scatter step allowed `"`, so a docno could end the query literal and change
  what the gate looked at. Query literals are escaped in one place and the
  scatter name check now refuses `"` alongside `\\`, `:` and the separators.
  Thanks to [@Aadithya-kl](https://github.com/Aadithya-kl), whose pull request
  #45 reported the same gap and refused the quote at the scatter and ingest
  steps.
- **`--format json` keeps stdout for the document (issue #34).** The run
  diagnostics (gate, auth, model, payload, preflight, each live call, the
  summary) and the text report went to stdout, so `kaseifu-bench run ... --format
  json` could not be parsed as one JSON document. They now go through one
  channel that writes to stderr in JSON mode and to stdout in text mode; the
  document is still written to stdout exactly once.
  `tests/v126_bench_json_stdout_test.rs` covers a refused run, and
  `tests/v133_bench_json_success_test.rs` a completed body-only run, a completed
  dry run and a completed live run, parsing the whole of stdout as one document
  each time and the diagnostics on stderr.
- **`<TEXT>` body extraction and `JevLiveInput`'s `Debug` say what they do
  (issue #40).** The doc comment claimed no `<HEADLINE>` could reach a body,
  which only holds when the headline sits beside `<TEXT>`; inner markup is
  returned as written and a nested `<TEXT>` is not tracked. The comment now
  states the real guarantee, and tests pin the nested and inner-markup shapes.
  `JevLiveInput`'s `Debug` printed the per-document id and the whole context; it
  now prints only the payload size and digest, the payload mode and the
  candidate count.
- **`tools/trec` containment folds case in one place (issue #39).** The
  repository guard compared raw strings while the output guard compared
  `casefold`ed ones, so on APFS a path spelled with different capitalisation
  could pass the repository check. Both now use one helper.
- **A benchmark test fixture no longer collides with itself.** Two unit tests
  shared `kaseifu-bench-lossy-<pid>` in the temp directory, so one deleted the
  other's files and the suite failed intermittently.

- **`cluster` files the files that sit directly in a standard folder (issue #29).**
  The already-filed test asked about the kind root (`~/Downloads`), not the folder
  the file would land in (`~/Downloads/<extension>`), so every file directly under
  a standard folder counted as "already in the destination" and never moved: on the
  owner's real `~/Downloads` four zips stayed put although `~/Downloads/zip`
  existed, and `cluster ~/Documents` / `cluster ~/Pictures` were no-ops. A member
  now counts as already filed only when it is inside the folder it would move into
  - the type folder, or the kind root itself for a group nothing types, which keeps
  the old answer for untyped files. `--recursive` on a standard folder therefore
  gathers from its subdirectories instead of doing nothing. `tests/v124_cluster_placed_test.rs`.
- **An answer that breaks the file-choice contract is not a transport failure
  (issue #31).** `rank_live_answer` dropped the `validate_file_choice_answer`
  error and returned a degraded prediction, and the caller counted every
  degraded row in the transport streak, so three unoffered choices stopped the
  live run with "stopping live jev after 3 consecutive transport failures" and
  the validation reason was lost. `JevLiveStats` now keeps
  `transport_failures` and `invalid_responses` apart (a report written before
  this change holds one `failed` count, which reads back as transport), the
  answer's kind (`unoffered-choice` / `unoffered-probability-key`) is recorded
  without the value the model sent, and the run stops on the first invalid
  answer with that reason, as the documented invalid-response contract says.
  Three consecutive transport failures still stop the run, and the stop reason
  is recorded on `JevLiveStats` for the change that persists a stopped run
  (#30). `tests/v016_trec_jev_file_choice_test.rs`.

## [0.16.0] - 2026-11-10

> **Breaking for `cluster`.** Up to v0.15.0 a run created `<dir>/<name>/`
> folders inside the scanned directory; it now files each file into the OS
> standard folder for its type and creates nothing. Scripts that read the plan
> or relied on those folders must pass `--create-dir --in-place` (the #26 shape)
> or `--create-dir` (named folders under the type folder). The text report, the
> destinations and the JSON `groups[].name` (`null` when no folder is made)
> change with it, and `--min`, `--max`, `--by-type`, `--name-source` and
> `--in-place` are now refused without `--create-dir`.

### Changed

- **`cluster` files each kind into its OS standard folder and creates nothing.**
  Issues #27 and #28. A run files every file into `~/Pictures` (images),
  `~/Documents` (documents), `~/Downloads` (archives), `~/Movies` (video),
  `~/Music` (audio). **The type folder is the extension** and nothing else
  (`~/Pictures/png`, `~/Documents/html`, `~/Documents/xlsx`): the standard folder
  already says what the files are, so the `images` / `documents` / `code` / `data`
  / `misc` levels are gone. A file the table does not name (`psd`, `ttf`,
  `webloc`, no extension) gets no folder at all: it is filed flat in its standard
  folder (`~/Documents/x.ttf`), and no `misc` bucket is invented for it. `xls`
  and `xlsx` are documents like the rest of the spreadsheet family, so a workbook
  is no longer an unknown type. What a file *is* stays in `kind` (`code` for an
  html file, `null` when nothing names it), and it no longer needs a folder of
  its own. A run with no flags files into the extension folder when it already
  exists (`~/Pictures/png`), and into the standard folder when it does not, so it
  never turns a Desktop folder into a tree of folders. A standard
  folder that does not exist is an error naming the path and `--create-dir`,
  with nothing moved; a name already taken at the destination is skipped for
  that file only, reported on its own `!` line, and the exit code says something
  was left behind. `--min`/`--max` become create-time concepts, and a file that
  already sits under its standard folder is listed as
  `already in the destination`. The text report leads with
  `destination: OS standard folders (no directory is created)` and uses
  `<extension> -> <absolute folder> (<count> files, <size>)` blocks
  (`html` for the html files above);
  `--format json` keeps every existing key and adds `creates_directory`,
  `destination_mode` (`default_dirs` / `to` / `in_place`), `destination_base`,
  per group `name` (`null` when no folder is made), `kind`, `extension`,
  `destination_base` and `create_directories`, and
  `already_in_destination`.
  `tests/v123_cluster_destination_test.rs`.

### Added

- **`cluster --create-dir`, `--to <base>` and `--in-place`.** `--create-dir`
  builds the folders: each group is created under its type folder
  (`~/Pictures/png/at-screenshot`) and its files move in, while a group
  named after its type lands flat in the type folder
  (`~/Movies/mp4/clip.mp4`) instead of adding a folder that repeats the
  parent. A group nothing types has no type folder to build: a name it can call
  its own becomes `R/<name>`, and without one its files land flat in the kind
  root. `--to <base>` replaces the standard folder with one directory (every
  created level still subject to the never-a-destination rule), `--in-place`
  replaces it with the scanned directory, and `--min`, `--max`, `--by-type`,
  `--name-source` and `--in-place` require `--create-dir` because none of them
  means anything when nothing is created. A group below `--min` is reported as
  `ungrouped` and stays where it is, which is why the same folder files 130
  files by default and 62 with `--create-dir` when most types are one file
  each. `undo --batch` removes the levels the
  run created, including a standard folder that did not exist before.

### Fixed

- **A quoted `~` in a `cluster` path is the home directory.** `cluster "~/Desktop/misc"`
  and `cluster --to "~/Archive"` reached the process unexpanded when the shell
  did not expand them (the safe spelling inside a script), so the run either
  failed on a folder named `~` or planned `./~/Archive/images` - a folder `~`
  beside the caller. A leading `~` and `~/...` are now resolved to the home
  directory for `<dir>` and `--to`; every other shape (a relative path, `/tmp/~/x`,
  `~someone/x`) is taken literally. `move --to` and `organize --to` still take the
  path as written, so a quoted `~` is expanded for `cluster` only; the helper is
  shared, and widening it to those two commands is a follow-up rather than a
  silent difference in meaning.

## [0.15.0] - 2026-11-08

### Added

- **`cluster --name-source type|auto|model`, with `type` as the default.** The
  measured run on a 37-file Desktop folder showed the model choosing language or
  project words (`japanese`, `rakuichi-rakumon`) where the type names
  (`images`, `documents`, `archives`) were stable and predictable. The default
  is therefore the deterministic type name: no model call, no key, no network,
  and the same result on a machine whose Keychain does not answer. `auto` keeps
  the previous behavior (the model when a key resolves) and `model` requires it,
  both falling back to the type name with the reason. `--format json` reports
  `naming.mode` (`type` / `auto` / `model`) and the text summary prints
  `naming: type-based` when no model was involved. `tests/v122_cluster_test.rs`.

## [0.14.0] - 2026-11-08

### Added

- **`kaseifu cluster <dir>` files a flat folder into named subfolders.** Issue
  #26: `organize` answers "one file into one existing place" and `move` asks the
  human for the destination, so 37 files lying flat on a Desktop had no tool.
  `cluster` groups the files directly under one directory by type and name
  tokens (no model in membership), lets the model choose each folder name among
  deterministic candidates, and files them through the #25 journal batch:
  `--execute` creates the folders (sanitized names; a colliding fallback name
  takes its own token, `images-screenshot`, before `name (2)`) and moves the
  files; `undo --batch` restores the flat layout and removes the
  folders it made. Existing subdirectories are listed and never moved
  (`--include-folders` treats the direct child folders as members instead,
  `--recursive` collects files from below them). Without a key, without a
  network, or on an unexpected answer the type-based name is used, so the
  command always runs. `--by-type` skips the token pass and keeps every file of
  one kind together (`images/`, `documents/`, `archives/`), which covers a
  folder of unrelated one-off files. `--format json` prints one `cluster`
  object; `tests/v122_cluster_test.rs`.

- **`move --create-dir` and several paths in one run.** Issue #25: filing a
  desktop needed a `mkdir` per destination and one `move` per path (13 folders,
  15 paths). `kaseifu move <path>... --to <dir> --create-dir` creates the
  destination (and any missing parent) before the first move, and moves every
  named path in one run. The never-a-destination rules are checked on each level
  the run would create, an existing file where the folder should go is refused
  rather than replaced, and a dry run prints the directory it would create plus
  the destination of every path. The journal records the creation per level as
  an `mkdir` row in the same batch, so `undo` removes a directory kaseifu
  created once the restore leaves it empty (a directory someone started using
  stays); when nothing could be moved, the run removes the empty directory it
  made instead of leaving it behind. Each path is reported on its own, one
  failure does not roll the other moves back, and the exit code is non-zero when
  any path failed. `--format json` remains additive: one path keeps the keys
  issue #22 introduced, and every run gains `items` / `create_directories` (a
  multi-path run carries `batch_id` and `created_directories`).
  `tests/v121_move_create_dir_test.rs`; `organize` still refuses a folder
  (`tests/v113_folder_target_test.rs`).

- **`kaseifu move <path> --to <dir>` files a file *or* a folder with no decision
  in it.** Issue #22: `organize` refuses a folder on purpose (#14: a folder move
  needs its own journal, undo and `--select` semantics), so there was no way to
  file a directory at all - and 13 of 15 real `~/Desktop` targets were folders.
  `move` runs no discovery and no classifier: no API key, no network, dry run by
  default, `--execute` the only mutation. The never-a-destination rules refuse
  `~/Library/**`, caches and system trees on **both** ends, a collision is never
  overwritten, and a folder cannot move into its own subtree. The journal gains
  an additive `kind` column (`file` / `dir`; old rows read as no kind, which is
  `file`), `undo` reverses the move through the same helper, and a cross-volume
  move copies the tree, verifies it (file count and bytes) and only then removes
  the source - a failure removes the partial copy and leaves the source whole.
  `--format json` prints one `move` object. `tests/v120_move_command_test.rs`;
  `organize --to` keeps refusing a folder (`tests/v113_folder_target_test.rs`).

- **The Spotlight search is scoped to the home directory, and the ranking knows
  path shape.** Issue #19: `mdfind` had no `-onlyin`, so a picture on the
  Desktop ranked a repository checkout first, and the score had no term for
  depth, "inside a working tree" or "this is the standard folder". The search
  now runs once per root with `-onlyin <root>`, the home directory by default,
  and `--roots DIR` (repeatable, on `organize`, `classify` and the diagnostic
  `discover`) searches named directories instead - another volume is searched
  only when it is named. The directory score is adjusted by path shape instead
  of excluding anything: `-0.015` per level beyond three below the home (capped
  at eight levels), `-0.18` inside a git working tree, `+0.10` for the standard
  folder of the target's type (#18), with the reasons listed in the candidate's
  evidence. A penalised directory stays a candidate (score clamped at 0.0).
  `tests/v119_spotlight_scope_test.rs`, and the before/after indicator in
  `src/benchmark/candidate_prior.rs` (a repository path tied with
  `~/Pictures/2024` before; the user folder wins after).

- **OS standard directories are offered as candidates for an unindexed file.**
  Issue #18: destination eligibility only had a refusal side (`~/Library/**`,
  bundles, caches, system trees), so `~/Documents` and a repository directory
  scored the same and a file Spotlight had not indexed yet produced *no*
  candidate at all. `src/platform/user_dirs.rs` now names the standard folders
  (`dirs` crate: the macOS folders, XDG on Linux) and maps the types this tool
  already knows to them (`.pdf/.md/.csv` -> documents, `.png/.jpg` -> pictures,
  `.mp4` -> video, `.mp3` -> audio, `.zip/.dmg` -> downloads). Discovery appends
  the matching folder as a candidate with `origin: prior`, score 0.0, no
  evidence rows and the reason `standard folder for documents (prior)`: it is
  never mixed into a Spotlight cluster, so an unindexed machine still reads as
  unindexed. Every ranked candidate keeps its ID (the prior continues the
  numbering), a missing folder adds nothing, and `--format json` only gains the
  additive `origin` key. `tests/v118_known_user_dirs_test.rs` plus the
  indicator in `src/benchmark/candidate_prior.rs` (candidates for an unindexed
  file: 0 -> 1).

- **`organize` says why it left a file alone.** Issue #20: the rich output printed
  `[LEAVE] LEAVE` and `policy refused: automatic move not allowed` for two
  different states - an unindexed file with no candidate at all, and a file whose
  candidates missed the review threshold - so nothing told the reader whether to
  wait for the index or to pick a folder. The POLICY section now names the state
  (`no candidate destinations found; the index may not know this file yet`, with
  `--to <dir>` as the next step, or `below the review threshold (0.60): 4
  candidates offered`), lists the first three candidates by ID and path, and
  points at `--select`; a destination the classifier answered as `NONE` is
  reported as `no destination was selected` instead of a threshold miss.
  `--explain` gains `Candidates` and `Index` rows, and its JSON object gains
  `candidate_count` and `target_indexed` (additive; a decided verdict keeps its
  exact rows). `tests/v117_leave_reason_test.rs`, plus the matching scenarios in
  `tests/user-test-plan.csv`.

### Fixed

- **A locked Keychain can no longer hang every command.** Reading the login
  Keychain can block behind a GUI prompt that an agent, a CI job or an ssh
  session will never answer, and every command that resolves a key waited
  indefinitely (measured: `doctor` and `auth status` produced no output after
  60s). The read now gives up after 2 seconds and reports the source as
  unavailable with the next step (`KASEIFU_KEY_SOURCE=env`, or unlock the
  Keychain), so `doctor` answers, `cluster` falls back to type-based names and
  every other command proceeds. The wait is bounded in
  `src/auth/keychain.rs` (`bounded`, with tests for the slow and fast paths).

- **A held `label` proposal names its real cause.** Issue #21: a PNG on the
  the Desktop answered `"proposal": null` with `reason: name must not contain a
  path separator`, `perception: null` and `date_source: ""`, which reads as if
  the file's own name were bad and says nothing about what actually happened.
  The character came from *the model's title*, and the validator was the first
  component to complain about the assembled name. `label` now checks the title
  before the template runs, so a title carrying `/`, `\` or `:` is held as
  `the model's title contains a path separator`, an answer with no title is held
  as `no title could be drawn from this file` (with the perception reason when
  the image path could not perceive anything, so "nothing to describe" and
  "perception unavailable" stay distinguishable), and a held report carries the
  perception it obtained and the date source it resolved instead of `null` and
  `""`. `date_source` stays `""` only when the hold happened before the date
  was resolved - it is never invented. Normal proposals (text, image, folder)
  are unchanged, and `--format json` keeps every key. `new
  tests/v116_label_proposal_reason_test.rs`.

## [0.13.1] - 2026-11-01

### Fixed

- **`kaseifu label` without a target no longer creates the journal.** Printing
  the guidance used to open the journal store first, so a command that only
  answers "how do I use this" left `~/Library/Application Support/kaseifu/
  kaseifu.db` behind (reported from the Homebrew Formula test). The store is now
  opened only where it is read or written, and a management flag combined with a
  target is refused before anything is opened either - the guidance path matches
  the no-subcommand guidance, which never touched state.
  `tests/v115_label_guidance_state_test.rs` pins the guidance path, both
  management answers and the refusal.

- **A destination in another working copy of the same repository is REVIEWed,
  not moved silently.** Issue #17: Discovery is machine-wide, so a candidate
  destination can belong to a different checkout of the repository the file
  lives in - measured 2026-10-19 on `seo-operations`, where organizing from
  `.delta/worktrees/<id>/...` selected the *primary* checkout (Spotlight never
  returns the hidden worktree path, so only the visible sibling could be a
  candidate at all). `--execute` then put the file into that checkout as an
  untracked file, and the report said nothing. An automatic move there is now
  **REVIEW** (`destination is in another working copy of the same repository:
  <folder>`, `outcome.kind = destination_in_another_checkout`, exit 0 like
  every other REVIEW), decided by comparing git common directories without
  spawning `git` - so a linked worktree, a second checkout of it, a submodule
  (its own repository) and a separate clone stay distinguishable. `--to` and
  `--select` name the path themselves, so they stay allowed and print one
  warning line (`--to --format json` adds one `checkout` object). A collision
  inside the other checkout keeps the cross-checkout reason rather than
  `destination already exists`. `tests/v114_cross_checkout_destination_test.rs`
  pins every case with hand-written `.git` files (no `git init`).
- **`organize` and `classify` refuse a folder instead of deciding one.**
  Issue #14 (real use of 0.13.0): a folder given to `organize` ran the whole
  file pipeline and printed a plausible verdict (exit 0, "no move") - only the
  plan layer refused the move. The target type is checked at the boundary now,
  before the repository policy, the API key, the journal and the network, and
  the refusal names the command that takes folders (`kaseifu label <folder>`;
  `watch --path <dir>` still watches a tree).
  `tests/v113_folder_target_test.rs` pins every shape (`--execute`, `--to`,
  `--select`, `--keywords`) plus `inspect`, which still reads a folder.

- **A `{name}` in a rule `destination` is refused instead of becoming a
  directory name.** A destination reads a capture as `<name>`; the pattern
  spelling `{name}` was taken literally (`sites/{site}/content/` filed files
  under a folder named `{site}`), which the documented example itself tripped
  over while it was being written. The policy now fails to load, naming the
  file and the rule - the same "a typo fails loudly" rule the schema already
  follows for unknown keys.

### Changed

- **The repository policy example is the one that works.** Issue #13: the
  README and module example (`match_glob = "content/{project}/**"` with
  `match_contains = "sites/thch-vape"` and
  `destination = "sites/<project>/content/"`) read like "this content belongs
  to that site" but filed the file under the *project* capture, and the real
  case from #12 - a project whose path never names its site - could not match
  it at all. The example now captures the site itself
  (`content/{project}/sites/{site}/**` into `sites/<site>/content/`), the prose
  states what each matcher sees (the whole path relative to the policy root,
  never the file body), and a second snippet shows the pinned-site rule for a
  project whose path does not name its site. `tests/v111_repo_policy_test.rs`
  pins the example (b17) next to the mechanism fixture it already had.

- **The README separates the three destination refusals.** Issue #15: one
  sentence said a destination outside the workspace is "reported as REVIEW
  (symbolic links included)", while an absolute path or a `.`/`..` element is
  rejected when the policy is read (exit 1, naming the policy file and the
  rule) and only a symbolic link resolves to REVIEW.

- **`skill check` has its own exit code for a missing copy (3).** Issue #15: a
  CI step could not tell "this repository has no copy" from "the copy is
  stale", because both were exit 1. `match` = 0, `stale` = 1, no file at the
  path = 3; every other failure stays 1 and a wrong command line stays 2.

### Added

- **The agent skill covers `.kaseifu.toml`, `--keywords` and the index
  disclosure.** Issue #15: an agent that reads the skill rather than the README
  learned nothing about repository rules, user keywords or `target_indexed`.
  The skill now has a "Repository policy (`.kaseifu.toml`)" section, the
  keyword and index rows, the one-file rule for `organize` / `classify`, and
  exit code 3.

## [0.13.0] - 2026-10-21

### Fixed

- **`organize` says when Spotlight has no entry for the file yet.** After a
  move or copy the index lags (measured here: absent right after the move,
  present at the 5 s poll), so the candidate list can be
  incomplete without saying so. When the file itself was not among the hits,
  the verdict now carries one row, `Index  not indexed yet; candidates may be
  incomplete`, and `--format json` gains the additive key `target_indexed`
  (`true` / `false` / `null`). Nothing else changes: dry run stays the
  default, `--execute` stays the only path that mutates anything, and the
  policy, the planned destination and the journal keep their behavior.
  Destination existence was already a filesystem `stat` (never an index
  lookup): a hit whose path is gone is dropped by discovery, so an index entry
  can neither become a candidate nor cause a `destination already exists`.
  `tests/v110_stale_index_notice_test.rs` pins both directions.

### Added

- **`organize --keywords KEY KEY`: user keywords as Jev decision material.**
  The flag (repeatable; one occurrence may take several values) sends each
  keyword to Jev as a `user:` entry in the existing `state.semantic_signals`
  list, and never into the Spotlight search, so candidate lists and runs
  without the flag are unchanged. The report gains a `Keywords` section
  (text and Rich panel) and the additive `keywords` object (`provided`,
  `sent_to_jev`) in `--format json`; `sent_to_jev` is empty when Jev was not
  consulted, and a repository rule still decides first with the report
  saying the keywords were not used. `--keywords` cannot be combined with
  `--select` or `--to` (neither consults Jev), empty values are refused at
  parse time, and `classify` accepts the same flag. Pinned by
  `tests/v112_organize_keywords_test.rs` (wire payload, report shape,
  priority, validation, help).

- **`kaseifu skill`: emit and check the agent skill file.** The skill that
  tells an agent in another repository how to call kaseifu is embedded in the
  binary and can now be placed with `kaseifu skill install --to <repo>
  [--write [--force]]`, compared with `kaseifu skill check --path FILE`
  (`match` = exit 0, `stale` = exit 1, so one CI step detects drift), and
  distributed across a tree with `kaseifu skill install --scan <dir>
  [--write [--force]]`. Nothing is written without `--write`, and a copy that
  differs from the embedded skill is refused unless `--force` asks for the
  replacement. `--scan` skips `.git`, never follows a symbolic link, stops six
  directories below the scanned one, and only touches repositories that
  already hold a copy. The repository's copy at
  `.github/skills/kaseifu/SKILL.md` is byte-identical to the canonical
  `src/skill/kaseifu/SKILL.md`, and a test fails if the two drift apart.

- **Repository policy file (`.kaseifu.toml`).** A repository can define
  `pattern -> destination` placement rules in a file committed next to its
  code; kaseifu reads the nearest `.kaseifu.toml` at or above the target's
  directory (the search stops at `$HOME`). A matching rule is stronger evidence
  than the classifier, so it decides the file without Discovery or a Jev call:
  `organize` works in a governed repository with no API key, and the proposal
  (text plus one additive `rule` object in `--format json`) names the rule, its
  pattern, its destination and its reason. `match_glob` supports `?`, `*`, `**`
  and named captures (`{project}`), `destination` reads a capture as
  `<project>`, and `match_contains` requires every listed substring of the
  relative path. Every existing safety holds: dry run by default, `--execute`
  only, journal plus `undo` (the row records `rule:<name>` with no classifier
  numbers), never-a-destination rules, collision refusal, and a destination
  confined to the workspace (REVIEW when it resolves outside, symbolic links
  included). A malformed policy is an error that names the file and the rule,
  and a repository without the file behaves exactly as before.

## [0.12.4] - 2026-10-16

### Added

- **Homebrew install through `routeflags/tap`.** `brew tap routeflags/tap`,
  `brew trust --formula routeflags/tap/kaseifu`, `brew install kaseifu`
  installs both binaries from a pinned source archive. A source build needs
  Xcode 26 or later selected (Command Line Tools alone fail the Swift
  bridge build) and pulls build-only dependencies such as `llvm`. The tap
  is verified end to end by the `Homebrew acceptance` workflow.

## [0.12.3] - 2026-10-16

### Fixed

- **The Swift bridge builds inside Homebrew's build sandbox.** The Swift
  driver sandboxes the subprocesses it runs (including `swift-plugin-server`,
  which expands `@Generable`). Inside Homebrew's own sandbox that nested
  `sandbox-exec` is denied by macOS (`sandbox_apply: Operation not
  permitted`), and the plugin server then answers with a malformed response,
  failing the build even with Xcode selected and the plugin file present
  (measured in CI). `build.rs` passes `-disable-sandbox` to its own Swift
  compile; Homebrew's outer sandbox still confines the build.

## [0.12.2] - 2026-10-16

### Fixed

- **The Swift bridge builds under Homebrew.** Homebrew exports `SDKROOT`
  pointing at the Command Line Tools SDK, and under that SDK the
  `@Generable` macro plugin cannot be resolved (`plugin for module
  'FoundationModelsMacros' not found`, exit 101), so `brew install kaseifu`
  failed on a machine where a plain `cargo install` succeeded. `build.rs` now
  drops `SDKROOT` for its Swift compiler invocations, so the compiler uses
  its own default SDK (the Xcode one for an Xcode toolchain). Measured before
  and after with `SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk`.

## [0.12.1] - 2026-10-16

### Added

- **`LICENSE`.** The repository carries the MIT license text, so the
  release tarball does too (the v0.12.0 tarball did not), and Homebrew
  packaging can point at a source archive that includes it.
- **Homebrew install path in the README.** `brew tap routeflags/tap`,
  `brew trust --formula routeflags/tap/kaseifu`, `brew install kaseifu`,
  with the honest prerequisites: a source build needs Xcode 26 or later
  because the Swift bridge uses the Foundation Models macro plugin, which
  ships only inside Xcode; Command Line Tools alone fail. Homebrew also
  installs build-only dependencies such as `llvm`, so the first install
  is not small.

## [0.12.0] - 2026-10-16

### Changed

- **The `rename` subcommand is now `label`.** `kaseifu label` proposes a
  content-based name exactly as `rename` did; `rename` stays as a hidden
  alias so existing scripts keep working. JSON keys and the journal shape
  are unchanged.

## [0.11.0] - 2026-10-16

### Added

- **Rename response language setting.** Rename requests default to English
  (`en`); users persist a choice with `kaseifu config set language <tag>`
  in the existing user TOML. Invalid tags are rejected with a user-facing
  error, and a corrupt or missing configuration falls back to English.

## [0.10.0] - 2026-10-15

### Added

- **Video rename through on-device perception.** Videos (mp4, mov) are read
  with AVFoundation metadata plus a bounded set of representative frames,
  classified and merged into one label set that rides the same request the
  image path uses. A video with no perceivable frames is held with its
  reason instead of being named from the file name.
- **Folder rename from child contents.** A folder is named from the bounded
  observation of its children (never its own name); dangerous shapes
  (system roots, bundles, Library trees, OS areas, cache areas, hidden
  folders, home/cwd ancestors) are refused with reasons, and batch undo
  reverses newest-first.
- **Batch rename.** `rename <folder> --recursive` plans a bounded walk
  (depth 3, 50 targets), holds same-name conflicts across the set before
  anything is applied, and applies deepest-first. `undo --batch <id>`
  reverses exactly one batch; Unicode NFC folds prevent normalization
  collisions.
- **Add-only JSON for `undo`/`scan` and JSON Lines for `watch`.**
  `organize --to <dir>` moves non-interactively with undo; bounded Vision
  OCR text reaches image proposals with injection holds; PDF text strings
  feed folder excerpts instead of container noise.
- **Reliability holds.** A timed-out generation is retried once and reported
  as a user-facing sentence; filename echoes, child-name echoes and
  internal-looking titles are held with reasons; noise-name matching is
  exact so `my-target` stays listed.

## [0.9.0] - 2026-10-14

### Added

- **`kaseifu rename` - content-based naming, dry run by default.** The
  on-device model supplies a title and category, the file supplies size,
  extension, parent directory and dates, and the naming rule (`--pattern`,
  `--template`, `--preset` or the stored default) turns them into a name.
  Presets `P01`-`P12` cover date, category, prefix, suffix, sequence and
  metadata shapes; `--patterns` lists them, `--save-preset` /
  `--delete-preset` / `--set-default` manage your own and keep them in the
  same SQLite database as the journal (no new configuration file). `--execute`
  renames after the usual TOCTOU recheck, journals one row and `undo` reverses
  it. A rule whose required variable is empty, a collision, a dangerous name or
  a file that looks like a prompt-injection payload is reported as `held` with
  a reason instead of being guessed at. `--format json` prints the proposal as
  one structured object.
- **Image rename with on-device scene labels.** Images (jpg, jpeg, png, heic,
  heif, tif, tiff, webp) are opened read-only, scaled to a bounded thumbnail
  for analysis and labelled by Apple Vision (`VNClassifyImageRequest`); the
  labels (bounded: 12 labels, 0.01 floor, 64 characters) reach the model as
  data, so `IMG_1234.png` can become `2026-10-14_夜空の月.png` instead of
  echoing the file name. Images never cross the FFI as bytes: Rust passes the
  path and Swift reads the file.
- **Foundation Models bridge.** A Swift C ABI (`swift/kaseifu_fm_bridge.swift`,
  built by `build.rs`) connects the binary to Apple Foundation Models in
  process. `kaseifu_fm_available` reports the model state with its explicit
  reason (`appleIntelligenceNotEnabled`, `modelNotReady`, `deviceNotEligible`,
  `unsupported-os`, or the SDK/toolchain stubs) and the tool never falls back
  to another model. `cargo run --example fm_bridge_smoke` prints what the
  bridge answers on this machine.
- **TREC related-document harness (`kaseifu-bench`).** A separate research
  binary that derives a document-to-document ground truth from the official
  Robust04 qrels, scopes every `mdfind` to the corpus (`-onlyin` plus a
  normalized containment check), refuses to evaluate against an incomplete
  Spotlight index, and writes JSON/CSV reports with reproducibility metadata
  (commit, dataset and manifest checksums, macOS, index state). It is not part
  of the user workflow.

### Changed

- **Images date themselves from real capture signals.** Capture time now comes
  from the Spotlight EXIF value or the EXIF inside the file, and a filesystem
  creation date is no longer reported as a capture time (it stays available as
  the creation date). A photo with EXIF therefore keeps its shot date instead of
  being labelled with the transfer date, and an image without EXIF falls through
  to created/modified with `date_source` naming what was used.
- **Generated names are shell friendly.** The stem is cut to 80 characters at a
  word boundary and every whitespace run becomes `_`, so proposals do not break
  tab completion; a trailing `.{extension}` the model echoes back is dropped
  instead of doubling the extension.
- **User-facing wording.** Help text and refusals no longer mention internal
  phase numbers, and `rename` help documents images as well as documents.
- **No new dependencies.** `Cargo.toml` gains one `[[bin]]` entry; the Swift
  bridge is compiled by the build script and the binary is weak-linked against
  FoundationModels.

### Fixed

- The proposed name could become `note.txt.txt` when the model echoed the file
  name including its extension.
- A document containing instruction-style text could steer the proposed name;
  such documents (and file names) now hold the proposal before inference is
  spent, and untrusted values are marked as data for the model.
- `rename --format json` no longer mixes a human-readable line into the JSON
  output, and the run output of the harness no longer overwrites an earlier run.

Note: the binary now requires macOS 12.0 or later (the Swift concurrency
runtime), while the rename feature itself needs macOS 26 with Apple
Intelligence enabled.

## [0.8.0] - 2026-10-14

### Added

- **`kaseifu uninstall`** - remove what kaseifu installed, and only that.
  The default is a dry run: it lists every target (completion script, user
  configuration, journal, old CWD journal, Keychain key, the binary) with its
  size and deletes nothing. `--execute` deletes the zsh completion script;
  `--purge` also deletes the configuration and the journal (the undo history
  is lost, and the command says so); `--remove-key` (or `--purge`) deletes the
  API key from the macOS Keychain after a confirmation (`--yes` skips it).
  `KASEIFU_KEY_SOURCE=env` never touches the Keychain, an old
  `./data/kaseifu.db` is only removed by `--execute --purge` and only when it
  can be read as a journal (journals in other directories are never touched),
  files kaseifu moved are out of scope, and the binary itself stays put
  (`cargo uninstall kaseifu` is named for that). A second run reports
  `nothing to remove` and exits 0. `--format json` prints the target list.

### Changed

- **`watch` speaks the same mode vocabulary as every other command** - the
  start banner and the per-file log no longer print a raw `dry-run: true/false`
  boolean. Both now say `dry run (no files moved)` or `execute mode`, e.g.
  `watch ~/Downloads start (dry run (no files moved))` and
  `would move a.txt -> ~/Downloads/a.txt (dry run (no files moved))`.
- **README quick start** - installing and running one command now comes first;
  the detailed sections (every command, configuration, safety) moved below it
  unchanged.

## [0.7.0] - 2026-10-14

### Added

- **Threshold transparency (`classify` / `organize`)** — when a decision
  lands just below the auto-move thresholds (within 0.05), the POLICY section
  now says how much more confidence or margin a move needs (e.g. `near auto
  move: 0.010 more confidence would reach AUTO MOVE`). `--explain` adds an
  EXPLANATION section with the confidence, the margin, the effective
  thresholds (user TOML overrides included) and the destination the
  selection resolved to. In `--format json` it adds an `explanation` object
  and leaves every existing key untouched.
- **`organize --format json`** — the result is one structured object now:
  `decision` (the existing decision shape), `policy` (the local verdict),
  `candidate_path`, `mode` and `outcome` (`would_move` / `moved` / `refused`
  / `unplanable` with a machine `kind` and a human `reason` / `move_failed`).
  The plain rendering is unchanged.
- **`organize --select`: choose the destination yourself** — the menu lists
  the candidate folders Discovery found (number, path, score, related-file
  count). Jev is never consulted, so this works with no API key, no Keychain
  access and no network. `q` (or Ctrl+C) cancels with nothing changed;
  `--execute` moves the file after a confirmation (`--yes` skips it); the
  plan is marked `[MANUAL]` and the journal stores no classifier confidence
  for it, so `undo` and `doctor` stay consistent. Non-TTY runs fail with
  guidance (`--select --format json` prints the candidate list instead of
  prompting), and destinations that can never be used (`~/Library/**`,
  caches, system trees) are not offered and are refused by the plan layer
  even if one arrives from elsewhere.
- **The top-level help explains the policies** — AUTO MOVE / REVIEW / LEAVE
  with the built-in thresholds, where the effective values live (`kaseifu
  config show`), and the rule that files never move without `--execute`.
- **Scope is documented** — README and `--help` state that image files
  (jpg, jpeg, png, heic, heif, hif, tif, tiff, webp) are classified today
  and that video (mp4, mov) is not (its capture metadata is not sent to
  Jev), and that Spotlight indexing is asynchronous (about 4 s), so a file
  written moments ago may still be missing from `mdfind`.

### Changed

- **Help text speaks about the user's work, not the implementation** — the
  `Phase N` markers, internal type names and pipeline arrows are gone from
  every help output. `scan` now says it only prints the target banner,
  `--execute` / `--dry-run` state their mutual exclusion, `completions`
  states that only zsh can be installed, and the global `--format` help
  names the commands that honor `json` (`scan`, `undo` and `watch` always
  render text). A test walks the top-level help, every visible subcommand
  and nested subcommand in both `-h` and `--help` and fails on internal
  wording.

## [0.6.0] - 2026-10-14

### Added

- **First-time key entry without leaving the command (`classify` /
  `organize` / `watch`)** — a Jev-calling command that finds no API key now
  asks for it when stdin is a terminal: the existing masked prompt is reused,
  the value is stored where `KASEIFU_KEY_SOURCE` keeps keys (the macOS
  Keychain for `auto`/`keychain`, the project-local `.env` for `env` — created
  with mode 0600 when missing, an existing `JEV_API_KEY=` line is replaced and
  every other line is kept), and the command then continues from that
  resolved key. `env` mode still never reads or writes the Keychain. Without a
  terminal (scripts, CI) the command fails fast with a non-zero exit and names
  the commands that need no key (`kaseifu inspect`, `kaseifu doctor`) plus
  `kaseifu setup`. An empty or interrupted entry stores nothing, and the key
  value never reaches stdout, stderr, logs or JSON. `watch` asks before the
  watch starts, never while it runs.
- **A bare `kaseifu` explains itself** — running kaseifu with no subcommand
  no longer prints a usage error: it prints one line of purpose, the three
  everyday commands (`classify`, `organize`, `doctor`), the rule that files
  are never moved unless `--execute` is passed, and — when no key is
  configured — `kaseifu setup` (or the key prompt above). Exit code 0, no
  journal, no network, no completion refresh, nothing read from stdin.
  `kaseifu --help` still lists every command.
- **`doctor` answers "can I use it now?" in one page** — the report starts
  with a verdict (`Ready: yes` / `Ready: no (N check(s) failed: ...)`) and
  every `FAIL` row now ends with the next action, e.g. `(next: kaseifu
  setup)`, `(next: kaseifu completions zsh --install)`, `(next: rm
  data/kaseifu.db (safe: 0 operations; kaseifu never deletes it))`. The JSON
  report adds `ready`, `failing` and `checks[].next`; existing keys and the
  meaning of every check are unchanged.

### Changed

- **The leftover legacy journal now says what it contains** — `doctor`'s
  `Legacy Journal` check reads the old CWD-relative `./data/kaseifu.db`
  read-only to report its operation count: `0 operation(s) recorded; safe to
  delete` means the file holds nothing worth keeping (the next action suggests
  the `rm`), while any other count says to keep it if the undo history is
  still needed. A file that cannot be read is reported as such. kaseifu still
  never migrates, moves, overwrites or deletes that file.
- **Interrupted-operation detection (`doctor`, `undo`, journal API)** — a move
  that is interrupted between the filesystem rename and its journal update
  leaves a `pending` row; the journal now makes those rows visible instead of
  requiring direct SQL: `doctor` prints the resolved journal path, the
  recorded operation count and every pending row with its age and the current
  state of its source/destination file (`FAIL` only when a pending row is old
  enough to be an interruption rather than an in-flight operation), and
  `undo` prints a warning with the number of pending rows before restoring.
  Nothing is repaired, rewritten or deleted automatically — the journal alone
  cannot tell an interrupted move from one still in flight, so recovery stays
  a human decision (this task deliberately implements detection only, per the
  debug-scenario design S05). The inspection is read-only (SQLite read-only
  connection): `doctor` never creates or modifies a journal.
- **Journal location is now stable** — the default journal moved from the
  CWD-relative `data/kaseifu.db` (which silently created a different journal
  per working directory, so `undo` could not see moves recorded elsewhere) to
  the absolute `~/Library/Application Support/kaseifu/kaseifu.db`, next to
  the user configuration. `doctor` reports the resolved path. The old
  CWD-relative `./data/kaseifu.db` is not migrated, merged or deleted:
  `doctor`'s `Legacy Journal` check points it out (`FAIL`) and the file is
  left exactly as it is.
- **System-directory exclusion is component-based** — discovery used to drop
  any hit whose path merely *contained* `/system`, `/private`, `/usr`,
  `/bin`, `/sbin`, `/var` or `/tmp`, so user folders such as `~/var/photos`,
  `~/tmp/mail`, `~/system-backup` or `~/private-docs` never reached the
  candidate list. The macOS system trees are now matched as the **first path
  component** of absolute paths (`/System/...`, `/usr/...`,
  `/private/var/...`, `/var/...`, `/tmp/...`), the rule lives only in
  `discovery::destinations` (the single authority shared by the hit filter
  and the aggregation gate), and user folders that reuse a system name stay
  candidates.
- **Configuration honesty** — `config/default.toml` no longer lists the
  `[scanner]`, `[context]` and `[storage]` sections (nothing ever read them;
  the `[storage] database` path named a file the journal never used), and it
  now states that it documents the built-in defaults without being read at
  runtime. `operations.dry_run` / `operations.enable_undo` are still accepted
  in user TOML files (existing files must keep loading) but are inactive:
  `config show` marks both keys as such (`inactive_settings` in
  `--format json`) and the README table says so. Wiring `dry_run` as a safety
  interlock was considered and rejected — its default `true` would stop every
  `--execute` move. `config set` validation (unknown keys, API keys) is
  unchanged.

### Fixed

- **Interactive prompts no longer write to stdout** — every prompt (`setup`,
  `auth set-key` and the first-time key entry above) now goes to stderr. A
  redirected or piped stdout therefore stays parseable (`kaseifu classify
  --format json > out.json` writes nothing but JSON), and a prompt is still
  visible when stdout is not a terminal instead of looking like a silent hang.
  Echo suppression, the TTY requirement and the accepted answers are unchanged.

## [0.5.0] - 2026-10-13

### Added

- **API key source selection (`KASEIFU_KEY_SOURCE`)** — the API key now comes
  from exactly one source per invocation: `auto` (environment/`.env` first,
  then the macOS Keychain; release default), `env` (environment/`.env` only —
  the Keychain is never read or written; debug default) or `keychain` (the
  Keychain only; `JEV_API_KEY` is ignored). The variable is read from the
  process environment first, then from the project-local `.env`; unknown
  values are rejected with a clear error. `auth status` and `doctor` report
  the resolved source (`env` / `.env` / `keychain` / `not configured`) and
  the effective mode, and `doctor`'s `Keychain` check becomes `API Key`
  (seven checks stay). In `env` mode `setup`, `auth set-key` and
  `auth remove-key` never touch the Keychain and explain the development
  policy instead; `classify` / `organize` / `watch` fail fast with a clear
  "no API key configured" error when an explicit mode resolves no key
  (`auto` keeps the historical behavior).
- **zsh completion generation and installation** — `kaseifu completions zsh`
  prints the completion script and `completions zsh --install` writes
  `_kaseifu` into the first writable site-functions directory (Homebrew,
  `/usr/local`, Prezto, XDG or `~/.zsh/completions`; `--dir` and
  `KASEIFU_COMPLETION_DIR` take precedence, no `.zshrc` change is needed).
  The script carries a version marker and is regenerated automatically — best
  effort only, so a failure never changes the exit code or the output — when
  any command runs and the installed file is missing or stale;
  `KASEIFU_NO_COMPLETION_UPDATE` disables that update. `doctor` now reports
  the completion state (`installed` / `stale` / `missing`) with its directory.
  `clap_complete` renders hidden subcommands in every shell it supports
  (clap-rs/clap#1335), so the debug-only `discover` command is removed from
  the generated zsh script explicitly; other shells print whatever
  `clap_complete` produces.

### Changed

- **Debug builds no longer consult the macOS Keychain by default** — because
  `KASEIFU_KEY_SOURCE` defaults to `env` for debug builds, `cargo run` and
  tests resolve the key from the environment/`.env` only. This removes the
  macOS approval dialog (and the indefinite hang it caused) when the Keychain
  entry was created by a different binary than the one reading it; release
  builds default to `auto` and keep the Keychain behavior unchanged. The
  resolver performs at most one Keychain read per invocation and diagnostics
  never re-read it; `auth status` prints `Source:` instead of `Storage:`
  (`--format json` keeps the existing `storage` key and adds
  `api_key_source`, `key_source_mode`, `key_source_default`).
- **`organize` output** — the Rich view is now the same ASCII dashboard as
  `classify`/`inspect`/`discover`, in the order mode -> decision -> policy ->
  result (the mode line no longer splits the decision information). The Jev
  selection shows the directory the chosen candidate resolved to (or
  `no destination` for `NONE`) instead of only an ID, and it stays visible
  even when the policy leaves the file in place — it is a considered
  destination, never an execution permission. The mode banner reads
  `execute mode` / `dry run (no files moved)` instead of `executed`, which
  claimed a move the policy had refused; only the result section states what
  actually happened. Refused plans render as human sentences (`policy
  refused: automatic move not allowed`, `destination already exists: ...`,
  `unknown candidate selected by the decision: ...`) instead of Rust enum
  debug output (`NotAutoMove`), and the policy verdict reuses `classify`'s
  wording. Plain (non-TTY) output keeps the same sections without ANSI.

## [0.4.2] - 2026-10-13

### Fixed

- **Discovery candidate quality for images** — image targets now search with
  the Spotlight content type scope (`public.image`) and file-name terms inside
  the mdfind query itself, so photos and photo folders reach the candidate
  ranking instead of being crowded out by unrelated file types; the result
  window is applied after aggregation and ranking instead of truncating
  mdfind's raw hit order (non-image queries are unchanged)
- **Unusable destinations are never offered** — discovery drops directories
  that cannot be a move destination as a rule of path shape rather than a
  list of paths: app-managed containers (`*.library`, `*.app`,
  `*.photoslibrary`, …), the macOS library trees (`/Library`,
  `~/Library`, `/Volumes/<volume>/Library`), hidden destinations, cache and
  OS-reserved areas (`Caches`, `TemporaryItems`, `*.cache`, `.Trash`), and
  machine-generated folder names (UUIDs, hashes, Eagle-style `<hash>.info`
  serials). On a real photo this removes the 38 app-store folders that filled
  the candidate list and scores 17% faster by not scoring their files;
  user folders (`~/Pictures`, `~/Documents`, external volumes) are untouched.
  All-uppercase separator-free names (`PHOTOS2024BACKUP`) count as generated
  and are not offered either; a scan of 171,428 real folders found no such
  hand-made name

### Changed

- **`.env` is parsed with `dotenvy`** instead of a hand-rolled parser, so the
  developer/CI fallback honours `export`, quotes and trailing comments the way
  the format defines; environment variables still win over `.env`, and `.env`
  still wins over the Keychain (nothing is written into the process
  environment). The `discover` command is now hidden from `--help`: it stays
  available as a diagnostic view, while `classify` remains the supported path

## [0.4.1] - 2026-10-13

### Fixed

- **Discovery search terms** — image availability markers
  (`M:Capture date available` / `M:GPS available` / `M:Camera available`) no
  longer leak into mdfind queries; the Jev adapter derives them from
  `image_metadata` at request time instead of storing them as semantic
  signals. The Jev wire output is unchanged for every privacy combination;
  Rich `inspect` no longer repeats the markers next to the capture/location
  panels

## [0.4.0] - 2026-10-13

### Added

- **Image metadata observation** — capture date/time, GPS location, camera make/model, and pixel dimensions via Spotlight (single `mdls` call) with EXIF fallback for JPEG/TIFF (best-effort for HEIC); no new dependencies
- **Context-aware Jev requests** — `state.target` carries `capture_date` / `camera` / `dimensions` and `location` (only when explicitly allowed), plus availability signals in `semantic_signals`; no Rust-side scoring of dates or coordinates
- **Image privacy controls** — `[metadata.image]` / `[metadata.privacy]` settings (`send_gps_to_jev = false` by default), unknown-key rejection, no position persistence or log leakage
- **`inspect` capture sections** — CAPTURE METADATA and LOCATION panels (ASCII, `-` for missing values), JSON-compatible (`image_metadata` omitted for non-images)

## [0.3.0] - 2026-10-13

### Added

- **First-run setup** — `kaseifu setup` interactively stores the Jev API key in the macOS Keychain and general settings in `~/Library/Application Support/kaseifu/config.toml`; no `.env` or `export` needed
- **`kaseifu auth`** — `set-key` / `status` / `remove-key` for Keychain-backed API key management (never shown, never logged, never passed as a CLI argument)
- **`kaseifu config`** — `show` / `set` for validated TOML settings with atomic saves and unknown-key rejection
- **`kaseifu doctor`** — local environment diagnostics (platform, config, Keychain state, endpoint form, Spotlight, storage) with opt-in connectivity check
- **Setting resolution order** — CLI flags > environment variables (`JEV_API_URL` > legacy `JEV_API_BASE_URL`, `JEV_MODEL`, `JEV_API_KEY`) > user TOML + Keychain > application defaults
- **Quality gates** — `scripts/quality_check.sh` (rustfmt, Clippy `-D warnings`, tests, complexity, baseline comparison) wired into `.github/workflows/rust-quality.yml` (macOS runner) with `reports/quality/baseline.json` tracking
- **Developer docs** — `documents/development.md` (env files, mocks, resolution order, CI)

### Changed

- **Endpoint no longer required upfront** — missing endpoint/model resolve to defaults instead of erroring (`JEV_API_URL is not set` is gone; `setup` is the recommended path)
- **Complexity refactor** — max cyclomatic complexity 44 -> 12, CC 16+ functions 3 -> 0, CC<=10 ratio 96.6% -> 99.6%; behavior-preserving splits only
- **README** — Quick Start rewritten around `kaseifu setup`; `.env` instructions moved to developer docs

## [0.2.0] - 2026-10-12

### Changed

- **Discover scoring (breaking scale change)** — candidate `score` is now 0..=1 (was 10..16). File score = `0.60 x filename_similarity + 0.25 x token_similarity + 0.15 x extension_match`; directory score = `0.85 x max + 0.15 x mean(top 3)`. Count alone no longer ranks first
- **Candidate IDs** — assigned after score sorting, so D1 is always the top candidate
- **`matched_terms`** — now contains only actually-matched search terms (was the full file path)
- **`similarity_score`** — now a computed value (was a fixed 1.0)
- **Target parent exclusion** — the file's own parent directory is never offered as a move destination
- **ASCII-only dashboard chrome** — CJK-font terminals render box-drawing (`─`) and block (`█`) glyphs double-width, scattering right borders (measured pixel-exact on-device). Frame, dividers (`|-- SECTION --|`), bars (`#`/`.`), truncation (`...`), and markers are now pure ASCII; colors and layout unchanged
- **Smarter path shortening** — a leading `~`/`.`/root is dropped instead of kept (`.../parent/last`), so shortened paths stay distinguishable
- **Ranked footer** — notes `(incl. NONE)` when the Jev distribution contains `NONE`

### Added

- **Rich CLI Cyber Dashboard** — self-drawn ANSI-aware panels, candidate list with relative score bars, `--format auto|rich|json` (global flag), `discover --all` / `--verbose`, `NO_COLOR` / `TERM=dumb` and non-TTY fallbacks
- **Score breakdown** — per-file filename/token/extension similarity via `KASEIFU_DEBUG=1` and `breakdown_line()`
- **Directory age adjustment** — evidence mtimes feed a capped bonus (`+0.10`, linear over 365 days, 1-day floor) and ties now break older-first; `established: ~N days` reasons, `SimilarFile.modified_at` (optional, JSON-compatible)
- **Classify Rich dashboard** — Jev ranking (descending raw probabilities, top 5 + `--all`, `NONE` support, out-of-top-5 selection always shown), separate JEV DECISION and Rust POLICY verdict sections; `classify --all` / `--verbose`; decision diagnostics moved to stderr behind `--verbose`
- **Inspect Rich dashboard** — three layers (FILE summary, SEMANTIC SIGNALS, DIRECTORY CONTEXT + `--verbose` DETAILS), nearby entries capped at 5 + `--all`, `ls -p` style markers, KiB sizes, short datetimes; JSON output unchanged
- **Panel section dividers** (`|-- SECTION --|`) with ANSI-aware width alignment

### Removed

- **`rich-rs` dependency** — evaluated during selection, then removed after its last usage was replaced by the self-drawn panel; one less third-party dependency

## [0.1.0] - 2026-09-29

### Added

- **CLI binary `kaseifu`** — renamed from `semantic-file-organizer` for cleaner UX
- **Phase 1: Observe** — FileContext generation from filesystem metadata, Spotlight (`mdls`), and extended attributes (`xattr`)
- **Phase 2: Normalize** — noise filtering, representation unification, semantic signal extraction (`M:`, `K:`, `F:`, `X:` prefixes)
- **Phase 3: Discover** — Spotlight-based (`mdfind`) candidate discovery with directory aggregation and scoring
- **Phase 4: Jev** — semantic classification with validated candidates, mock and real HTTP adapter
- **Phase 5: Execute** — transactional move with SQLite journal, collision detection, and undo
- **Phase 6: Automate** — FSEvents watcher with debounce, deduplication, and stability check
- **`kaseifu inspect`** — print FileContext JSON for any file
- **`kaseifu discover`** — list scored candidate destinations
- **`kaseifu classify`** — run full decision pipeline (dry run)
- **`kaseifu organize`** — run pipeline and optionally move files (`--execute`)
- **`kaseifu undo`** — reverse previous moves (`--last N`)
- **`kaseifu watch`** — automatically organize new/changed files in watched directories
- **`KASEIFU_DEBUG=1`** environment variable for debug output
- **Filename-based search terms** (`F:` prefix) — improves discovery accuracy by using file stem as search signal
- **`normalize_terms()`** integration — filters noise keywords before Spotlight search
- Configuration via `config/default.toml` (thresholds, dry_run, etc.)
- Jev credentials via `.env` file (`JEV_API_KEY`, `JEV_API_URL`)
- JSON schemas for FileContext, CandidateDestination, and JevDecision
- Comprehensive test suite (unit + integration tests)

### Changed

- Package name: `semantic-file-organizer` → `kaseifu`
- Binary name: `semantic-file-organizer` → `kaseifu`
- Database path: `data/semantic-file-organizer.db` → `data/kaseifu.db`
- CLI commands: `cargo run -- <cmd>` → `kaseifu <cmd>`

### Fixed

- Dead code warnings (`normalize_filename`, `remove_noise`, `MetadataResult::kind`)
- `normalize_terms()` was not called in discover pipeline (noise filtering was skipped)

[Unreleased]: https://github.com/smapira/kaseifu/compare/v0.8.0...HEAD
[0.8.0]: https://github.com/smapira/kaseifu/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/smapira/kaseifu/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/smapira/kaseifu/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/smapira/kaseifu/compare/v0.4.2...v0.5.0
[0.4.2]: https://github.com/smapira/kaseifu/compare/v0.4.1...v0.4.2
[0.4.1]: https://github.com/smapira/kaseifu/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/smapira/kaseifu/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/smapira/kaseifu/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/smapira/kaseifu/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/smapira/kaseifu/releases/tag/v0.1.0
