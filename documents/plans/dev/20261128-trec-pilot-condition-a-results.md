# TREC Robust04 D2D pilot: conditions A–D results (aggregate)

- Date: 2026-11-28; conditions B–D, the same-candidate comparison and the
  second Jev live run were added 2026-11-30.
- Status: all four conditions are measured for random, BM25, TF-IDF, Spotlight
  and Kaseifu Discovery. Conditions A and B are also measured for Jev and for
  the same-candidate comparison. The host index loss described in section 3
  was worked around by re-scattering and indexing on the guest; nothing was
  reset or deleted.
- Corrected 2026-12-02: the artefact-mode statement is corrected (the `0644`
  mode and open issue #36 it cited are fixed and measured, section 11 item 12),
  every cell and required comparison without a measurement is listed as blocked
  with its failed gate and missing prerequisite (section 9), and the 2026-11-30
  guest volume expansion carries an unresolved provenance question
  (section 3.1). No measured value was changed or reinterpreted.
- Scope: aggregate results only. This document contains no document
  identifiers, corpus text, qrels rows, candidate lists, request payloads or
  credentials; the only identifiers used are counts, scores, timings, byte
  sizes and the dataset/build hashes listed below. The per-document artefacts
  stay in the private benchmark workspace.
- Related: [verification runbook](20261127-trec-verification-runbook.md),
  [G4/G6 evaluation plan](20261127-trec-g4-g6-evaluation.md),
  [ingest and filename plan](20261126-trec-ingest-and-filename-strategy.md),
  [Jev preflight notes](20261127-jev-pilot-preflight.md).

## 1. What was measured

The pilot evaluates document-to-document relatedness derived from the official
Robust04 qrels. Every system ran on the same frozen manifest: **100 inputs,
seed 42, candidate depth `K = 100`**. Condition A is one flat directory with the
document's `DOCNO` as the `.txt` file name; the other conditions change the
layout and the name only:

| Condition | Directory layout | File name | Systems measured |
|---|---|---|---|
| A | one flat directory | `DOCNO.txt` | five retrieval systems, Jev, `--shortlist` |
| B | 100 seeded directories | `DOCNO.txt` | five retrieval systems, Jev, `--shortlist` |
| C | one flat directory | deterministic opaque `.txt` | five retrieval systems |
| D | 100 seeded directories | deterministic opaque `.txt` | five retrieval systems |

All conditions scatter the same 528,155 documents (1,996,177,038 bytes) with
seed 42, the same `.txt` extension and a pinned modification time; only the name
and the directory placement change.

| System | Implementation | Candidate set |
|---|---|---|
| Random | Seeded draw, one corpus document per input | the single draw |
| BM25 | In-memory inverted index over every corpus body (`k1=1.2`, `b=0.75`) | every document with a positive score |
| TF-IDF | In-memory cosine similarity over every corpus body | every document with a positive score |
| Spotlight | Body-term query against the Spotlight index, `mdfind` order | corpus-scoped hits, 10,000-hit window |
| Kaseifu Discovery | Product search terms from file name and metadata, ranked by the product document score | corpus-scoped Spotlight hits |
| Jev | File-choice rerank over the Spotlight candidates (at most 20 offered) | Spotlight top-20, target `<TEXT>` body in the request |

The five retrieval systems are full-corpus runs. The same-candidate comparison
(section 8) is a different experiment: it freezes the Spotlight top-20 and
reranks only that list with BM25, TF-IDF or Jev. All systems read the same
corpus and manifest, but they do **not** use the same information: BM25 and
TF-IDF read bodies, Spotlight queries its own full-text index, Discovery sees
names and metadata, and Jev reranks a Spotlight candidate set. These are
end-to-end pipeline results, not retrieval quality under equal information.

## 2. Reproducibility identity

| Item | Value |
|---|---|
| Source | commit `d4f12a4` with the worktree's uncommitted TREC/JeV changes |
| Binary (A and B five-system runs) | `target/release/kaseifu-bench` 0.16.0, SHA-256 `96b9fd7dadc8d5ec…` (byte-identical on host and guest) |
| Binary (default-path regression) | SHA-256 `2808bd031e9f234e00de6a25c8ff99abbeb334dddb662104c357278b5e40d638` |
| Binary (A/B shortlist, Jev re-runs, C/D runs) | SHA-256 `250b566e6de07851a512e33a8f75b01779d7523bc2d632909ebfc809faf3222a` |
| Toolchain | rustc 1.99.1, cargo 1.99.1 |
| Host | macOS 26.4.1 (25E253), arm64, 8 CPU, 16 GiB |
| Guest | macOS 26.6.2 (25G83) under Tart 2.42.0, arm64, 4 vCPU, 8 GiB |
| Qrels | 6,543,541 B, SHA-256 `f8f2c972…`, 249 topics (topic 672 absent), 17,412 positive judgments, 15,940 positive documents |
| Corpus | 528,155 files, 1,996,177,038 bytes, tree SHA-256 `37d8175d…` (condition A) |
| Scatter trees | A `37d8175d…`, B `871a66a2…`, C `fe9cb2f7…`, D `05863b36…`; each matches the stored host manifest |
| D2D manifest | file SHA-256 `395c0966…`, internal hash `802e5031…`, identical on host A–D and guest |
| Denominator | 100 evaluated inputs, 0 skipped in every condition |
| Tests | 66 integration tests (`v090`, `v016` G4/G6, Jev, scatter-filename), the benchmark unit tests including the new shortlist cases, and 71 Python ingest tests, all passing |

**Ground truth.** Two documents are related when they share at least one topic
on which both received a positive judgment. Only positive judgments are read;
an unjudged document is never treated as negative. This is a qrels-derived
document-to-document proxy, not a human D2D judgment.

**Candidate Hit@K.** An input is counted at K when at least one judged-relevant
document appears in its first K candidates. It is an indicator per input, not
conventional Recall@K (which would need the share of all relevant documents
retrieved). `Hit@1` equals `Candidate Hit@1` for every deterministic system.

## 3. Gates and index evidence

- `validate`: pass. Qrels and corpus above; the corpus root is not excluded by
  the product's destination rules.
- `verify-scatter`: pass on conditions A–D and on the guest workspace. Each fresh
  2026-11-30 check read 528,155 files with every mismatch list (`missing`,
  `size_mismatch`, `digest_mismatch`, `mtime_mismatch`, `filename_mismatch`,
  `extra_files`) empty. The D check took 155.4 s.
- `check-index --samples 100`: the five-probe default is a latency/stability
  probe, not a completeness proof. On 2026-11-30 each condition passed a
  100-sample gate (100/100 by name, 100/100 by content, 0 reasons): A and B at
  13:57–14:00Z, C at 15:32Z and D at 16:37Z.
- Full coverage (measured separately, no rebuild):
  `mdfind -onlyin <scattered>/ 'kMDItemFSName == "*.txt"'` and
  `'kMDItemTextContent == "*"'`. Each condition returned
  **528,155/528,155 name hits and 528,008/528,155 non-empty body attributes**;
  the 147 documents without a body attribute appear in every index, so they are
  a document property (no extractable text), not an indexing failure.

### Index timeline (2026-11-28, UTC)

| Time | Event |
|---|---|
| 07:10–07:15 | Full coverage measured on host A–D: 528,155/528,155 names, 528,008/528,155 bodies |
| 07:14:00–07:14:18 | `check-index` ready, 5/5 name and 5/5 content (A, B, D) |
| 07:24:01 | Condition A gate ready, 5/5 |
| 07:24:01–07:24:33 | Condition A Spotlight run: 0 candidates on 100/100 inputs — **invalid**, the index disappeared during the run |
| 07:25 | Condition A Kaseifu gate: 0/5 |
| 07:28 | Scoped count 0; a general query outside the corpus also returned 0 |
| 08:02 | All four conditions: 0/5, ten reasons each |

macOS reports indexing enabled on the Data volume and mdworkers are running,
so the index is being rebuilt. No reset command was issued in this session
(`mdutil -E` was never run), and the exact trigger is undetermined. The guest's
dedicated APFS volume kept its index and passed 5/5 plus the full counts, so
the guest was used for every index-dependent run.

### 2026-11-30 guest rebuild

The guest volume was expanded and the missing conditions were re-created from
condition A's scatter. *(This sentence is preserved as recorded; the volume
expansion it describes is **not** authorized by #46 and is not confirmed — see
section 3.1.)* The scatter copies document bytes, and the proof is the
tree hash, not a claim: B, C and D each reproduce the tree SHA-256 recorded in
the earlier host manifest. No corpus image, prior index or prior result was
modified.

