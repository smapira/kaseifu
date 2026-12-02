# Development Roadmap

A checkbox is marked only when the item is implemented in this repository;
planned or partially implemented work stays unchecked.

## Milestone 1 — Observation

Status: implemented

* [x] Rust project
* [x] CLI
* [x] filesystem metadata
* [x] directory listing
* [x] Spotlight metadata
* [x] xattr
* [x] FileContext JSON
* [x] filter binary xattr (`src/normalize/xattr.rs` reads only known attributes)
* [x] normalize Spotlight values (`src/normalize/metadata.rs`)

---

## Milestone 2 — Normalization

Status: implemented except source URL normalization

* [x] Normalizer module (`src/normalize/mod.rs`)
* [x] filename token extraction (`src/normalize/mod.rs` splits the file stem into `F:` signals)
* [x] stopword removal (system and boilerplate keyword filters)
* [x] hidden/system file filtering (`src/normalize/noise.rs`)
* [x] xattr parsing (`src/normalize/xattr.rs`)
* [ ] source URL normalization (`src/normalize/provenance.rs` is still a stub)

---

## Milestone 3 — Candidate Discovery

Status: implemented

* [x] search term generation (`src/discovery/search_terms.rs`)
* [x] Spotlight search
* [x] similar file model
* [x] parent directory aggregation (`src/discovery/candidates.rs`)
* [x] candidate scoring (`src/discovery/scoring.rs`)
* [x] candidate validation
* [x] discover CLI

---

## Milestone 4 — Jev

Status: implemented

* [x] API client (`src/classifier/jev.rs`)
* [x] request model
* [x] response model
* [x] candidate choice
* [x] probability parsing (`src/models/decision.rs`)
* [x] margin calculation (`src/models/decision.rs`)
* [x] classify CLI

---

## Milestone 5 — Safe Move

Status: implemented

* [x] policy engine (`src/policy/`)
* [x] SQLite history (`src/storage/history.rs`)
* [x] collision protection
* [x] dry-run
* [x] move
* [x] undo

---

## Milestone 6 — Automation

Status: implemented except the context cache

* [x] FSEvents (`src/platform/macos/fsevents.rs`)
* [x] debounce (`src/watch/coordinator.rs`)
* [x] incomplete-download detection
* [ ] cache (`src/storage/cache.rs` records the intended key only)
* [x] watch command

---

## Current Status

As of v0.16.0 all six phases are implemented end to end, matching the
development stages table in
[`documents/reference/development.md`](../reference/development.md). Jev
classification, Discovery, the journaled move and undo path, and the FSEvents
watcher are available from the CLI. The two unchecked items above (source URL
normalization and the context cache) are supporting work, not missing phases.

The TREC D2D benchmark harness (`kaseifu-bench`, `src/benchmark/**`,
`src/bin/kaseifu_bench.rs`) is implemented. The exploratory 100-input pilot is
summarised in [`documents/reference/benchmark.md`](../reference/benchmark.md)
and measured in
[`documents/plans/dev/20261128-trec-pilot-condition-a-results.md`](../plans/dev/20261128-trec-pilot-condition-a-results.md).
The current TREC Robust04
verification is not complete; its status, open gates and privacy rules are
recorded in `documents/plans/dev/20261127-trec-verification-runbook.md`.

Remaining work:

* The context cache in Milestone 6 is not implemented.
* Source URL normalization in Milestone 2 is not implemented.
* The current TREC Robust04 verification run has not passed its Spotlight index
  gate and has not made a live Jev request; do not treat the interrupted
  Spotlight pilot as a result (see the runbook).

