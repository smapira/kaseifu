---
name: trec-robust04-validation
description: Validate Kaseifu's existing TREC Robust04 benchmark with reproducible gates, fair metric definitions, privacy safeguards, and aggregate-only reporting. Use when preparing or running the Robust04 comparison, auditing its results, or making the smallest necessary benchmark correction.
---

# TREC Robust04 benchmark validation

Use the repository's existing `kaseifu-bench` implementation. This is an evaluation workflow, not a request to build a new benchmark framework.

## Read before work

1. Read `AGENTS.md`. If `SESSION_RULES.md` exists, read and follow it; it is a local supplement and must not be committed unless the owner explicitly requests that.
2. Read the current benchmark instructions and runbook, especially:
   - `documents/plans/user/20261125.md`
   - `documents/plans/dev/20261014g-trec-benchmark-d2d.md`
   - `documents/plans/dev/20261126-trec-ingest-and-filename-strategy.md`
   - `documents/plans/dev/20261127-trec-g4-g6-evaluation.md`
   - `documents/plans/dev/20261127-trec-verification-runbook.md`
   - `documents/plans/dev/20261127-jev-pilot-preflight.md`
3. Inspect `git status`, current commit, existing manifests/results and actual CLI help. Preserve all pre-existing changes and data. Never reset, clean, overwrite or recreate an existing corpus, scatter, index, workspace or result set without explicit authorization.

## Verify the existing implementation first

- Reuse `src/benchmark/{qrels,scatter,gate,search,systems,run}.rs` and the `kaseifu-bench` CLI. Preserve qrels-derived truth logic, formats, defaults and product Discovery behavior.
- Do not create a Python benchmark framework or replace existing BM25/TF-IDF implementations or dependencies.
- Run the repository's targeted checks and actual CLI help before invoking commands; do not infer flags. At minimum, follow the current instructions for `cargo check`, the TREC benchmark tests, `kaseifu-bench --help`, and `run --help`.
- Start with `validate`, `verify-scatter`, and `check-index` against the identified workspace. A sampled index check proves only those sampled queries. Report sample size and separately measure full filename-query coverage when feasible; never claim full indexing from `--samples 5` or `--samples 100` alone.
- Confirm corpus, qrels, manifest and scatter identity; same input set and manifest hash across systems; source documents excluded from candidates; and document IDs still map correctly after filename changes. Record BM25/TF-IDF indexed-document counts.
- Check available disk, memory and existing processes before any expensive indexing or run. If a gate fails or capacity is inadequate, stop before rebuilding or destructive work and report the exact blocker.

## Required execution environment