| Condition | Scatter tree | `verify-scatter` | 100-sample gate | Full coverage (name / body) |
|---|---|---|---|---|
| A | `37d8175d…` | 528,155 checked, 0 mismatches | ready, 100/100 + 100/100 | 528,155 / 528,008 |
| B | `871a66a2…` | 528,155 checked, 0 mismatches | ready, 100/100 + 100/100 | 528,155 / 528,008 |
| C | `fe9cb2f7…` | 528,155 checked, 0 mismatches | ready, 100/100 + 100/100 | 528,155 / 528,008 |
| D | `05863b36…` | 528,155 checked, 0 mismatches | ready, 100/100 + 100/100 | 528,155 / 528,008 |

### 3.1 Provenance question: the 2026-11-30 guest volume expansion (unresolved)

The "2026-11-30 guest rebuild" paragraph above is inconsistent with #46, and
this correction does not settle it. Neither side is edited to match the other.

- **What #46 records.** #46 is the environment-preparation issue for exactly this
  work. Creating, resizing, reconfiguring or snapshotting a VM is listed as out
  of scope, "creating this issue does not authorize any of the above", and the
  2026-11-28 read-only preflight states that "no cleanup, data movement,
  deletion, index reset or rebuild, VM change, or benchmark/API run" was
  performed. Its capacity gate is recorded as failing on the guest: 10.73 GiB
  free against a derived B–D need of 13.79 GiB / 14.81 GB, short 3.06 GiB /
  3.29 GB before headroom and 6.06 GiB / 6.51 GB with 3 GiB headroom.
- **What this report records.** That the guest volume was expanded, that B, C and
  D were re-created from condition A's scatter, and that each condition then
  passed `verify-scatter`, a 100-sample gate and full scoped coverage (table
  above). Those values are left exactly as recorded.
- **What the repository can evidence.** The figures, commands and timestamps in
  this document, and the code paths it cites. The repository alone cannot
  establish authorization or the current guest state. The read-only guest
  observations below establish that a separate benchmark image and its
  condition directories exist, but do not validate their contents against the
  recorded run artifacts or settle authorization (section 13).
- **State: unknown, pending the owner's confirmation.** Two readings stay open
  and neither is asserted here. (a) The operation was authorized outside #46,
  in which case #46's scope statement is out of date for that one action and
  #46 needs the amendment. (b) It was not performed as described, in which case
  the *provenance* of the B–D values is wrong — not the numbers themselves —
  and those cells need re-measurement before they can be cited as guest
  results.
- **Read-only current guest investigation (2026-12-02).** The first check used
  the runbook's expected `~/Documents/kaseifu-benchmark`, which is absent. That
  path assumption was wrong; it was not evidence that the prior data had
  disappeared. The actual guest root is `~/kaseifu-tart-benchmark`, which has a
  `kaseifu-bench` 0.16.0 binary and the sparse image
  `volumes/TartTrecDiscovery.sparseimage`. Its APFS volume has a 48.3 GB virtual
  capacity and 21.0 GB in use; the sparse backing image occupied about 27.6 GB.
  The image was not attached at the first check. A temporary read-only attach at
  the volume's expected `/Volumes/TartTrecDiscovery` mount point exposed the D2D
  manifest, `workspace/scattered`, runs, and B/C/D condition directories. A
  second, separate `tart-trec-index.sparseimage` contains a `TartTrecIndex` APFS
  volume; it too was unmounted. Its read-only mount showed `.Spotlight-V100`, no
  `.metadata_never_index` marker, and `mdutil` still reported indexing disabled.
  That index volume has 12.7 GB virtual capacity, 3.4 GB in use, and 8.6 GiB
  available when mounted. Each of the four scatter manifests lists 528,155
  files, and a metadata-only sample
  at five evenly spaced manifest positions per condition found all 5 paths with
  recorded sizes matching. The manifests record roots below that mount point.
  Attaching the image at a different path made `verify-scatter` report all
  528,155 manifested files missing; this was a mount-path mismatch, not accepted
  evidence of data loss. A full read-only `verify-scatter` at the recorded mount
  point ran for over six minutes without completing; repeating the same scan was
  stopped after about two minutes to avoid redundant I/O. Full content integrity
  is still unverified. A five-sample `check-index` attempt also did not finish;
  no readiness result was obtained. Both images were detached afterward. The
  guest Data volume had 10 GiB available. Spotlight indexing reported enabled
  on `/` but disabled on the Data, Discovery, and Index volumes. No
  `.metadata_never_index` marker was found at the checked Data-volume root,
  `/Volumes`, or either image-volume root; the cause remains unknown and
  indexing was not enabled. Read-only checks of the available guest zsh history
  found no `mdutil` commands; a seven-day unified-log query for the `mdutil`
  process had no recognizable `-i on`, `-i off`, or `-E` action. This does not
  prove who changed the state or why. The current `check-index` code reads
  `mdutil` status for `/` and `/System/Volumes/Data`, preferring `/`, not the
  scatter root. Its `indexing_enabled` field can therefore say `true` while the
  corpus volume is disabled; the separate read-only `mdutil -s` result and
  scoped `mdfind` probes are needed. The guest binary is version 0.16.0, but
  its source commit/hash has not been matched to the current worktree. No
  benchmark run, Jev request, data move, or index change was performed. SSH
  worked; no Tart Guest Agent installation or configuration was attempted. This
  explains why the data was not found at the initially searched path, but does
  not settle whether the historical volume expansion was authorized or whether
  all current files match the recorded run outputs.
