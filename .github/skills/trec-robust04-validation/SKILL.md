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