- Use the existing Tart VM `spotlight-test` for every official benchmark run, Spotlight query/index gate, and corpus-size measurement. Keep all six systems, conditions A–D and size subsets in that guest so results share the instructed environment.
- Do not use the host for benchmark runs, Spotlight checks, index storage, data staging, or as a fallback comparison environment. Historical host measurements may be retained as clearly labeled diagnostics, but they do not satisfy any matrix cell or acceptance criterion.
- Check current guest capacity and readiness before running. If the guest cannot safely hold the required scatter/index data or fails the gate, stop and report the blocker; do not switch to the host. Never resize or reconfigure the VM, move data, delete data, rebuild/reset the index, or clean up storage without explicit authorization for that exact operation.
- Read current benchmark readiness records (including issues #44 and #46 when available), but verify their time-sensitive measurements in the guest before relying on them.

## Guest environment findings (2026-12-02; observations, not authorization)

- The runbook's expected `~/Documents/kaseifu-benchmark` was absent in the
  current `spotlight-test` guest. The TREC workspace is instead under
  `~/kaseifu-tart-benchmark`, with `bin/kaseifu-bench` version 0.16.0 and a
  guest-local APFS sparse image `volumes/TartTrecDiscovery.sparseimage`.
- The data image's APFS volume label is `TartTrecDiscovery`. Scatter manifests
  record roots under `/Volumes/TartTrecDiscovery/...`; mount the image at that
  exact label/path when checking it. Attaching it at another mount path makes
  `verify-scatter` report every manifest path missing. That is a path mismatch,
  not evidence of deletion.
- There is a second image, `tart-trec-index.sparseimage`, with an APFS volume
  named `TartTrecIndex` (12.7 GB virtual; 3.4 GB used; about 8.6 GiB available
  when read-only mounted). It was also unmounted at the first check. Its
  read-only mount contains `.Spotlight-V100`, has no `.metadata_never_index`
  marker, but `mdutil -s` still reports indexing disabled. Do not infer the
  reason or enable indexing without authorization.
- A read-only inventory of the data image found the D2D manifest, the root
  `workspace/scattered` tree, runs, and `cond-B`, `cond-C`, and `cond-D`
  workspaces. Each scatter manifest lists 528,155 files. Five evenly spaced
  manifest entries per condition had matching file presence and sizes; this is
  only a metadata sample.
- Full `verify-scatter` completed for A, B, C and D: each checked 528,155 files
  with zero missing files, size/digest/mtime/filename mismatches, or extras.
  Completed verification did not modify corpus files or manifests.
- At the first check, indexing was disabled on Data, Discovery, and Index
  volumes. No `.metadata_never_index` marker was present at the checked roots;
  guest shell history and seven-day `mdutil` unified logs had no recognized
  state-change command. The original cause remains unknown.
- With explicit owner authorization, `mdutil -i on /Volumes/TartTrecDiscovery`
  succeeded as the guest admin user without `sudo` or `mdutil -E`. Direct
  `mdutil -s` reported Discovery indexing enabled; Data and the separate
  `TartTrecIndex` volume remain disabled. A five-sample `check-index` passed for
  A, B, C and D on the first follow-up. The 2026-12-02 current-build follow-up
  then passed the full gate: `check-index --samples 100` on A–D (`ready=true`,
  528,155 documents, 100/100 name, 100/100 content, 0 reasons), scoped coverage
  528,155/528,155 names and 528,008/528,155 bodies, and full `verify-scatter`
  528,155 files with zero mismatches. The five-sample result is superseded; the
  full gate is recorded in report section 14.2. Data-volume free space remained
  about 11 GiB at `df`'s display precision before and after enabling; no resize,
  cleanup, data move, or index reset/rebuild was performed.
- `src/benchmark/gate.rs::check_index` reads `mdutil` status for `/` and
  `/System/Volumes/Data`, preferring `/`, not the scatter root. `/` is enabled
  while Data is disabled, so `IndexReport.indexing_enabled=true` alone is not
  evidence of the image volume's state. Use direct `mdutil -s` on Discovery and
  the actual scoped `mdfind` probes together.
- 2026-12-10: `~/kaseifu-tart-benchmark/volumes/TartTrecDiscovery.sparseimage`
  (26 GB) mounted read-only at `/Volumes/TartTrecDiscovery` and still held the
  corpus tree, `manifests/d2d-seed42-100.json` (100 entries), `runs/` (69
  artefacts, newest 2026-12-01) and an empty `reports/`; `cond-A` was not on the
  image (B–D were). `mdutil -s /Volumes/TartTrecDiscovery` reported **indexing
  disabled** again, so a new official run needs the owner's authorization to
  re-enable it. The read-only mount changed nothing and the guest was stopped
  afterwards. Listing `workspace/scattered` over that image did not finish within
  240 s; look documents up by path instead of listing 528k entries.
- The earlier #46 capacity calculation is superseded by the 2026-12-02 checks (11
  GiB free, full gates passing). The 2026-11-30 volume expansion was confirmed as
  authorized in advance by the owner on 2026-12-02, so the B–D provenance is not
  in question and #46's "this issue authorizes nothing" sentence is out of date
  for that one action. Do not resize or clean up anything else without separate,
  specific authorization.
- The Tart Guest Agent was unavailable, but SSH to the guest worked. No agent
  installation/configuration was needed or performed. The pre-existing guest
  binary is version 0.16.0 (SHA-256 `8876efd3…`), but its source commit/hash has
  not been matched to the current worktree: its `--discovery-terms` values
  include `tfidf-body`, which no ref in this checkout contains, and its run
  reports have empty commit fields. Do not use it for new official measurements.
  On 2026-12-02 a current build from commit `a674f2e` (SHA-256 `b472369f…`) was
  installed beside it under a distinct name and used for the gates and the new
  measurements; the old binary was left in place.