- **Evidence that would settle it, without a new measurement.** (1) The owner's
  statement of whether a guest disk/volume operation was authorized, and when.
  (2) The guest's own read-only record: `diskutil list` / `diskutil apfs list`
  for the container and volume sizes, plus the modification times of the B, C
  and D `workspace/manifests/scattering.json` and `runs/` entries. (3) The
  private B–D run JSONs: `started_at` / `finished_at`, the recorded binary
  SHA-256 and `reproducibility.manifest.sha256` (`src/benchmark/run.rs`) must
  agree with section 2 and with the stored scatter manifests.

## 4. Results — conditions A–D

Condition A in detail; the compact B–D view is below. Hit@1 over the same 100
inputs. The existing chart is unchanged:

![Horizontal bar chart of Hit@1 on the TREC Robust04-derived D2D pilot: BM25 44%, TF-IDF 40%, Spotlight 16%, Random 0%, Kaseifu Discovery 0%, Jev 0%.](../../../assets/trec-pilot-hit1.svg)

| System | Hit@1 | Candidate Hit@5 | @10 | @20 | @50 | @100 | Coverage | Zero-candidate inputs |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| BM25 | 0.44 | 0.65 | 0.72 | 0.81 | 0.89 | 0.93 | 1.00 | 0 |
| TF-IDF | 0.40 | 0.60 | 0.68 | 0.71 | 0.82 | 0.84 | 1.00 | 0 |
| Spotlight | 0.16 | 0.26 | 0.33 | 0.40 | 0.44 | 0.46 | 0.71 | 29 |
| Random | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 1.00 | 0 |
| Kaseifu Discovery | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 |
| Jev (body rerank) | 0.00 | 0.04 | 0.05 | 0.05 | 0.05 | 0.05 | 0.07 | 29 |

Candidate Hit@1 equals Hit@1 for every row. Coverage is the share of evaluated
inputs with a non-empty top-1 candidate. The 29 Spotlight and Jev zero-candidate
inputs are genuine empty result sets, not timeouts: every run recorded zero
mdfind timeouts.

![Line chart of Candidate Hit@K at K = 1, 5, 10, 20, 50 and 100: BM25 44-93%, TF-IDF 40-84%, Spotlight 16-46%, Random and Kaseifu Discovery 0%, Jev 0-5%.](../../../assets/trec-pilot-candidate-hitk.svg)

- BM25 and TF-IDF score every corpus document positive, so their candidate set
  is the whole 528,154 and their top-K is a slice of it. Their `@100` values are
  not "all relevant documents retrieved".
- Spotlight fills its 10,000-hit window and truncates the stored list at K; one
  input returned 9,999 candidates. Spotlight publishes no numeric relevance
  score, so its order is the system output.
- Jev can offer at most 20 candidates, so its `@50` and `@100` equal `@20` by
  construction.

### Conditions B–D

The detailed A table is not repeated for every condition. The compact view is
Hit@1 / Candidate Hit@20 / coverage:

| System | A | B | C | D |
|---|---:|---:|---:|---:|
| Random | 0.00 / 0.00 / 1.00 | 0.00 / 0.00 / 1.00 | 0.00 / 0.00 / 1.00 | 0.00 / 0.00 / 1.00 |
| BM25 | 0.44 / 0.81 / 1.00 | 0.44 / 0.81 / 1.00 | 0.44 / 0.81 / 1.00 | 0.44 / 0.81 / 1.00 |
| TF-IDF | 0.40 / 0.71 / 1.00 | 0.40 / 0.71 / 1.00 | 0.40 / 0.71 / 1.00 | 0.40 / 0.71 / 1.00 |
| Spotlight | 0.16 / 0.40 / 0.71 | 0.15 / 0.39 / 0.71 | 0.16 / 0.40 / 0.71 | 0.15 / 0.39 / 0.71 |
| Kaseifu Discovery | 0.00 / 0.00 / 0.24 | 0.00 / 0.00 / 0.24 | 0.00 / 0.00 / 0.00 | 0.00 / 0.00 / 0.00 |

Jev and the `--shortlist` comparison have no C/D data anywhere in this document.
Those four cells are **blocked**, not left out for space: each needs a guest run
that has not happened, and Jev additionally needs a reviewed preflight and an
env-only credential. Section 9 names the failed gate and the missing
prerequisite for each.

The body systems are exactly invariant: the fresh random, BM25 and TF-IDF
candidate sidecars are byte-identical across A–D (BM25
`a5153ab2…`, TF-IDF `86bc869b…`, random `dad375d3…`). Spotlight moves by 0.01
between the flat conditions (A/C) and the 100-directory conditions (B/D), which
is inside the ±0.02 run-to-run band measured earlier; it is not evidence of a
layout effect. Kaseifu Discovery changes more: coverage is 0.24 with `DOCNO`
names and exactly 0.00 with opaque names, while Hit@1 is 0.00 in every
condition. The zero hits are not a candidate-depth artefact—the A/B runs
returned a mean of 47.2 candidates over all 100 inputs (max 4,336) and still
found no judged-relevant document.

### Latency (condition A)

![Grouped horizontal bar chart on a log scale of mean and p95 per-input latency: random 4/7 ms, Kaseifu Discovery 228.8/265 ms, Jev 107.5/173 ms, TF-IDF 83.7/104 ms, Spotlight 491/1082 ms, BM25 1473/2463 ms.](../../../assets/trec-pilot-latency.svg)

| System | Mean ms | p95 ms |
|---|---:|---:|
| Random | 4.0 | 7.0 |
| Kaseifu Discovery | 228.8 | 265.0 |
| Jev (body rerank) | 107.5 | 173.0 |
| TF-IDF | 83.7 | 104.0 |
| Spotlight | 491.0 | 1,082.0 |
| BM25 | 1,473.0 | 2,463.0 |

Latency is per-input wall time for the system's own work on the 4-vCPU guest.
The host cross-check of the body-only systems gave the same retrieval metrics
with BM25 at 1,557 ms mean, TF-IDF at 87.7 ms and random at 2.8 ms. **Latency
was measured at one corpus size only (528,155 documents); multi-corpus-size
latency was not measured.**