- **Never stage a scatter source with hard links to an already indexed tree.**
  On 2026-12-02 a staging directory of hard links to condition-A files was used
  to select a subset for `scatter --source`. Spotlight keys its store by file
  id, so those entries were re-pointed at the staging paths, and deleting the
  staging links left them orphaned: `mdfind -onlyin <condition A root>` then
  returned 521,729 instead of 528,155, while `mdls` still resolved the files.
  The 100-sample gate still passed because its probes are by name, so the gate
  alone does not detect this. Copy the selected files, or select by manifest
  path into a directory the index does not already know, instead of hard-linking
  indexed files.
- The data image was detached by another participant at about 16:30 on
  2026-12-02 while an index build was running, and re-attached; the volume then
  reported `kMDConfigSearchLevelTransitioning` and re-imported. Two agents
  measuring the same guest also contaminates timing and memory figures. Check
  `pgrep -fl kaseifu-bench` before and after every timing-sensitive run and
  record the check.

## 2026-12-02 measurement record

- Source commit `a674f2e8b7fad0ce4377f3eb58874dbc351953b8`; guest binary
  `kaseifu-bench` 0.16.0 SHA-256
  `b472369fbd0401d40ddd041acd6765bf85d3f878afe498a5e3b159d376397b3e`.
  The guest has no source checkout, so `reproducibility.kaseifu_commit` is empty
  in guest reports; use the binary hash plus this commit as the identity.
- Gates re-run serially with that build: `check-index --samples 100` passed
  A–D (100/100 name, 100/100 content, 0 reasons, 528,155 documents); scoped
  coverage was 528,155 names and 528,008 bodies per condition; full
  `verify-scatter` checked 528,155 files per condition with zero mismatches.
  Data/Discovery free space was 11 GiB and the 3 GiB headroom was intact.
- Issue #51: 50-input condition-A subset, `body` / `body-sanitized` / TF-IDF.
  Hit@1 0.20 / 0.22 / 0.52; coverage 0.74 / 0.34 / 1.00; zero-candidate inputs
  13 / 33 / 0. `body-sanitized` coverage was a strict subset of `body` coverage.
  Full table and per-input contingency: report section 14.3.
- Issue #47: 100-input condition-A ablation. Default V0 Hit@1 0.00, coverage
  0.24, 76 zero; body V1 Hit@1 0.15, coverage 0.73, 27 zero; V1 gained 15 hits
  and lost none. Report section 14.4.
- Issue #44: C/D shortlist measured (BM25 Hit@1 0.23/0.24; TF-IDF 0.18/0.19),
  and Jev measured on all four conditions with the current build (71 evaluated
  per condition; C/D 71/71 `NONE`). A/B Jev values in the older report used a
  100-input denominator and are not directly comparable. Report sections
  14.5–14.7.
- Issue #44 index-size series: BM25/TF-IDF at 66,019 and 528,155 indexed
  documents on the same corpus; query latency and derived index-build time are
  in report section 14.8. A second scattered corpus with its own Spotlight index
  was **not** created, so the stricter corpus-size series remains unmeasured.
- Jev: 284 requests, 752,383 reported input tokens, $0.031600086 reported spend
  against a $0.105249522 upper-bound projection, 0 failures, 0 requests without
  a body, env-only credentials over SSH stdin. C/D were new spend; every C/D
  answer was `NONE`.
- Issue #23 calibration remains **blocked**: the guest home index has 769,518
  entries but 769,498 are under the benchmark workspace and only 20 are real
  home entries; the benchmark corpus has no owner-labeled correct folders, so
  the coefficients were not re-measured or changed. Report section 14.9.
- The Discovery image was detached cleanly after the runs (`hdiutil detach`
  exit 0); the guest root remained at 11 GiB available. `TartTrecIndex` was not
  attached or modified.
- Still unmeasured: a separate-scatter corpus-size series, a new Spotlight index
  build time, and the #23 labeled calibration. Do not claim #23 or #44's
  stricter latency series complete.

### Second round, same day (report section 15)

- Binary identity: worktree commit `414f79b9` built to SHA-256 `b472369f…`, the
  same bytes as the section-14 build because only documentation changed between
  `a674f2e` and `414f79b`. The #47 V2–V4 round used commit `ebaac4e`
  (`613f5db5…`) and the #23 fixture round commit `b481af9` (`baa0efe6…`), each
  built in a separate worktree and installed under its own name.
- Gates re-ran on the current build before any run: `check-index --samples 100`
  ready for A–D, 528,155 documents, 100/100 name, 100/100 content, 0 reasons.