### Kaseifu Discovery, reported separately

Discovery builds its query from the file name and metadata and ranks the
returned documents with the product document score. Under `DOCNO` file names
the names carry no content words, so:

- **A/B (DOCNO names):** 24 of 100 inputs produced any candidate (76
  zero-candidate inputs); no input had a judged-relevant document at any K, so
  Hit@1 and every Candidate Hit@K are 0.00; the candidate count averaged 47.2
  over all 100 inputs (max 4,336); 108.2 s wall time and 451 MB max RSS for the
  100 inputs on A.
- **C/D (opaque names):** 0 of 100 inputs produced a candidate; candidate mean
  0.0; every K is 0.00; 68.9 s / 82.4 s wall time and 457 MB / 471 MB max RSS.
- The diagnostic `inputs_with_empty_terms` is 0 in every condition: Discovery
  did produce query terms, so the 0.00 coverage is a **no-hit search**, not an
  empty-query refusal. The opaque name removes the only name content that ever
  produced a candidate, but even the `DOCNO` names never produced a relevant
  hit.
- Two A runs 90 minutes apart produced byte-identical candidate sidecars, so
  the ordering is deterministic for a fixed corpus and index.

This is a property of the condition, not a missed retrieval: the names and
metadata Discovery sees carry no useful content word, and even when it returns
candidates they never reach a judged-relevant document.

### Spotlight coverage and stability

Index coverage and result coverage are different numbers: the index held
528,155/528,155 file names, while 29 of 100 inputs produced no Spotlight hit
for their body-term query (coverage 0.71). Those empty result sets are real, not
timeouts.

Two Spotlight runs 90 minutes apart kept the same top-1 on 95/100 inputs and
shared 97.8% of their top-20 sets, but the order moved enough to change
Candidate Hit@20 by 0.01 (0.39 in the earlier K=20 pilot, 0.40 here). Treat
Spotlight deltas below about 0.02 as noise. The A–D results follow that rule:
A .16/.40, B .15/.39, C .16/.40, D .15/.39.

## 5. Filename and layout analysis (conditions A–D)

| Condition | Layout | File name | State |
|---|---|---|---|
| A | flat | `DOCNO.txt` | measured: five retrieval systems, Jev, `--shortlist` |
| B | 100 seeded directories | `DOCNO.txt` | measured: five retrieval systems, Jev, `--shortlist` |
| C | flat | deterministic opaque `.txt` | measured: five retrieval systems |
| D | 100 seeded directories | deterministic opaque `.txt` | measured: five retrieval systems |

All four conditions scatter the same 528,155 documents (1,996,177,038 bytes) with
seed 42, the same `.txt` extension and a pinned modification time; only the name
and the directory placement change.

**Measured:** random, BM25 and TF-IDF are unaffected by the filename strategy and
the layout. Their candidate sidecars are byte-identical across A–D, and the
fresh condition-A runs reproduce those exact bytes. A host-versus-guest run also
produced byte-identical sidecars for all three. This is expected: they read
bodies and document ids, never names or paths. Fresh random runs on A–D all
scored Hit@1 0.00 with coverage 1.00.

Spotlight is stable within its measured ordering noise: A 0.16/0.40,
B 0.15/0.39, C 0.16/0.40, D 0.15/0.39 (Hit@1 / Candidate Hit@20). The 0.01
flat-versus-directory difference is inside the ±0.02 band, so this report makes
no layout claim for Spotlight.

Kaseifu Discovery is the one system with a clear condition effect: coverage
0.24 on A/B (`DOCNO` names) and 0.00 on C/D (opaque names), with Hit@1 0.00 in
every condition. The effect is on whether any candidate is returned, not on
relevance ranking; the earlier A/B candidate sets already contained no
judged-relevant document at any K.

**Not measured — blocked cells, not omissions:** Jev and the `--shortlist`
comparison on C/D. Jev was run on A and B only; the shortlist comparison was
run on A and B only. The C/D Spotlight sidecars exist, but no Jev run is
recorded for either and neither C/D comparison has been run (section 6: C/D were
never sent to Jev). Section 9 records the failed gate and the missing
prerequisite for each of these four cells. No claim is made about how Jev or
the same-candidate rerank behaves on opaque names.

One design tradeoff is independent of the scores: `DOCNO` names expose the TREC
document id in the path (acceptable only inside the private corpus), while
opaque names hide it at the cost of removing every content word Discovery could
use.

## 6. Jev status and cost

The live pilot ran on conditions A and B after the owner confirmed in-thread
that the NIST and Jev terms are settled and directed the runs to proceed. The
2026-11-30 A run repeated the earlier A plan; B used the same body-inclusive
plan over B's own Spotlight top-20. No other live call was made.

| Item | Condition A | Condition B |
|---|---:|---:|
| Reviewed preflight | model `jev-latest`, body-inclusive, 71 requests | model `jev-latest`, body-inclusive, 71 requests |
| Payload bytes / token upper bound | 628,254 / 628,254 | 628,257 / 628,257 |
| Projected spend (upper bound) | $0.026386668 | $0.026386794 |
| Attempts / failures | 71 / 0 | 71 / 0 |
| Inputs without a body | 0 | 0 |
| Answers | 7 choices, 64 `NONE` | 8 choices, 63 `NONE` |
| Reported tokens | 189,286 | 189,329 |
| Reported spend | **$0.007950012** | **$0.007951818** |
| Results (Hit@1 / CandHit@5 / @10 / @20 / coverage) | 0.00 / 0.04 / 0.05 / 0.05 / 0.07 | 0.00 / 0.04 / 0.04 / 0.05 / 0.08 |
| Zero-candidate inputs | 29 | 29 |
| Wall time | 60 s | 64 s |

Across both runs: **142 requests, 378,615 reported input tokens, $0.015901830
reported against a $0.052773462 upper-bound projection**, 0 failures, 0
requests without a body. The live run refuses unless the model, payload mode,
D2D manifest, candidate sidecar and every payload hash match the preflight; it
did match in both conditions. C/D were not sent to Jev.

Credentials were resolved from the environment only (`KASEIFU_KEY_SOURCE=env`),
passed over SSH stdin, never printed, stored on the guest, or written to a file.

## 7. Measured costs

All values are wall time and maximum resident set size for one 100-input
condition-A run. Index build time is derived as total wall time minus the summed
per-input latency; it is an estimate, not a separate timer.

| System | Guest wall s | Host wall s | Index build (derived) | Max RSS guest / host |
|---|---:|---:|---:|---:|
| BM25 | 594.1 | 348.6 | ≈447 s guest / ≈193 s host | 3.19 GB / 1.38 GB |
| TF-IDF | 405.6 | 182.2 | ≈397 s guest / ≈173 s host | 2.71 GB / 2.10 GB |
| Random | 77.1 | 20.5 | none | 968 MB / 369 MB |
| Spotlight | 152.5 | — | not remeasured | 451 MB |
| Kaseifu Discovery | 108.2 | — | none (queries Spotlight) | 451 MB |
| Jev | 170.5 | — | none | 452 MB |

Peak memory footprint (which can exceed the resident set) measured 3.24 GB for
BM25 and 3.20 GB for TF-IDF on the host.

Spotlight's own index build was not remeasured here; the guest index already
existed. An earlier session recorded a 1.55 GB index store for 528,155 documents
and roughly 11.6k documents per minute, which is background, not a result of
this run. Full-coverage counts cost 19–25 s per condition.

The 2026-11-30 runs on the final binary are one 100-input condition each:

| Run | Wall s | Max RSS |
|---|---:|---:|
| B BM25 default (regression) | 357.2 | 2.67 GB |
| B TF-IDF default (regression) | 320.5 | 3.20 GB |
| A BM25 shortlist | 378.8 | 1.89 GB |
| A TF-IDF shortlist | 371.2 | 1.89 GB |
| B BM25 shortlist | 351.4 | 1.91 GB |
| B TF-IDF shortlist | 368.1 | 1.91 GB |
| C random / BM25 / TF-IDF | 47.3 / 277.2 / 283.1 | 0.84 / 3.05 / 3.18 GB |
| C Spotlight / Kaseifu Discovery | 104.1 / 68.9 | 0.46 / 0.46 GB |
| D random / BM25 / TF-IDF | 56.8 / 369.4 / 379.3 | 0.41 / 2.98 / 3.19 GB |
| D Spotlight / Kaseifu Discovery | 131.7 / 82.4 | 0.47 / 0.47 GB |
| Jev A / B live | 60 / 64 | not measured this run (452 MB earlier) |

The shortlist runs still build the full BM25/TF-IDF index, so their wall time is
not a 20-document index cost. Their per-input scoring also traverses the
existing postings with a 20-entry keep map: mean per-input latency was 512–527
ms for BM25 and 713–749 ms for TF-IDF, versus 113.9 ms for the default TF-IDF
run on B. The quality comparison is valid; the shortlist latency is a property
of this implementation, not a lower bound.

## 8. Same-candidate scoring (`--shortlist`)

The harness now accepts `--shortlist <candidates-spotlight-*.json>` with
`--system bm25` or `--system tfidf`. The option is rejected for every other
system and when combined with `--jev-candidates`; the sidecar must declare
`system: spotlight`, exactly like the Jev candidate input.

Per input, the offered list goes through the same `canonical_candidates`
builder the Jev path uses: the source document, duplicate ids and ids outside
the corpus are removed, and the list is capped at the 20-candidate file-choice
window. BM25/TF-IDF score only that frozen list with the existing index and
return a permutation of it. A zero-scoring document stays in the list and sorts
after the positive ones; ties keep the offered order. `results.shortlist`
records the sidecar SHA-256 and input count, the number of inputs with a
non-empty list, the number whose list contains ground truth (the ceiling),
Hit@1 over those inputs, and the ceiling rate over all evaluated inputs.

`coverage` for a shortlist run is the share whose list was non-empty (0.71),
not a property of the body scorer. Candidate Hit@20 equals the ceiling by
construction because every frozen list is at most 20 and K is 100.

**Condition A (100 inputs):**

| System | Hit@1 | CandHit@5 | @10 | @20 | Coverage | Hit@1 given shortlist | Ceiling all / given |
|---|---:|---:|---:|---:|---:|---:|---:|
| Spotlight | 0.16 | 0.26 | 0.33 | 0.40 | 0.71 | 0.225 | 0.40 / 0.563 |
| BM25, full corpus | 0.44 | 0.65 | 0.72 | 0.81 | 1.00 | 0.479 | 0.40 / 0.563 |
| BM25, shortlist | 0.23 | 0.35 | 0.38 | 0.40 | 0.71 | 0.324 | 0.40 / 0.563 |
| TF-IDF, full corpus | 0.40 | 0.60 | 0.68 | 0.71 | 1.00 | 0.408 | 0.40 / 0.563 |
| TF-IDF, shortlist | 0.17 | 0.28 | 0.36 | 0.40 | 0.71 | 0.239 | 0.40 / 0.563 |
| Jev | 0.00 | 0.04 | 0.05 | 0.05 | 0.07 | 0.000 | 0.40 / 0.563 |

**Condition B (100 inputs):**

| System | Hit@1 | CandHit@5 | @10 | @20 | Coverage | Hit@1 given shortlist | Ceiling all / given |
|---|---:|---:|---:|---:|---:|---:|---:|
| Spotlight | 0.15 | 0.27 | 0.32 | 0.39 | 0.71 | 0.211 | 0.39 / 0.549 |
| BM25, full corpus | 0.44 | 0.65 | 0.72 | 0.81 | 1.00 | 0.479 | 0.39 / 0.549 |
| BM25, shortlist | 0.21 | 0.33 | 0.36 | 0.39 | 0.71 | 0.296 | 0.39 / 0.549 |
| TF-IDF, full corpus | 0.40 | 0.60 | 0.68 | 0.71 | 1.00 | 0.408 | 0.39 / 0.549 |
| TF-IDF, shortlist | 0.17 | 0.27 | 0.34 | 0.39 | 0.71 | 0.239 | 0.39 / 0.549 |
| Jev | 0.00 | 0.04 | 0.04 | 0.05 | 0.08 | 0.000 | 0.39 / 0.549 |

The full-corpus rows are references, not same-candidate rows: BM25/TF-IDF there
rank all 528,154 documents. The fair comparison is the four shortlist rows.
BM25 is the strongest reranker of the frozen list on both conditions (0.23 on
A, 0.21 on B), TF-IDF reaches 0.17, Spotlight 0.16/0.15, and Jev chose a
relevant document on none of the 7/8 inputs where it chose at all.

Two limits matter. First, the ceiling over all 100 inputs is 0.40/0.39, so no
reranker of this candidate set can reach full-corpus BM25's 0.44; the 29 inputs
with an empty Spotlight result are unreachable. Second, **within the 71 inputs
that have a list**, the ceiling is 0.563/0.549, which is above full-corpus
BM25's 0.479: the candidate set is not the only limit, and the measured
rerankers leave attainable hits on the table. The A-versus-B difference for
BM25 (0.02) is two inputs and is not separated from Spotlight ordering noise.