- Issue #51 at the full 100 inputs: `body` Hit@1 0.15/0.16/0.17/0.17 and coverage
  0.73 with 27 zero-candidate inputs on A–D; `body-sanitized` 0.14/0.12/0.13/0.14
  and coverage 0.27 with 73 zero-candidate inputs. Every arm evaluated 100
  inputs, 0 skipped. First-pass timing was contaminated by a parallel agent on
  the guest; the serial re-runs are the timing rows (e.g. A `body` mean latency
  958 → 563 ms, wall 173.7 → 124.6 s).
- Issue #44 separate corpus: the first 66,019 documents in sorted `doc_id`
  order, scattered flat with `docno` names into a new private root (249,085,574
  bytes, `tree_sha256 caf2cb56…`), `prepare` reproducing the same 100-input
  manifest. Only 18 of the 100 inputs exist in that subset, so every subset row
  reports 18 evaluated / 82 skipped — the denominator difference from the
  same-corpus proxy is the point, not a defect.
- Index build for that root: scatter finished 15:41:57Z, name count complete
  16:26:00Z, first ready `check-index` 16:54:43Z (4,366 s). Upper bound only:
  a competing run, a whole-volume re-import and an external detach all fell in
  that window. Spotlight store grew about 0.29 GiB (shared store, approximate).
- Subset query rows (18 inputs): BM25 Hit@1 0.444, p50/p95 188/310 ms, 34 s
  wall; TF-IDF 0.500, 10/13 ms, 15 s; Spotlight 0.167, 299/847 ms, coverage
  0.67; Kaseifu Discovery 0.00, 428/485 ms, coverage 0.17. The 14.8
  `--bm25-max-docs` series remains a same-corpus proxy and is not merged with
  these rows.
- Issue #47 V2–V4 (benchmark-only variants, not product behaviour): on A, V2 and
  V3 reproduce V0 exactly (Hit@1 0.00, coverage 0.24, 76 zero-candidate inputs,
  candidates mean 47.19, 4.04 terms per input); two V0 runs and two V2 runs gave
  0/100 differing per-input rows. V4 is a structural no-op on flat A, changes
  2 of 100 predicted documents on B with no hit change, and returns nothing on
  opaque D.
- Issue #23 synthetic fixture: 16 files, 4 labelled inputs, 12 arms. The shipped
  coefficients are at a ceiling (nDCG@5 1.000, top-1 1.00); each ladder drops
  only below a threshold (depth < 0.015, worktree < 0.09, known-dir < 0.10).
  No arm had `no_candidate_rate` 1 or `truncated_inputs` > 0. The real-index
  calibration is still blocked; the constants were not changed.
- **Condition A's index lost 6,426 path entries in this round** (see the guest
  findings bullet on hard-link staging). The 100-sample gate still passes and
  Hit@1/coverage/zero-candidate counts are unchanged, but A's `mdfind`-scoped
  candidate sets are slightly smaller and its scoped count is 521,729, not
  528,155. Restoring it needs an authorized `mdutil -E` rebuild.
- Both images were detached at the end (`hdiutil detach` exit 0, no `TartTrec`
  volume mounted) and the guest was left running with no benchmark or
  `mdimport` process. `/System/Volumes/Data` stayed at 11 GiB free.
- Still unmeasured after this round: a clean uncontended index-build time, a
  subset series with a 100-input denominator, full-corpus per-input latency for
  Spotlight and Discovery, and the real-index #23 calibration.

### Third round, same day (report section 17)

- Binary identity: worktree commit `378d588e`, with the term-block change
  uncommitted, built to SHA-256
  `23831e7535469de2155292f992b969903a2eaed2928142db142623d38360c7db` and
  installed as `kaseifu-bench.20261202f-378d588b`. The change makes a
  `--system kaseifu` run with no `--discovery-terms` record
  `diagnostics.discovery_terms` (source `body` or `name-and-metadata`, plus
  `body+name-and-metadata` when a fallback split the inputs); every other
  system's report is unchanged.
- Gates re-ran serially on that build: `check-index --samples 100` ready for
  A–D, 528,155 documents, 100/100 name, 100/100 content, 0 reasons. Scoped
  `mdfind` name counts: **A 521,729** (still the incomplete index of 15.9),
  B/C/D 528,155. Do not report A as a complete-index value.
- Product default on A–D, 100 inputs, seed 42, `K = 100`: source `body` on all
  100 inputs in every condition, 0 empty queries, exactly 20 terms per input
  (mean = median = p95 = 20); Hit@1 0.14/0.12/0.13/0.13; Candidate Hit@5 0.16 in
  every condition and Hit@100 0.17; coverage 0.25 with 75 zero-candidate inputs
  in every condition; latency mean 285–308 ms, wall 100–137 s, max RSS
  343–482 MB. Denominator: 100 evaluated per condition, 0 skipped, 0 errors, 0
  timeouts.
- The default is **not** a re-measurement of either pinned arm: the product's
  body reader reads the whole file as strict UTF-8, while the pinned `body` and
  `body-sanitized` arms read only `<TEXT>`. Coverage 0.25 against 0.27 for
  `body-sanitized` and 0.73 for `body`; the default's document-number-like
  tokens narrow the query.
- The image was detached (`hdiutil detach` exit 0), the guest left running and
  `/System/Volumes/Data` at 11 GiB. All new artefacts are under one new private
  root (`measure-20261202f/`).

## Current-session authorization (2026-12-02)

- The owner authorized enabling Spotlight indexing on `TartTrecDiscovery` and
  requested full scatter checks, the 100-sample gates and the remaining
  measurements without repeated confirmation for ordinary steps. The owner also
  confirmed in-thread that the Jev/API terms are settled and directed the Jev
  comparison to proceed. `mdutil -i on` succeeded on that volume; no erase/reset
  command was used. The index-size series was used while a second scatter was
  still unauthorized.
- **Later on 2026-12-02 the owner directed every remaining open measurement to
  proceed without further confirmation.** That replaces the earlier "no second
  scatter" restriction for the #44 corpus-size series: creating one new
  subset scattered corpus inside the guest, with its own Spotlight index, is now
  authorized, as are the `body-sanitized` 100-input runs on A–D and the #47
  V2–V4 variants. Write new scatters, indexes and runs to new private roots and
  never overwrite the existing A–D data. `mdutil -E`, deleting or replacing
  existing scatters/indexes/runs, moving data, and resizing or reconfiguring the
  VM remain unauthorized.
- The project runbook says the agent does not run `sudo`; if a future command
  requires root, give the owner the one command to run in the guest instead of
  retrieving or requesting a password.
- What the second round actually did with that authorization: created exactly
  one new subset scattered corpus with its own Spotlight indexing (66,019
  documents in a new private root), ran the 100-input `body` and
  `body-sanitized` arms on A–D, ran the #47 V2–V4 variants and the #23 synthetic
  fixture, and wrote only to new private roots. It did **not** run `mdutil -E`,
  resize or reconfigure the VM, delete or replace an existing scatter, index or
  run, or move data. It did delete its own temporary hard-link staging
  directory, and that step damaged condition A's index (see the guest findings);
  the damage is recorded rather than repaired because the repair needs
  `mdutil -E`. **The owner decided on 2026-12-02 to leave condition A at 521,729
  rather than rebuild it**, so treat A's scoped count as 521,729 and prefer B, C
  or D when a complete-index condition is required. Do not run `mdutil -E`
  without a new, specific authorization.
- Keep at least the established 3 GiB Data-volume headroom. Stop any indexing or
  run that would approach that limit, and do not resize or clean up without
  separate, specific authorization.

## Experimental design

- First run a 100-input pilot using the frozen manifest, seed and all four existing conditions: A `docno/flat`, B `docno/uniform`, C `opaque/flat`, D `opaque/uniform`. Reuse valid existing guest artifacts; write new outputs to a distinct, private run location.
- Compare the existing six systems where their prerequisites permit:
  - `random`: existing implementation and fixed seed.
  - `bm25`: existing full-corpus body index and configured parameters.
  - `tfidf`: existing body-text cosine index.
  - `spotlight`: existing `mdfind` query and its returned order; do not describe it as a numeric relevance score.
  - `kaseifu`: existing `predict_kaseifu_with_limit()`/product Discovery search behavior; record its filename/metadata reliance.
  - `jev`: a reranker of the fixed Spotlight candidate list (up to 20), not a corpus-wide search engine. Do not send candidate bodies.