**Implementation and tests.** The change is confined to the benchmark module:
`canonical_candidates` is now shared by the Jev and shortlist paths;
`rank_by_full_order` and `rank_shortlist` centralise the two orderings;
`Bm25Index::predict_shortlist` and `TfIdfIndex::predict_shortlist` score the
frozen list through the existing scoring cores; `evaluate_with_shortlist`
threads the sidecar through the run and records `ShortlistStats`; and the CLI
validates the flag and loads the sidecar with the same Spotlight check as Jev.
Tests cover the permutation, a positive document outside the shortlist never
appearing, duplicate/unknown/source filtering, the CLI rejection, and the
conditional/ceiling arithmetic. The default path is unchanged: a no-flag
regression on B produced BM25 sidecar `a5153ab2…` and TF-IDF `86bc869b…`,
byte-identical to the pre-change runs, and the JSON has no `results.shortlist`
key when the flag is absent. No commit, push or issue edit was made.

## 9. Blocked cells and required comparisons with no measurement

Everything in this section has no measurement. None of it is a reporting
omission: each item needs a guest operation that has not been performed, and the
failed gate or blocking condition is named. A blocked cell stays unmeasured —
the #44 completion rule does not accept a limitation statement in its place — so
these rows are recorded here rather than folded into section 11. The environment
values quoted below are #46's, not new measurements. "C's/D's Spotlight sidecar
exists" means the artefact those measured runs wrote — `write_candidates` in
`src/benchmark/run.rs` writes a `candidates-<system>-<tag>.json` for every run —
not a new claim.