- Report two questions separately: (A) end-to-end systems using their native information sources, and (B) ranking on the same candidate set. For B, compare Spotlight's original top pick, BM25 and TF-IDF scores over that same candidate set, and Jev when supported. Reuse existing indexes and scores; if the capability is absent, describe the gap before making only the smallest tested extension. Report unconditional results and candidate-present conditional accuracy separately.
- Distinguish product folder-destination decisions from document retrieval/ranking. A TREC related-document score does not measure whether the full Kaseifu CLI chose a safe or correct destination.

## Metrics and denominators

- Primary: `Hit@1`.
- Name the existing “at least one judged-positive in the top K” metric `Candidate Hit@K` or `Success@K`; do not call it conventional `Recall@K`.
- If implemented, report conventional `Recall@K` separately as retrieved known positives divided by all known positives in the evaluated corpus.
- Report coverage/eligible inputs, zero-candidate rate, missing-input count, errors/timeouts and exact denominators. Never treat unjudged documents as negative. Separate a failed query from a successful query returning zero candidates.
- Measure query latency separately from index-build time. Report p50/p95, index duration/size, peak memory, CPU and disk only when actually measured. Do not invent or estimate results.

## Jev privacy and authorization

- Before live use, verify applicable dataset terms and Jev data-handling terms permit the specific fields, and ensure the owner has authorized live requests in the current session. Do not infer current authorization from another session. If the current session explicitly confirms permission, do not ask the owner to repeat it; otherwise mark Jev blocked and continue local systems.
- Require all technical gates: a successful Spotlight readiness gate, a real candidate sidecar, reviewed Jev preflight, exact preflight/live payload-byte equality, and credentials from the approved environment-variable source. Follow current CLI and `SESSION_RULES.md`; do not use Keychain fallback.
- Use `--jev-include-body` only when authorized and required by the reviewed preflight. Send only the target document's allowed `<TEXT>` body and approved target metadata/candidate basenames or docnos. Never send candidate bodies, full paths, qrels, topics, judgments, ground truth, or credentials.
- Use serial requests, no retries, and the current documented stop behavior for fatal configuration/response errors or repeated transport errors. Record payload byte counts, token usage and cost as aggregate telemetry without logging body text. Do not add arbitrary request/token/spend caps or relax owner-provided constraints.
- `--jev-dry-run` must make no external request. Keep payloads and per-document artifacts private and outside Git.

## Data handling and reporting

- Keep the corpus, qrels-derived document IDs, candidate lists, per-document results, bodies, payloads, credentials and raw logs private. Do not add them to Git, GitHub issues, README or public reports.
- Use an external private workspace when directed by the runbook. Preserve prior runs and write to a new unique run/output name. Do not run `mdutil -E`, delete indexes, move datasets, alter VM partitions, or run cleanup commands without explicit authorization for that exact action.
- Report aggregate metrics only. Include exact command lines, exit codes, commit SHA, OS/VM details, manifest identity, conditions, index coverage/method, costs, timings and limitations without exposing host-specific absolute paths or individual document information.
- Update documentation only with measured values and clearly labeled uncertainty. State explicitly that qrels-derived document relatedness is a proxy, not TREC's official document-to-document judgment, and that unjudged items are not negatives.
- Before claiming completion, verify the requested systems/conditions and gates, inspect all diffs for private data and accidental changes, run the relevant tests/checks, and list any blocked or unmeasured requirements. Do not commit, push, publish, tag or release unless explicitly requested.

## README benchmark summary and charts

The README is the project landing page, not the complete experimental record. Keep its benchmark presentation selective and leave the full measurements, ablations and caveats in `documents/reference/benchmark.md` and the aggregate report.

- The README Hit@1 chart and table may show the main discovery comparison: BM25, TF-IDF, Spotlight, Kaseifu Discovery using body terms, and the seeded random baseline.
- Omit the Jev reranker and the `Kaseifu Discovery (file name and metadata terms)` ablation from the README chart and table. They remain documented in the benchmark reference and aggregate report; this presentation choice does not delete or invalidate their results.
- Make Kaseifu Discovery visually easy to identify with a distinct, high-contrast label and bar treatment, while keeping the other series readable. Do not rely on color alone: retain the series name and describe the highlight in the chart's accessible description or caption.
- Preserve the measured values, denominator, condition, and important limitations. State that systems use different information sources and that the Discovery result measures candidate discovery, not destination accuracy; do not imply a controlled comparison where one was not run.
- If the README needs a simplified chart, use a README-specific asset rather than editing a chart also embedded in the internal report. Keep chart axes, scale, and bar lengths faithful to the reported values.