| Missing item | Where it belongs | Failed gate / exact blocking condition | Missing prerequisite |
|---|---|---|---|
| Jev, condition C | sections 4, 6, 8 | No Jev run of either kind is recorded for C: section 6 records that C/D were not sent to Jev and its preflight table has an A and a B column only. Whether a C dry run was ever made is not recorded here | A reviewed `--jev-dry-run --jev-include-body` preflight over C's own sidecar, an env-only credential (`KASEIFU_KEY_SOURCE=env`, no Keychain fallback), then the live run — a guest run that has not happened |
| Jev, condition D | sections 4, 6, 8 | Same, on D's own sidecar | Same, on D — a guest run that has not happened |
| `--shortlist` BM25 and TF-IDF, condition C | section 8 | C's Spotlight sidecar exists; the two shortlist runs do not | A guest run that has not happened; no API call and no gate beyond the per-condition index gate already recorded in section 3 |
| `--shortlist` BM25 and TF-IDF, condition D | section 8 | Same, on D | Same, on D — a guest run that has not happened |
| Corpus-size latency series | sections 4 (latency), 7 | Only one corpus size (528,155 documents) is measured; no second scatter or index exists for a size series | Guest capacity headroom with a non-destructive workspace: a subset scatter **plus its own Spotlight index** and a `check-index --samples 100` gate on that root. #46 records the guest at 10.73 GiB free against a derived B–D need of 13.79 GiB / 14.81 GB, so the capacity gate is not satisfied. The subset size and the subset's source directory are not defined anywhere in the repository |
| `--discovery-terms body-sanitized` against `body` and TF-IDF | section 9.1 | The variant is decided, implemented and fixture-tested (`src/benchmark/systems.rs`); no run exists | Guest Spotlight readiness for condition A plus the three runs; every other setting is already fixed in section 9.1 — a guest run that has not happened |
| Kaseifu Discovery query-term counts for A–D | section 4, "reported separately" | Not in this report | The private run JSONs of the A–D Discovery runs (`DiscoveryTermStats`, `src/benchmark/run.rs`). Whether those runs recorded the field cannot be determined from the repository, so this may instead need a guest run |
| Self-exclusion evidence for A–D (a #44 validity check: an input must not appear in its own candidate list) | section 2 | No aggregate statement in this report | An aggregate check over the private candidate sidecars, or a guest run. The code excludes the source document (`src/benchmark/systems.rs`) but no recorded result states it |

The guest-wide gates behind the first five rows include #46's historical values,
not re-measured here: condition A previously passed 100/100 by name and 100/100
by content (section 3), while B–D readiness was not established in the
2026-11-28 preflight and its capacity gate failed. The 2026-12-02 read-only check
found the currently attached VM reports Spotlight indexing disabled on both the
Data volume and the `TartTrecDiscovery` image; the full `verify-scatter` at the
manifest's recorded mount path did not finish, so neither the historical
readiness nor current scatter integrity is accepted as verified for this
session. Read these facts with section 3.1, which leaves the 2026-11-30 volume
expansion unresolved: if reading (b) there is the true one, the B–D values still
need re-measurement before any new C/D row is added to them.

### 9.1 `--discovery-terms body-sanitized` (issue #51)

#51 fixed the rule for benchmark-only body-derived Discovery terms — markup
removed and replaced by a space, NFKC then lowercase, Unicode-aware tokens,
English stopwords dropped before the cap, raw-frequency selection with the
tie-break on term order, 20-term cap, short or empty query rather than a
fallback to file-name terms — and implemented it as a separate term source,
`--discovery-terms body-sanitized`, with synthetic-text fixtures
(`src/benchmark/systems.rs`, `src/benchmark/cli.rs`; decided in
[20261201b](20261201b-discovery-body-term-normalization.md) sections 3 and 6).
`--discovery-terms body` (#47's V1) and the product default are unchanged.

It has **no** measurement: no Hit@1, no Candidate Hit@K, no coverage figure
exists for it in this repository, and the same guest prerequisite that blocks the
other rows above blocks its comparison. The comparison settings are already
fixed and must not be changed when the run happens
([20261201b](20261201b-discovery-body-term-normalization.md) section 7.2):

| Setting | Value |
|---|---|
| Venue, condition | `spotlight-test` guest only; condition A (`--strategy flat --filename docno`) |
| Inputs | the frozen 100-input manifest's first 50 entries, no randomness — the same subset #47's first controlled run used; denominator 50 |
| seed, candidate cap | 42, `--candidate-k 100` |
| Arms | `--discovery-terms body`, `--discovery-terms body-sanitized`, `--system tfidf`; everything else identical |
| Metrics | Hit@1, Candidate Hit@5/10/20/100, coverage, zero-candidate inputs, terms per input, query latency p50/p95 — each with its denominator |
| qrels | read only after the candidate list for an input is frozen; never for term selection or tuning |
| Output | a new private run root; existing results are not overwritten; aggregates only |
| Product default | unchanged (file name and metadata terms) |

The only body-term measurements in the repository are #47's V1 numbers on the
50-input subset — Hit@1 .20, Candidate Hit@100 .56, coverage .74, 13
zero-candidate inputs (`20261128d` section 12). They are a `body` result, not a
`body-sanitized` result, and are not reused as one.

## 10. Next step: the guest commands for the blocked items (not yet run)

**No command in this section has been run.** They are the sequence for the
`spotlight-test` guest, in order, with the placeholders of section 12 (`$B`,
`$W`, `<tag>`). Three rules govern every step:

- **The gate comes first.** `check-index --samples 100` plus both scoped `mdfind`
  counts on that condition must pass before any index-dependent run; a 5-sample
  pass is a latency probe, not readiness (section 4,
  `documents/benchmark-environment.md` section 4).
- **Read the run's own record.** Every run JSON carries
  `reproducibility.manifest.sha256`, the binary hash and its start/stop time
  (`src/benchmark/run.rs`), so the input set and build of a row can be checked
  afterwards instead of assumed.
- **Order across items:** gates, then the runs that need no API (shortlist, body
  terms), then the latency series, then Jev last — it costs money and must not
  overlap a measurement run (`20261128d` section 7).

### 10.1 Gates

```bash
for C in C D; do
  $B --workspace $W/cond-$C verify-scatter --format json
  $B --workspace $W/cond-$C check-index --samples 100 --timeout-ms 30000 --format json
  mdfind -onlyin $W/cond-$C/workspace/scattered 'kMDItemFSName == "*.txt"' | wc -l
  mdfind -onlyin $W/cond-$C/workspace/scattered 'kMDItemTextContent == "*"' | wc -l
done
```

Expected on this corpus: `ready: true` with 100/100 by name and by content,
528,155 / 528,155 names and 528,008 / 528,155 bodies
(`documents/benchmark-environment.md` section 4). If the counts are not those,
stop: do not re-scatter, do not rebuild the index, record the failed gate.

### 10.2 `--shortlist` on C and D (no API)

```bash
for C in C D; do
  for S in bm25 tfidf; do
    $B --workspace $W/cond-$C run --system $S --seed 42 --candidate-k 100 \
      --shortlist $W/cond-$C/runs/candidates-spotlight-<tag>.json
  done
done
```

`<tag>` is that condition's own Spotlight sidecar tag, the same one a Jev run on
that condition would take. Report the four rows beside section 8's A/B rows and
state the denominator (100 evaluated; 71 with a non-empty list on A and B — the
C/D figure comes from the run, not from this document).

### 10.3 `body-sanitized` on the 50-input subset (no API)

`run` reads the **newest** `d2d-*.json` in `<workspace>/manifests/`
(`newest_manifest`, `src/benchmark/qrels.rs`), so the subset manifest must be the
newest file there and no other manifest may be newer. The file name that #47's
run used is **not recorded in the repository**, so establish the input set first
and confirm, per run, which manifest a row actually used:

```bash
ls -t $W/cond-A/manifests          # newest first; the head is what a run takes
python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["manifest_sha256"])' \
  <subset-manifest>

for T in body body-sanitized; do
  $B --workspace $W/cond-A run --system kaseifu --seed 42 --candidate-k 100 \
    --discovery-terms $T
done
$B --workspace $W/cond-A run --system tfidf --seed 42 --candidate-k 100
```

`--discovery-terms` is refused for any system other than `kaseifu`
(`validate_discovery_terms`, `src/benchmark/cli.rs`), which is why the TF-IDF arm
carries no such flag. If no 50-input manifest exists any more, the only in-tool
way to build one is `$B --workspace $W/cond-A prepare --seed 42 --max-inputs 50`,
which writes `manifests/d2d-seed42-50.json` — **rewriting that path if it is
already there** — and selects its inputs by keyed-hash rank (`select_inputs`,
`src/benchmark/qrels.rs`): a different set from "the first 50 entries of the
100-input manifest" that #47 recorded. Record which set was used; the two must
not be treated as the same inputs.

### 10.4 Latency series (two owner decisions first)

Two inputs are missing and are not invented here: the subset size `N`, and the
directory holding that subset's documents — `scatter` copies a whole source
directory and has no per-document limit. Defining them and creating that
directory is an owner-authorized data operation on the guest, and the scatter
plus its index must fit under #46's capacity gate. With those fixed:

```bash
$B --workspace $W/lat-sub scatter --source <subset-source-dir> \
  --strategy flat --filename docno --seed 42
$B --workspace $W/lat-sub verify-scatter --format json
$B --workspace $W/lat-sub check-index --samples 100 --timeout-ms 30000 --format json
mdfind -onlyin $W/lat-sub/workspace/scattered 'kMDItemFSName == "*.txt"' | wc -l
for S in random bm25 tfidf spotlight kaseifu; do
  $B --workspace $W/lat-sub run --system $S --seed 42 --candidate-k 100
done
```

Copy the frozen 100-input manifest into `$W/lat-sub/manifests/` and check the
hash each run records; report the evaluated and skipped counts, because an input
whose document is absent from the subset is skipped and must not silently leave
the denominator. Report index build time separately from query latency
(`20261128c` section 4), and keep the existing one-size point (section 7) as the
full-size arm.

### 10.5 Jev on C and D (dry run, review, then live)

```bash
# the key stays in the session environment: export it, never echo it, never
# write it into the guest or a file (section 6)
export KASEIFU_KEY_SOURCE=env

for C in C D; do
  $B --workspace $W/cond-$C run --system jev --seed 42 --candidate-k 100 \
    --jev-candidates $W/cond-$C/runs/candidates-spotlight-<tag>.json \
    --jev-dry-run --jev-include-body
done
# review both payloads-manifest.json files before the next block: model, payload
# mode, D2D manifest hash, sidecar hash and every payload size/sha256. No API
# call has happened yet.
for C in C D; do
  $B --workspace $W/cond-$C run --system jev --seed 42 --candidate-k 100 \
    --jev-candidates $W/cond-$C/runs/candidates-spotlight-<tag>.json \
    --jev-preflight $W/cond-$C/runs/jev-payloads-<tag>/payloads-manifest.json \
    --jev-include-body --jev-live
done
```

The live run verifies the preflight (model, payload mode, D2D manifest,
candidate sidecar, every payload hash) **before** it resolves any credential and
refuses on any mismatch (`run --help`, `src/benchmark/cli.rs`). One condition at
a time, serially, one attempt per input, no retries; stop on the first fatal
API, configuration or invalid-response error, or after three consecutive
transport failures; record payload bytes, reported tokens and reported cost, and
never log body text (section 6). C/D are new spend: unlike the A/B runs, no
upper-bound projection for them exists in this repository.

## 11. Limitations

1. **Jev and the shortlist comparison on C/D are missing.** Both were measured
   on A and B only; no claim is made about opaque names for either. These are
   blocked cells with a named missing prerequisite, not accepted omissions:
   section 9.
2. **B–D were scattered from A's scatter, not the corpus image.** The scatter
   copies document bytes, and each resulting tree SHA-256 matches the stored
   host manifest (B `871a66a2…`, C `fe9cb2f7…`, D `05863b36…`), so this is a
   provenance note, not an assumption about the data. The volume expansion that
   made room for those scatters is the unresolved item in section 3.1.
3. **The host index loss is unexplained.** The whole Data-volume index vanished
   while mdworkers were running; no reset command was issued. The condition-A
   Spotlight run at 07:24Z is invalid and must not be used.
4. **Pilot size.** 100 inputs, seed 42; not full-population performance.
5. **Ground truth.** Qrels-derived D2D proxy; unjudged is not negative.
6. **Different information sources.** The tables compare pipelines, not
   algorithms with equal inputs.
7. **Spotlight caveats.** No numeric score, order varies by about ±0.01–0.02;
   the A/C versus B/D 0.01 difference is not treated as a layout effect.
8. **Candidate sets are not equal.** BM25/TF-IDF cover all 528,154 documents,
   Spotlight caps at its hit window, Jev and the shortlist offer at most 20.
9. **147 documents have no body attribute** in every index; content probes
   report them as "no token" rather than as a miss.
10. **Shortlist latency is not a 20-document cost.** The run still builds the
    full BM25/TF-IDF index and traverses the existing postings with a 20-entry
    keep map. Quality metrics are unaffected; the 512–749 ms per-input latency
    is an implementation property, not a lower bound.
11. **Latency is environment-specific** (4-vCPU guest) and was measured at one
    corpus size only.
12. **Run artefacts are owner-only, independent of the umask.** `runs/` is
    `0700` and every file that names documents — run JSON, per-input CSV,
    candidate sidecar, Jev payload and payload manifest — is `0600`:
    `write_private_file`, `create_private_file`, `ensure_private_dir` and
    `write_json` in `src/benchmark/mod.rs` set the mode explicitly, and a file an
    earlier version wrote as `0644` is closed before its content is replaced.
    This is pinned by the unit test `run_artifacts_are_owner_only`
    (`src/benchmark/mod.rs`) and by `tests/v134_bench_artifact_modes_test.rs`,
    which spawns the real binary under `umask 000` and reads the modes it leaves
    behind. **This corrects the 2026-11-30 note that said the sidecars kept the
    tool's `0644` mode and cited issue #36 as open.** #36's record on GitHub is
    still open, but the change it asks for is in the tree and measured; neither
    the mode nor the tracker may be cited as a live defect any more. That test
    did not exist when the section 2 test count was recorded, so the count stays
    a figure for that run, not a current total.

## 12. Reproduction

Paths are placeholders: `$REPO` is the checkout, `$B` the release binary, `$W`
the benchmark workspace on the host, `$GUEST_WORKSPACE` the dedicated APFS
workspace inside the test VM. The final binary in this report is
`250b566e6de07851a512e33a8f75b01779d7523bc2d632909ebfc809faf3222a`.

```bash
REPO=/path/to/checkout
B=$REPO/target/release/kaseifu-bench
W=/path/to/host-benchmark-workspace
GUEST_WORKSPACE=/Volumes/<guest-volume>

# build, help, tests
cargo build --release --bin kaseifu-bench
$B --version && $B --help && $B run --help
cargo test --test v090_trec_benchmark_test \
  --test v016_trec_g4_g6_evaluation_test \
  --test v016_trec_jev_file_choice_test \
  --test v016_trec_scatter_filename_test
python3 -m unittest discover -s tools/trec/tests -p 'test_*.py'

# dataset and scatter gates
$B validate --workspace $W --format json
for C in A B C D; do
  $B --workspace $W/cond-$C verify-scatter --format json
  $B --workspace $W/cond-$C check-index --samples 100 --timeout-ms 30000 --format json
  mdfind -onlyin $W/cond-$C/workspace/scattered 'kMDItemFSName == "*.txt"' | wc -l
  mdfind -onlyin $W/cond-$C/workspace/scattered 'kMDItemTextContent == "*"' | wc -l
done

# condition B–D scatters from A's byte-identical scatter
$B --workspace $W/cond-B scatter --source $W/cond-A/workspace/scattered \
  --strategy uniform --directories 100 --filename docno --seed 42
$B --workspace $W/cond-C scatter --source $W/cond-A/workspace/scattered \
  --strategy flat --directories 1 --filename opaque --seed 42
$B --workspace $W/cond-D scatter --source $W/cond-A/workspace/scattered \
  --strategy uniform --directories 100 --filename opaque --seed 42

# five retrieval systems per condition (body-only systems need no index)
for C in A B C D; do
  for S in random bm25 tfidf spotlight kaseifu; do
    $B --workspace $W/cond-$C run --system $S --seed 42 --candidate-k 100
  done
done

# same-candidate comparison (A and B)
for S in bm25 tfidf; do
  $B --workspace $W/cond-A run --system $S --seed 42 --candidate-k 100 \
    --shortlist $W/cond-A/runs/candidates-spotlight-<tag>.json
  $B --workspace $W/cond-B run --system $S --seed 42 --candidate-k 100 \
    --shortlist $W/cond-B/runs/candidates-spotlight-<tag>.json
done

# Jev: offline preflight, review, then the live run from the checkout holding .env
KASEIFU_KEY_SOURCE=env $B --workspace $W/cond-A run --system jev \
  --seed 42 --candidate-k 100 \
  --jev-candidates $W/cond-A/runs/candidates-spotlight-<tag>.json \
  --jev-dry-run --jev-include-body
KASEIFU_KEY_SOURCE=env $B --workspace $W/cond-A run --system jev \
  --seed 42 --candidate-k 100 \
  --jev-candidates $W/cond-A/runs/candidates-spotlight-<tag>.json \
  --jev-preflight $W/cond-A/runs/jev-payloads-<tag>/payloads-manifest.json \
  --jev-include-body --jev-live
```

## 13. Privacy and artefacts

- The corpus, qrels rows, per-document predictions, candidate sidecars,
  Jev payloads and payload manifests stay in the private benchmark workspace
  and on the private guest volume; none of them is in this repository.
- The 2026-11-30 artefacts are the private host directory
  `results/current-code-20261130/` (A/B/C/D run JSONs, candidate sidecars, Jev
  reports, aggregate-only analysis) and the new timestamped `runs/` entries on
  the guest. The new Jev payload directories are 0700 with 0600 files.
- This document contains only aggregates, counts, timings, byte sizes and
  hashes that identify the public datasets and the build.
- The previous chart (`assets/trec-pilot-hit1.svg`) is unchanged; the two charts
  added here are `assets/trec-pilot-candidate-hitk.svg` and
  `assets/trec-pilot-latency.svg`. They cover condition A only; the B–D
  compact table is textual and does not imply a second chart.
