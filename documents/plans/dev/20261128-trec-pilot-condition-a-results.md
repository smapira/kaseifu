# TREC Robust04 D2D pilot: conditions A–D results (aggregate)

- Date: 2026-11-28; conditions B–D, the same-candidate comparison and the
  second Jev live run were added 2026-11-30.
- Status: all four conditions are measured for random, BM25, TF-IDF, Spotlight
  and Kaseifu Discovery. Conditions A and B are also measured for Jev and for
  the same-candidate comparison. The 2026-12-02 guest measurements in section
  14 add the 100-sample and full-coverage gates for A–D, the #51 50-input
  comparison and its 100-input/B–D extension, the #47 100-input ablation and
  acceptance/next-target assessment, the C/D same-candidate rows, a
  current-build Jev A–D matrix and an index-size latency series. Section 14 is
  the current measurement record; sections 4–8 keep their earlier values.
- Corrected 2026-12-02: the artefact-mode statement is corrected (the `0644`
  mode and open issue #36 it cited are fixed and measured, section 11 item 12),
  every cell and required comparison without a measurement is listed as blocked
  with its failed gate and missing prerequisite (section 9), and the 2026-11-30
  guest volume expansion carries an unresolved provenance question
  (section 3.1). No measured value was changed or reinterpreted. The later
  2026-12-02 measurements in section 14 fill several of the section 9 cells;
  the blocked table is retained as the earlier state and its rows are marked
  where section 14 supersedes them.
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
| Binary (2026-12-02 gates and runs) | SHA-256 `b472369fbd0401d40ddd041acd6765bf85d3f878afe498a5e3b159d376397b3e`, source commit `a674f2e` |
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
- **2026-12-02 re-gate with the current build:** `check-index --samples 100`
  passed on A, B, C and D (`ready=true`, 528,155 documents, 100/100 name and
  100/100 content probes, 0 reasons), and the scoped counts again returned
  528,155/528,155 names and 528,008/528,155 bodies for each condition. Full
  `verify-scatter` re-checked 528,155 files per condition with every mismatch
  list empty. Section 14.2 records the values and the direct `mdutil` status.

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

### 3.1 Provenance question: the 2026-11-30 guest volume expansion (resolved by the owner's statement)

The "2026-11-30 guest rebuild" paragraph above is inconsistent with #46. **The
owner resolved it on 2026-12-02: the volume expansion was authorized in advance**,
so the operation was authorized outside #46 and that issue's "creating this issue
does not authorize any of the above" sentence is out of date for that one action.
Reading (a) below therefore applies: the B–D provenance is not in question and the
recorded values stand as guest measurements. No repository artifact could supply
this; it is the owner's statement, recorded here with its date, and the rest of
this section is kept as the record of how far the repository alone could get.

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
- **State (resolved 2026-12-02).** The owner confirmed reading (a): the operation
  was authorized outside #46, so #46's scope statement is out of date for that one
  action. Reading (b) - that the B–D values have no provenance - is therefore not
  the case. Before that statement the section recorded both readings as open,
  because the repository alone could not choose between them.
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
  `.metadata_never_index` marker, and `mdutil` reported indexing disabled. That
  index volume has 12.7 GB virtual capacity, 3.4 GB in use, and 8.6 GiB free
  when mounted. Each scatter manifest lists 528,155 files, and a metadata-only
  sample at five evenly spaced positions per condition found all 5 paths present
  with matching sizes. The manifests record roots under the `TartTrecDiscovery`
  mount point. Attaching the data image at another path made `verify-scatter`
  report all 528,155 files missing; that was a mount-path mismatch, not evidence
  of data loss.

  After the owner authorized indexing, `mdutil -i on /Volumes/TartTrecDiscovery`
  succeeded as the guest admin user without `sudo` or `-E`; direct `mdutil -s`
  reported the Discovery volume enabled. The first 5-sample `check-index` passed
  for A, B, C and D: each report had `ready: true`, 5/5 filename hits, 5/5
  content hits, zero reasons and 528,155 documents. That was a sampled probe;
  the 2026-12-02 current-build follow-up then passed `check-index --samples 100`
  on all four conditions (100/100 name, 100/100 content, 0 reasons) and the
  scoped 528,155/528,008 counts (section 14.2). `IndexReport.indexing_enabled`
  reads
  `/` and `/System/Volumes/Data`, preferring `/`; `/` is enabled while Data and
  `TartTrecIndex` remain disabled. Use direct `mdutil -s` for Discovery and the
  scoped `mdfind` probes when interpreting readiness. Data volume free space
  remained about 11 GiB at `df`'s display precision before and after enabling.
  No disk resize, corpus move/deletion, or index erase/reset occurred.

  Full `verify-scatter` completed for A, B, C and D: each checked 528,155 files
  with zero missing files, size/digest/mtime/filename mismatches or extras. The
  images are detached after checks. The guest binary is version 0.16.0, but
  its source commit/hash has not been matched to the current worktree. No
  evaluation run or Jev request was made. SSH worked; no Tart Guest Agent
  installation/configuration was needed.
  The reason indexing was originally disabled remains unknown: the checked
  marker, shell history and unified log did not identify the state change.
  Authorization for the historical volume expansion is also unresolved.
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

Jev and the `--shortlist` comparison originally had no C/D data. They were
measured on 2026-12-02 with the current build and are recorded in sections 14.5
and 14.6: C/D shortlist Hit@1 is BM25 0.23/0.24 and TF-IDF 0.18/0.19; Jev
evaluated 71 inputs per condition (29 had no candidate set) and chose `NONE` on
all 71 for both C and D. The compact table above keeps the earlier five-system
values; the current Jev row is in section 14.7.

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
with BM25 at 1,557 ms mean, TF-IDF at 87.7 ms and random at 2.8 ms. **This table
is one corpus size (528,155 documents).** The 2026-12-02 index-size series in
section 14.8 adds a 66,019-document arm for BM25 and TF-IDF on the same corpus;
a separate scattered corpus with its own Spotlight index was not measured.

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
| C | flat | deterministic opaque `.txt` | measured: five retrieval systems; Jev and `--shortlist` added 2026-12-02 |
| D | 100 seeded directories | deterministic opaque `.txt` | measured: five retrieval systems; Jev and `--shortlist` added 2026-12-02 |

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

**Measured 2026-12-02 (section 14.5/14.6):** Jev and the `--shortlist`
comparison now have C and D rows. BM25 shortlist Hit@1 is 0.23 (C) and 0.24
(D); TF-IDF shortlist is 0.18 and 0.19. Jev evaluated 71 inputs per condition
(29 had no candidate set) and chose `NONE` for all 71 on both C and D, so its
reranked coverage is 0.00. The A/B rows above are unchanged and remain the
prior measurements. No claim is made that opaque names cause the Jev result;
this is one candidate set and one subset of the corpus.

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
did match in both conditions.

**2026-12-02 addendum.** C and D were sent to Jev for the first time, and the
A/B live runs were repeated with the current build so all four conditions share
the current denominator convention. The current live path evaluates only the
71 inputs that have a Spotlight candidate set; the other 29 are reported as
inputs without candidates and are not evaluated rows. C/D chose `NONE` on all
71 inputs; A/B chose `NONE` on 65/63. Across the four current runs: **284
requests, 752,383 reported input tokens, $0.031600086 reported against a
$0.105249522 upper-bound projection, 0 failures, 0 requests without a body**.
The C/D values and the current A/B values are in section 14.6; they are not
mixed with the 100-denominator values in the table above. Credentials were
resolved from the environment only (`KASEIFU_KEY_SOURCE=env`) and travelled
through SSH stdin; they were never printed, stored on the guest, or written to
a file.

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
of this implementation, not a lower bound. The 2026-12-02 runs add wall time and
max RSS for the #51 arms, the #47 100-input arms, the C/D shortlist rows and the
index-size series in sections 14.3–14.8; those values are separate measurements,
not additions to the table above.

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

## 9. Blocked and formerly blocked cells: current status

This section records the blocked state at the time of the 2026-11-28/30 report.
Several rows were filled by the 2026-12-02 guest measurements in section 14;
each row states its current status so the older "no measurement" text is not
read as the present state. A blocked cell stays unmeasured unless a completed
run is recorded; a limitation statement is not accepted in its place.

| Missing item | Where it belongs | Failed gate / exact blocking condition | Missing prerequisite |
|---|---|---|---|
| Jev, condition C | sections 4, 6, 8 | **Measured 2026-12-02.** Reviewed body-inclusive preflight (71 requests), live run 71/71 `NONE`, 71 evaluated, 29 inputs without candidates, 0 failures; coverage 0.00 | — (section 14.6) |
| Jev, condition D | sections 4, 6, 8 | **Measured 2026-12-02.** Same preflight/live protocol, 71/71 `NONE`, 71 evaluated, 29 inputs without candidates, 0 failures; coverage 0.00 | — (section 14.6) |
| `--shortlist` BM25 and TF-IDF, condition C | section 8 | **Measured 2026-12-02.** BM25 Hit@1 0.23, TF-IDF 0.18, 71 inputs with a list, ceiling 0.40 | — (section 14.5) |
| `--shortlist` BM25 and TF-IDF, condition D | section 8 | **Measured 2026-12-02.** BM25 Hit@1 0.24, TF-IDF 0.19, 71 inputs with a list, ceiling 0.39 | — (section 14.5) |
| Corpus-size latency series | sections 4 (latency), 7 | **Partially measured 2026-12-02.** An index-size series (66,019 versus 528,155 indexed documents) measures query latency and derived index-build time on the same corpus; a second scattered corpus with its own Spotlight index is still not measured | For the separate-scatter series: a defined subset size/source directory, a new scatter plus its own Spotlight index, and capacity/authorization for that data operation (section 14.10) |
| `--discovery-terms body-sanitized` against `body` and TF-IDF | section 9.1 | **Measured 2026-12-02.** 50 inputs, condition A: Hit@1 0.22, coverage 0.34, 33 zero-candidate inputs; `body` 0.20/0.74/13 and TF-IDF 0.52/1.00/0 | — (section 14.3) |
| Kaseifu Discovery query-term counts for A–D | section 4, "reported separately" | Not in this report | The private run JSONs of the A–D Discovery runs (`DiscoveryTermStats`, `src/benchmark/run.rs`). Whether those runs recorded the field cannot be determined from the repository, so this may instead need a guest run |
| Self-exclusion evidence for A–D (a #44 validity check: an input must not appear in its own candidate list) | section 2 | **Measured 2026-12-02.** All 53 stored candidate sidecars checked (A, B, C, D and the new C/D shortlist runs) had zero inputs whose source id appeared in its own candidate list | — (aggregate check; no run needed) |

The guest-wide readiness question in the earlier version of this paragraph was
resolved by the 2026-12-02 follow-up: direct `mdutil -s` reported the Discovery
volume enabled; `check-index --samples 100` passed on A–D (100/100 by name and
content, 0 reasons); the scoped counts returned 528,155/528,155 names and
528,008/528,155 bodies; and full `verify-scatter` passed on all four conditions
with zero mismatches. The measured rows above ran on that gated state. The
separate-corpus size series and the #23 calibration remain blocked (section
14.10). The 2026-11-30 provenance question in section 3.1 is still unresolved;
the 2026-12-02 values were taken on the current scatter trees after
`verify-scatter`, so they do not depend on the historical volume-expansion
provenance.

### 9.1 `--discovery-terms body-sanitized` (issue #51)

#51 fixed the rule for benchmark-only body-derived Discovery terms — markup
removed and replaced by a space, NFKC then lowercase, Unicode-aware tokens,
English stopwords dropped before the cap, raw-frequency selection with the
tie-break on term order, 20-term cap, short or empty query rather than a
fallback to file-name terms — and implemented it as a separate term source,
`--discovery-terms body-sanitized`, with synthetic-text fixtures
(`src/benchmark/systems.rs`, `src/benchmark/cli.rs`; decided in
[20261201b](20261201b-discovery-body-term-normalization.md) sections 3 and 6).
`--discovery-terms body` (#47's V1) and the product default were unchanged at the
time. **2026-12-02, by owner instruction:** that body rule is now the product
standard, with the file name and metadata terms as the fallback
([20261201b](20261201b-discovery-body-term-normalization.md) section 0), so
`--discovery-terms metadata` names the rule the product used before that date and
`body-sanitized` runs the product rule without its fallback. The measurements
below are the two flags measured separately, not the current default.

**Measured 2026-12-02** on the fixed protocol below, in the `spotlight-test`
guest, with the current build: `body` Hit@1 0.20 / coverage 0.74 / 13
zero-candidate inputs; `body-sanitized` 0.22 / 0.34 / 33; TF-IDF 0.52 / 1.00 /
0. Candidate Hit@100 was 0.56, 0.28 and 0.88 respectively. The full table,
latency and per-input contingency are in section 14.3. The comparison settings
below are the ones that were executed and are unchanged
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

The earlier body-term measurement in this repository was #47's V1 result on the
same 50-input subset — Hit@1 .20, Candidate Hit@100 .56, coverage .74, 13
zero-candidate inputs (`20261128d` section 12). The current build reproduces
those body values exactly, which anchors the `body` arm; the `body-sanitized`
values are new and are not substituted for the body result. This is one subset
and one condition, not a general claim about either rule.

## 10. Guest commands and the 2026-12-02 follow-up

**Historical note (2026-12-02):** this section was written before the follow-up
measurements. The gates, C/D shortlist, #51 and index-size commands were run on
2026-12-02 and are recorded with their results in section 14; the commands and
placeholders here remain the protocol, not a claim that nothing has run. The
separate-corpus latency series and a new Spotlight index build are still
unmeasured. Three rules govern every step:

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
never log body text (section 6). C/D were new spend; the 2026-12-02 dry runs
projected $0.026238 each and the live runs reported $0.007848708 (C) and
$0.007849548 (D); section 14.6 records the payload counts and aggregate usage.

## 11. Limitations

1. **Jev and the shortlist comparison on C/D were missing in the earlier
   report.** They were measured on 2026-12-02 with the current build (section
   14.5/14.6); the C/D Jev result is 71/71 `NONE` and the shortlist Hit@1 is
   BM25 0.23/0.24 and TF-IDF 0.18/0.19. No claim is made that this is a general
   opaque-name effect.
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
11. **Latency is environment-specific** (4-vCPU guest). A same-corpus
    index-size series (66,019 versus 528,155 indexed documents) was measured on
    2026-12-02 (section 14.8); a second scattered corpus with its own Spotlight
    index was not, so corpus-size latency in that stricter sense remains
    unmeasured.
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
- The 2026-12-02 artefacts are under the private guest measurement root
  `measure-20261202/` (`gates/`, `issue47/`, `issue51/`, `shortlist-C/`,
  `shortlist-D/`, `jev-A/`, `jev-B/`, `lat-index-66k/`, `lat-index-full/`).
  Run directories are `0700` and the files that name documents are `0600`;
  Jev payloads and payload manifests stay there and are not in Git. The new
  Jev live calls used the environment-only credential path and no key was
  written to the guest or the repository.
- The previous chart (`assets/trec-pilot-hit1.svg`) is unchanged; the two charts
  added here are `assets/trec-pilot-candidate-hitk.svg` and
  `assets/trec-pilot-latency.svg`. They cover condition A only; the B–D
  compact table is textual and does not imply a second chart.

## 14. 2026-12-02 guest measurements (current build)

This section records the measurements made on 2026-12-02 in the existing
`spotlight-test` guest. It does not replace the earlier values in sections 4–8;
it fills the cells those sections left blocked and adds the current-build
repeats. Every number below is an aggregate from a completed run; no document
identifier, body, candidate list, payload or credential is reproduced here.

### 14.1 Build identity and denominators

| Item | Value |
|---|---|
| Source | commit `a674f2e8b7fad0ce4377f3eb58874dbc351953b8` (`agent/issue-batch-2026-12-02`), clean at build time; documentation edited afterwards only |
| Binary | `kaseifu-bench` 0.16.0, SHA-256 `b472369fbd0401d40ddd041acd6765bf85d3f878afe498a5e3b159d376397b3e`, built with rustc/cargo 1.99.1 |
| Guest | macOS 26.6.2 (25G83), arm64, 4 vCPU, 8 GiB |
| D2D manifest, 100 inputs | file SHA-256 `395c0966…`, internal hash `802e5031…`, 100 entries, seed 42 |
| D2D manifest, first-50 subset | internal hash `4a2144c9…`, exactly the first 50 entries of the 100-input manifest in manifest order, no random selection |
| Candidate depth | `K = 100`; Jev offers at most 20 candidates per input |

The guest already held a different `kaseifu-bench` 0.16.0 binary (`8876efd3…`).
Its `run --help` exposes `--discovery-terms tfidf-body`, a value no ref in this
checkout contains (`git log --all -S'tfidf-body' -- src/` is empty), and its run
reports have empty `kaseifu_commit` fields. Its source state therefore cannot be
matched to this checkout. It was left untouched and was **not** used for any
measurement below. The current build was installed beside it as a distinct file
and identified by its SHA-256. The guest has no source checkout, so the run
reports' `kaseifu_commit` field is empty for every guest run; the binary hash and
the source commit above are the identity record.

### 14.2 Capacity and readiness gates

Capacity was checked before the runs and again afterwards. The guest's Data
volume and the Discovery image each reported **11 GiB available**. The
established 3 GiB headroom was therefore satisfied. No VM resize,
reconfiguration, data move/deletion, index reset/erase or cleanup was performed.
No benchmark process was running when the gates started.

| Gate | A | B | C | D |
|---|---:|---:|---:|---:|
| `check-index --samples 100` ready | true | true | true | true |
| Documents reported | 528,155 | 528,155 | 528,155 | 528,155 |
| Name probes found | 100/100 | 100/100 | 100/100 | 100/100 |
| Content probes found | 100/100 | 100/100 | 100/100 | 100/100 |
| Reasons | 0 | 0 | 0 | 0 |
| Scoped name coverage | 528,155/528,155 | 528,155/528,155 | 528,155/528,155 | 528,155/528,155 |
| Scoped body coverage | 528,008/528,155 | 528,008/528,155 | 528,008/528,155 | 528,008/528,155 |
| `verify-scatter` checked | 528,155 | 528,155 | 528,155 | 528,155 |
| Missing / size / digest / mtime / filename / extra | 0 each | 0 each | 0 each | 0 each |

Direct `mdutil -s` reported the Discovery volume **enabled** and
`/System/Volumes/Data` **disabled**. `/` is enabled, so the gate report's
`indexing_enabled=true` is not by itself evidence about the corpus volume; the
direct status and the scoped counts above are. The separate `TartTrecIndex`
volume was not attached in this session. `validate` passed: qrels 6,543,541 B,
SHA-256 `f8f2c972…`, 249 topics (672 absent), 17,412 positive judgments, 15,940
positive documents.

The 100-sample gate is a sampled readiness check; the 528,155/528,008 scoped
counts are the completeness evidence. This is the full gate the earlier
five-sample check did not satisfy. Each `run` also records its own 5-sample gate
in `reproducibility.spotlight`; that is a latency/stability probe, not a second
completeness proof, so the 100-sample gate and scoped counts above are the
readiness evidence for every run in this section.

The volume was detached after the first set and reattached for the second set.
After reattachment, the same 100-sample gate was rerun at 14:58–15:14Z: A, B, C
and D were again `ready=true` with 528,155 documents, 100/100 name, 100/100
content and 0 reasons; Data/Discovery free space was 10 GiB. The second-set runs
started only after that gate.

### 14.3 Issue #51: `body` versus `body-sanitized` versus TF-IDF

The comparison used condition A (flat, `DOCNO.txt` names), the full 528,155-file
corpus and Spotlight index, the first-50 manifest subset, seed 42 and `K = 100`.
All three arms ran serially with the same manifest, index and ranking; only the
system/term source changed. `run` recorded `skipped_missing_input=0` and the same
corpus tree hash `37d8175d…`; both Discovery arms also recorded the same
`search_scope` (condition A's scattered root) and a ready internal 5-sample
gate. TF-IDF does not require the Spotlight gate.

| Arm | Hit@1 | CandHit@5 | @10 | @20 | @50 | @100 | Coverage | Zero candidates | Terms mean / median / p95 | Latency mean / p50 / p95 ms | Wall s | Max RSS |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| `--discovery-terms body` | 0.20 | 0.32 | 0.40 | 0.46 | 0.54 | 0.56 | 0.74 | 13 | 19.98 / 20 / 20 | 679.36 / 337 / 1,664 | 99.23 | 453,935,104 B |
| `--discovery-terms body-sanitized` | 0.22 | 0.28 | 0.28 | 0.28 | 0.28 | 0.28 | 0.34 | 33 | 19.86 / 20 / 20 | 209.70 / 204 / 254 | 73.11 | 450,052,096 B |
| `--system tfidf` | 0.52 | 0.68 | 0.74 | 0.76 | 0.88 | 0.88 | 1.00 | 0 | not applicable | 88.60 / 86 / 112 | 323.78 | 2,653,650,944 B |

Denominator: 50 evaluated inputs, 0 skipped, 0 errors and 0 timeouts in every
arm. `body` reports `inputs_with_empty_terms=0`; `body-sanitized` also reports
0 empty queries. The TF-IDF run indexed 528,155 documents.

Per-input comparison (same 50 input ids):

| Pair | Both hit | First only | Second only | Neither |
|---|---:|---:|---:|---:|
| `body` / `body-sanitized` | 5 | 5 | 6 | 34 |
| `body` / TF-IDF | 8 | 2 | 18 | 22 |
| `body-sanitized` / TF-IDF | 9 | 2 | 17 | 22 |

Coverage was not independent: `body` returned a candidate on 37 inputs,
`body-sanitized` on 17, and every one of the 17 was also covered by `body`
(17 both, 20 `body` only, 0 `body-sanitized` only, 13 neither). TF-IDF covered
all 50; all 37 `body`-covered inputs were in that set (37 both, 13 TF-IDF only).

Reading: on this 50-input condition-A subset the sanitized rule produced more
top-1 hits (11 versus 10) but much lower candidate coverage (17 versus 37
inputs); its candidate set is a strict subset of the `body` coverage. TF-IDF
was strongest on every reported threshold. This is a precision/coverage
tradeoff at one subset and one corpus, not evidence that either body rule is
better in general. The body arm reproduces the previously recorded #47 V1
50-input result (Hit@1 0.20, coverage 0.74, 13 zero-candidate inputs), which
confirms the same term path was exercised.

### 14.4 Issue #47: 100-input offline ablation

The current build repeated the default path (V0) and the body-term variant (V1)
on the full 100-input manifest, condition A, seed 42, `K = 100`. The two runs
used the same corpus, index and manifest; `skipped_missing_input=0`.

| Arm | Hit@1 | CandHit@5 | @10 | @20 | @50 | @100 | Coverage | Zero candidates | Latency mean / p50 / p95 ms | Wall s | Max RSS |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| V0 default | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 | 250.78 / 207 / 378 | 89.21 | 451,674,112 B |
| V1 `--discovery-terms body` | 0.15 | 0.27 | 0.38 | 0.42 | 0.47 | 0.50 | 0.73 | 27 | 576.13 / 305 / 1,514 | 127.49 | 454,705,152 B |

Denominator: 100 evaluated inputs, 0 skipped, 0 errors, 0 timeouts. V1 reported
19.98 terms per input (median 20, p95 20, maximum 20) and 0 empty queries; the
default path records no `diagnostics.discovery_terms` block.

Per-input comparison: V1 gained a hit on 15 inputs, V0 gained none, and 85
inputs had no hit in either arm. Coverage moved from 24 to 73 inputs: 19 covered
by both, 5 by V0 only, 54 by V1 only and 22 by neither. These are the same
aggregate values as the 2026-12-01 100-input confirmation record (V1 0.15/0.73,
27 zero-candidate inputs; V0 0.00/0.24, 76), but that earlier guest binary could
not be matched to a source commit. The table above is the current-build record.

### 14.5 Issue #44: same-candidate scoring on C and D

The stored C and D Spotlight sidecars were used unchanged; their SHA-256 values
are `357662ca…` (C) and `096ab18a…` (D), both declare `system: spotlight`, 100
sidecar inputs and `candidate_k=100`. Each body scorer built its own full index
(528,155 documents) and scored only the frozen list through the shared canonical
builder. A/B rows are the earlier measured rows; C/D rows are new.

| Condition | System | Hit@1 | CandHit@5 | @10 | @20 | Coverage | Inputs with list | Hit@1 given list | Ceiling | Wall s | Max RSS |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| A | BM25 shortlist | 0.23 | 0.35 | 0.38 | 0.40 | 0.71 | 71 | 0.324 | 0.40 | 378.8 | 1.89 GB |
| A | TF-IDF shortlist | 0.17 | 0.28 | 0.36 | 0.40 | 0.71 | 71 | 0.239 | 0.40 | 371.2 | 1.89 GB |
| B | BM25 shortlist | 0.21 | 0.33 | 0.36 | 0.39 | 0.71 | 71 | 0.296 | 0.39 | 351.4 | 1.91 GB |
| B | TF-IDF shortlist | 0.17 | 0.27 | 0.34 | 0.39 | 0.71 | 71 | 0.239 | 0.39 | 368.1 | 1.91 GB |
| C | BM25 shortlist | 0.23 | 0.37 | 0.38 | 0.40 | 0.71 | 71 | 0.324 | 0.40 | 418.24 | 2.756 GB |
| C | TF-IDF shortlist | 0.18 | 0.30 | 0.39 | 0.40 | 0.71 | 71 | 0.254 | 0.40 | 346.32 | 2.711 GB |
| D | BM25 shortlist | 0.24 | 0.34 | 0.37 | 0.39 | 0.71 | 71 | 0.338 | 0.39 | 488.96 | 2.765 GB |
| D | TF-IDF shortlist | 0.19 | 0.29 | 0.36 | 0.39 | 0.71 | 71 | 0.268 | 0.39 | 341.40 | 2.719 GB |

Denominator: 100 evaluated inputs in each row; 29 inputs had no Spotlight
candidate list and are counted in the 0.71 coverage, not silently dropped. The
ceiling is the share of all 100 inputs whose frozen list contains a judged
positive; the conditional Hit@1 uses the 71 inputs with a non-empty list. The
A/B values are the previously recorded rows, not re-measured in this run; C/D
are new. C/D reproduce the same pattern: BM25 is the stronger reranker of the
frozen list, and the full-list ceiling (0.40/0.39) is not reached by either
reranker. Shortlist latency is not a 20-document cost: the run still builds the
full index and traverses the existing postings with a 20-entry keep map.

### 14.6 Issue #44: Jev A–D with the current build

The A/B live runs were repeated with the current build so that all four Jev
conditions use the same denominator convention; C/D are new. Every run used the
stored condition's Spotlight sidecar and a reviewed
`--jev-dry-run --jev-include-body` preflight (model `jev-latest`, 71 requests, 0
inputs without a body), then the live run with the same candidate sidecar and
payload hashes. The live run refused nothing; 0 transport failures and 0 invalid
responses.

| Condition | Evaluated | Inputs without candidates | Hit@1 | CandHit@5 | @10 | @20 | @100 | Coverage | Answers `NONE` | Wall s | Tokens reported | Reported spend |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| A | 71 | 29 | 0.00 | 0.0423 | 0.0563 | 0.0563 | 0.0563 | 0.0845 | 65 | 76 | 189,286 | $0.007950012 |
| B | 71 | 29 | 0.00 | 0.0563 | 0.0563 | 0.0704 | 0.0704 | 0.1127 | 63 | 75 | 189,329 | $0.007951818 |
| C | 71 | 29 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 71 | 61 | 186,874 | $0.007848708 |
| D | 71 | 29 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 71 | 61 | 186,894 | $0.007849548 |

Denominator: 71 evaluated inputs per condition; the 29 inputs with no
Spotlight candidate set are not evaluated rows and are reported separately.
This is why the A/B numbers here differ from the 100-denominator values in
section 6: the earlier runs counted all 100 inputs, while the current live path
evaluates only inputs that have a candidate set. The two conventions are not
mixed in one table. In particular, the earlier A/B 0.04/0.05 Candidate Hit
figures are not directly comparable to the 0.0423/0.0563 figures above.

Across the four current live runs: **284 requests, 752,383 reported input
tokens, $0.031600086 reported spend against a $0.105249522 upper-bound
projection, 0 failures, 0 requests without a body**. All payloads were private,
body-inclusive and contained no full paths; the preflight manifests recorded
71 payloads each with 64-character SHA-256 digests. C/D were previously unsent;
they are now measured and every answer was `NONE`, so their reranked coverage
is 0.00. This is a measured result for this candidate set, not a claim that Jev
cannot rerank opaque-name candidates.

### 14.7 A–D matrix: what is current and what is prior

Compact view: Hit@1 / Candidate Hit@20 / coverage. The five-system rows are
the earlier measured rows (sections 4–5); the Jev row is the current-build
matrix from 14.6; the shortlist row is Hit@1 for BM25/TF-IDF over the frozen
Spotlight list (A/B prior, C/D new).

| System | A | B | C | D | Source |
|---|---:|---:|---:|---:|---|
| Random | 0.00 / 0.00 / 1.00 | 0.00 / 0.00 / 1.00 | 0.00 / 0.00 / 1.00 | 0.00 / 0.00 / 1.00 | prior |
| BM25, full corpus | 0.44 / 0.81 / 1.00 | 0.44 / 0.81 / 1.00 | 0.44 / 0.81 / 1.00 | 0.44 / 0.81 / 1.00 | prior; A reproduced 2026-12-02 |
| TF-IDF, full corpus | 0.40 / 0.71 / 1.00 | 0.40 / 0.71 / 1.00 | 0.40 / 0.71 / 1.00 | 0.40 / 0.71 / 1.00 | prior; A reproduced 2026-12-02 |
| Spotlight | 0.16 / 0.40 / 0.71 | 0.15 / 0.39 / 0.71 | 0.16 / 0.40 / 0.71 | 0.15 / 0.39 / 0.71 | prior |
| Kaseifu Discovery | 0.00 / 0.00 / 0.24 | 0.00 / 0.00 / 0.24 | 0.00 / 0.00 / 0.00 | 0.00 / 0.00 / 0.00 | prior |
| Jev, current build | 0.00 / 0.0563 / 0.0845 | 0.00 / 0.0704 / 0.1127 | 0.00 / 0.00 / 0.00 | 0.00 / 0.00 / 0.00 | 2026-12-02, 71 evaluated |
| BM25 shortlist | 0.23 | 0.21 | 0.23 | 0.24 | A/B prior, C/D new |
| TF-IDF shortlist | 0.17 | 0.17 | 0.18 | 0.19 | A/B prior, C/D new |

The prior rows are not re-measured except where the source column says so. The
2026-12-02 full-corpus A BM25 and TF-IDF runs reproduce the prior Hit@1 values
(0.44 and 0.40), which is a same-build regression check on those two cells.

### 14.8 Issue #44: index-size latency and index-build time

A second corpus directory and its own Spotlight index were not created. Instead
the existing tool's `--bm25-max-docs` index-size guard was used on the same
condition-A corpus: 66,019 documents (one eighth, the first N in scatter
manifest order) and the full 528,155. The series measures index-build and query
latency scaling; it is an **index-size** series, not a second corpus scatter,
and it does not vary the Spotlight/Discovery index.

| System | Indexed docs | Hit@1 | CandHit@20 | CandHit@100 | Mean / p50 / p95 ms | Wall s | Query total s | Derived index build s | Max RSS |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|
| BM25 | 66,019 | 0.20 | 0.52 | 0.62 | 170.53 / 164 / 300 | 121.52 | 17.05 | ≈104.5 | 728,121,344 B |
| BM25 | 528,155 | 0.44 | 0.81 | 0.93 | 1,462.70 / 1,335 / 2,400 | 503.38 | 146.27 | ≈357.1 | 2,595,094,528 B |
| TF-IDF | 66,019 | 0.20 | 0.44 | 0.59 | 10.51 / 10 / 14 | 93.84 | 1.05 | ≈92.8 | 726,630,400 B |
| TF-IDF | 528,155 | 0.40 | 0.71 | 0.84 | 84.64 / 82 / 105 | 338.69 | 8.46 | ≈330.2 | 3,171,631,104 B |

Denominator: 100 evaluated inputs, 0 skipped, in each row. Index-build time is
derived as wall time minus the summed per-input latency and includes process
startup and corpus I/O; it is not a separate timer. The 66,019-document arm
indexes the first N documents in scatter-manifest order, so its retrieval
metrics are not a fair sample of the corpus and are not compared with the full
arm; only the latency and build-time scaling are the measurement. The full arm
reproduces the prior full-corpus retrieval metrics (BM25 0.44, TF-IDF 0.40).

**Method change (2026-12-02, code):** the "derived index build s" column above
is a subtraction and is labeled as one. `kaseifu-bench run` now times the body
index construction directly and records it with the index size in
diagnostics.body_index (`BodyIndexStats`, `src/benchmark/run.rs`; the footprint
methods are on `Bm25Index`/`TfIdfIndex` in `src/benchmark/systems.rs`):
`build_ms` is a timer around the corpus read and index construction alone, and
`index_bytes` counts the structure's own payload (term text, posting pairs,
per-document arrays, document ids), not allocator capacity, so two runs over the
same corpus record the same size. The field is absent for every other system, so
those reports keep their shape. The arms above have **not** been re-run with the
direct timer, so the derived column stays the recorded figure until they are;
the re-run is part of the pending #44 work (see
[20261202b](20261202b-open-issue-acceptance-status.md)).

### 14.9 Issue #23: actual-index calibration remains blocked

The guest's only thousands-scale Spotlight index material is the benchmark
workspace itself. A scoped count over the guest home returned 769,518 indexed
entries, but 769,498 of them are under `kaseifu-tart-benchmark`; only 20 are
real home entries. There are no worktree paths (`/.git/` count 0), only 10
known-folder hits, and the small non-benchmark set has depths 5–8. The benchmark
corpus is a synthetic flat/100-directory TREC layout with no owner-assigned
"correct folder" labels. The calibration questions in the #23 plan need a real
user index and owner-labeled destinations, so the coefficients were not
re-measured or changed. The blocker is the missing labeled real index, not a
failed command.

### 14.10 Remaining blocked or unmeasured items

- A separate-corpus size series (a second scattered corpus with its own
  Spotlight index) is still unmeasured. The index-size series in 14.8 is a
  same-corpus proxy and is labeled as such.
- Spotlight index-build time for a newly created root was not measured; the
  existing index was already present.
- The #23 coefficient calibration remains blocked as described in 14.9.
- The five retrieval systems' B–D rows are prior measurements, not re-run on
  2026-12-02; only A BM25/TF-IDF were re-run as a same-build regression.
- Issue #47's later signal variants: V2 (deterministic term order), V3
  (word-level term filter) and V4 (parent-directory order) are all implemented
  as benchmark-only variants with tests
  (`--discovery-terms metadata-sorted`, `--discovery-terms
  metadata-word-filter`, `--discovery-rank same-parent-first`); **none of them
  has been measured yet**, so none is reported as a result here. V3's adoption
  by the product path would change `normalize_terms` semantics and stays a
  separate product decision. Section 14.13 records the review and the next
  investigation target; `20261128d` section 13 holds the exact commands.
- Kaseifu Discovery's per-condition query-term counts for the prior A–D default
  runs are still not recorded in the aggregate report. The 100-input body-term
  arms in 14.12 do record their term distribution (19.98 and 19.93 terms per
  input), but they are explicit `--discovery-terms` runs, not the default path.

### 14.11 Commands and exit codes

Paths are placeholders: `$B` is the current guest binary, `$W` the condition
root, `$R` the new private measurement root, and `$S` a stored Spotlight
sidecar. All commands below exited 0; the gates and runs were serial.

```bash
# readiness and scatter identity (A–D)
$B --workspace $W check-index --samples 100 --timeout-ms 30000 --format json
mdfind -onlyin $W/workspace/scattered 'kMDItemFSName == "*.txt"' | wc -l
mdfind -onlyin $W/workspace/scattered 'kMDItemTextContent == "*"' | wc -l
$B --workspace $W verify-scatter --format json

# issue #51, 50-input subset on condition A
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-terms body --format json
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-terms body-sanitized --format json
$B --workspace $R run --system tfidf --seed 42 --candidate-k 100 --format json

# issue #51 second set, 100 inputs on A-D (same commands per condition)
for C in A B C D; do
  $B --workspace $R/issue51-$C run --system kaseifu --seed 42 \
    --candidate-k 100 --discovery-terms body --format json
  $B --workspace $R/issue51-$C run --system kaseifu --seed 42 \
    --candidate-k 100 --discovery-terms body-sanitized --format json
  $B --workspace $R/issue51-$C run --system tfidf --seed 42 \
    --candidate-k 100 --format json
done

# issue #47, 100 inputs on condition A
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 --format json
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-terms body --format json

# issue #44, frozen Spotlight lists on C and D
$B --workspace $R run --system bm25 --seed 42 --candidate-k 100 --shortlist $S --format json
$B --workspace $R run --system tfidf --seed 42 --candidate-k 100 --shortlist $S --format json

# issue #44, Jev preflight then live (key from the environment only)
KASEIFU_KEY_SOURCE=env $B --workspace $R run --system jev --seed 42 \
  --candidate-k 100 --jev-candidates $S --jev-dry-run --jev-include-body --format json
KASEIFU_KEY_SOURCE=env $B --workspace $R run --system jev --seed 42 \
  --candidate-k 100 --jev-candidates $S --jev-preflight <reviewed-manifest> \
  --jev-include-body --jev-live --format json

# issue #44, index-size series on the same corpus
$B --workspace $R run --system bm25 --seed 42 --candidate-k 100 \
  --bm25-max-docs 66019 --format json
$B --workspace $R run --system tfidf --seed 42 --candidate-k 100 \
  --bm25-max-docs 66019 --format json
$B --workspace $R run --system bm25 --seed 42 --candidate-k 100 --format json
$B --workspace $R run --system tfidf --seed 42 --candidate-k 100 --format json
```

### 14.12 Second set: #51 at 100 inputs on A–D

The owner asked for the #51 comparison at 100 inputs and on conditions B–D, on
the existing corpus. The 100-input `body` and `body-sanitized` arms were run by
a parallel guest worker under a separate private root using the same binary
SHA-256 `b472369f…` and the 14:58–15:14Z 100-sample gates; the TF-IDF arms were
run in this worktree's `measure-20261202b` roots immediately afterwards. All 12
runs evaluated 100 inputs, with `skipped_missing_input=0`, 0 errors and 0
timeouts. The corpus tree hashes were A `37d8175d…`, B `871a66a2…`, C
`fe9cb2f7…`, D `05863b36…`, matching sections 2 and 14.2. The manifest hash was
`802e5031…` in every run.

| Condition | Arm | Hit@1 | CandHit@5 | @10 | @20 | @100 | Coverage | Zero candidates |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| A | `body` | 0.15 | 0.27 | 0.38 | 0.42 | 0.50 | 0.73 | 27 |
| A | `body-sanitized` | 0.14 | 0.17 | 0.17 | 0.19 | 0.19 | 0.27 | 73 |
| A | TF-IDF | 0.40 | 0.60 | 0.68 | 0.71 | 0.84 | 1.00 | 0 |
| B | `body` | 0.16 | 0.30 | 0.39 | 0.41 | 0.49 | 0.73 | 27 |
| B | `body-sanitized` | 0.12 | 0.17 | 0.17 | 0.18 | 0.19 | 0.27 | 73 |
| B | TF-IDF | 0.40 | 0.60 | 0.68 | 0.71 | 0.84 | 1.00 | 0 |
| C | `body` | 0.17 | 0.28 | 0.34 | 0.34 | 0.45 | 0.73 | 27 |
| C | `body-sanitized` | 0.13 | 0.17 | 0.17 | 0.18 | 0.19 | 0.27 | 73 |
| C | TF-IDF | 0.40 | 0.60 | 0.68 | 0.71 | 0.84 | 1.00 | 0 |
| D | `body` | 0.17 | 0.27 | 0.34 | 0.38 | 0.44 | 0.73 | 27 |
| D | `body-sanitized` | 0.14 | 0.17 | 0.18 | 0.18 | 0.19 | 0.27 | 73 |
| D | TF-IDF | 0.40 | 0.60 | 0.68 | 0.71 | 0.84 | 1.00 | 0 |

Denominator 100 in every row. `body` used 19.98 terms per input (median/p95
20); `body-sanitized` used 19.93 (median/p95 20). Both reported 0 empty queries.

| Condition | Arm | Mean / p50 / p95 ms | Wall s | Max RSS |
|---|---|---:|---:|---:|
| A | `body` | 958.11 / 427 / 2,554 | 173.70 | 359,464,960 B |
| A | `body-sanitized` | 362.88 / 285 / 694 | 153.70 | 333,021,184 B |
| A | TF-IDF | 119.69 / 94 / 276 | 480.04 | 2,824,912,896 B |
| B | `body` | 962.03 / 486 / 2,243 | 208.93 | 368,721,920 B |
| B | `body-sanitized` | 232.53 / 231 / 302 | 117.63 | 359,383,040 B |
| B | TF-IDF | 130.20 / 119 / 224 | 368.69 | 3,032,121,344 B |
| C | `body` | 725.80 / 328 / 1,814 | 188.56 | 352,911,360 B |
| C | `body-sanitized` | 207.73 / 203 / 273 | 86.02 | 342,671,360 B |
| C | TF-IDF | 131.39 / 127 / 195 | 477.24 | 2,906,079,232 B |
| D | `body` | 702.52 / 320 / 1,436 | 155.20 | 479,444,992 B |
| D | `body-sanitized` | 220.08 / 216 / 258 | 96.32 | 471,711,744 B |
| D | TF-IDF | 158.51 / 145 / 303 | 496.52 | 2,899,607,552 B |

Per-input comparison at 100 inputs:

| Condition | Hits: both / `body` only / sanitized only / neither | Coverage: both / `body` only / sanitized only / neither | `body` hits | Sanitized hits |
|---|---:|---:|---:|---:|
| A | 7 / 8 / 7 / 78 | 27 / 46 / 0 / 27 | 15 | 14 |
| B | 8 / 8 / 4 / 80 | 27 / 46 / 0 / 27 | 16 | 12 |
| C | 6 / 11 / 7 / 76 | 27 / 46 / 0 / 27 | 17 | 13 |
| D | 5 / 12 / 9 / 74 | 27 / 46 / 0 / 27 | 17 | 14 |

Coverage is the stable part: `body` covered 73/100 inputs in every condition,
`body-sanitized` 27/100, and the sanitized coverage was a strict subset of the
`body` coverage in all four (sanitized-only 0; 46 `body`-only, 27 both, 27
neither). TF-IDF covered all 100 in every condition and contained all 73
`body`-covered inputs (73 both, 27 TF-IDF only, 0 `body` only). TF-IDF Hit@1 was
0.40 on A–D and its Candidate Hit@5/10/20/100 were 0.60/0.68/0.71/0.84 on all
four, reproducing the earlier full-corpus rows. Body-term coverage did not
change with the filename or directory strategy; Hit@1 varied only between 0.15
and 0.17 for `body` and 0.12 and 0.14 for `body-sanitized`. That variation is
not separated from index/run variation and is not a layout effect claim. The
sanitized arm's smaller covered set has a higher hit rate within that set
(e.g. 14/27 on A versus 15/73 for `body`), but it also misses many inputs that
`body` covers; this is still a precision/coverage tradeoff, not an improvement
claim. After the second set, `verify-scatter` rechecked 528,155 files on A–D
with 0 missing/size/digest/mtime/filename mismatches and 0 extras, so the corpus
and scatter trees were not modified by these runs.

### 14.13 #47 acceptance and the next investigation target

The #47 acceptance rules are satisfied for the first controlled iteration:

- The baseline was run twice in the earlier controlled experiment and matched
  (`140a4473…` sidecar); the 100-input V0 run also reproduced the earlier V0
  metrics (0.00 Hit@1, 0.24 coverage, 76 zero-candidate inputs).
- V1 changed exactly one signal (the term source from filename/metadata to the
  document body), recorded `diagnostics.discovery_terms.source=body`, and used
  the same manifest, seed, K, corpus and index.
- The 100-input confirmation was run: V1 Hit@1 0.15, coverage 0.73, 15 gained
  hits and 0 lost on condition A. The same body term source was also measured on
  B–D by the #51 100-input extension (§14.12): Hit@1 0.16/0.17/0.17 and coverage
  0.73 in every condition. That extension is additional evidence, not an #47
  acceptance requirement. The 50-input and 100-input results are reported with
  their denominators in section 12 of `20261128d` and section 14.4.
- Metrics, per-input comparisons, zero/error/timeout counts and latency scopes
  are recorded; qrels were read only after the candidate list was frozen; the
  product default was unchanged at the time (2026-12-02: the #51 body rule became
  the product standard, [20261201b](20261201b-discovery-body-term-normalization.md)
  section 0); `verify-scatter` shows the corpus unchanged.

The remaining variants are assessed as follows:

- **V3 (word-level term filter)** could not be benchmark-only as first
  proposed: the filter is `normalize_terms` in `src/discovery/search_terms.rs`,
  which the product Discovery path also calls. Changing `lower.contains(filter)`
  there would change product query terms, and duplicating the 34-word filter in
  the benchmark would create a second rule that can drift from the product. It is
  therefore implemented as a separate benchmark-only function
  (`normalize_terms_whole_words`, selected with
  `--discovery-terms metadata-word-filter`); the product path still calls
  `normalize_terms`. Whether the product should adopt word-level matching remains
  a product-level decision for a separate issue.
- **V4 (same-parent-directory first)** is benchmark-only: `rank_documents` in
  `src/benchmark/systems.rs` is the harness's document ordering, not product
  ranking. V1 covered 73 inputs but produced only 15 Hit@1, so ordering inside
  the candidate set is the remaining local signal worth testing. It is
  implemented as `--discovery-rank same-parent-first`, which reorders candidates
  that share the input's parent directory first and leaves the candidate set
  unchanged. On condition A every candidate sits in one flat directory, so V4 is
  expected to reproduce V0 there; it has to be measured on B or D.
- **V2 (deterministic term order)** is also implemented, as
  `--discovery-terms metadata-sorted`, for the reproducibility reason in
  `20261128d` section 3.

None of V2, V3 or V4 has been measured yet, so none is reported as a result. The
implementation and the exact commands are in `20261128d` section 13; the
measurement is the pending step.

### 14.14 Private artefacts

All new outputs are under private measurement roots on the guest volume:
`measure-20261202/` (`gates/`, `issue47/`, `issue51/`, `shortlist-C/`,
`shortlist-D/`, `jev-A/`, `jev-B/`, `lat-index-66k/`, `lat-index-full/`) and
`measure-20261202b/` (`gates/`, `issue51-A/` … `issue51-D/`). The 100-input
`body`/`body-sanitized` arms of section 14.12 and the 14:58–15:14Z re-gate were
written by the parallel guest worker under `measure-20261202c/` (`gates/`,
`issue51/`); the completed run and gate JSONs were inspected and are the source
of those rows. Run directories are `0700`; run JSON, CSV,
sidecars, payloads and payload manifests are `0600`. The Jev payload directories
contain corpus text and were not copied to the repository. No credential was
printed, written to the guest, or stored in a file; the key travelled through
the SSH stdin environment for the live calls only. The Discovery image was
reattached for the second set and detached cleanly afterwards (`hdiutil detach`
exited 0); before detach the guest root had 10 GiB available and the Discovery
image had 9.4 GiB available, above the 3 GiB headroom. The separate
`TartTrecIndex` image was not attached or modified.
## 15. 2026-12-02 second guest round (100-input #51, separate-corpus #44, #47 V2–V4, #23 fixture)

This section records the measurements made later on 2026-12-02 in the same
`spotlight-test` guest. Section 14 is left as written; the statements it marks
unmeasured that this round now answers are listed in 15.1, and its numbers are
not restated or reinterpreted. Every value below is an aggregate from a
completed run; no document identifier, body, candidate list, payload or
credential is reproduced here.

### 15.1 Identity, scope, and what this section supersedes

| Item | Value |
|---|---|
| Worktree commit | `414f79b92dcbae513c2a5348f0ecfd60e5de4902` (`agent/issue-batch-2026-12-02`); only documentation changed since the section-14 build |
| Binary, #51 / #44 runs | `kaseifu-bench` 0.16.0, SHA-256 `b472369fbd0401d40ddd041acd6765bf85d3f878afe498a5e3b159d376397b3e` |
| Binary, #47 V2–V4 | `kaseifu-bench` 0.16.0, SHA-256 `613f5db57290355c36afce0279fca6f5658e1b553bdbe7cf1fecb0d00e6750ba`, commit `ebaac4e` |
| Binary, #23 fixture | `kaseifu-bench` 0.16.0, SHA-256 `baa0efe6c27a3fdde69008dae175b34a7dd246ae68d73d712eb7029e56b4f268`, commit `b481af9` |
| Guest | macOS 26.6.2 (25G83), arm64, 4 vCPU, 8 GiB |
| D2D manifest | 100 entries, internal hash `802e5031ca05591c14e3b58a895b1890f997e6a3308f017db46742264f3f6d6a`, seed 42, `splitmix64-ranked-selection-v1` |
| Candidate depth | `K = 100` in every row |

The #51/#44 binary is byte-identical to the section-14 build even though the
commit moved: `git diff --stat a674f2e..414f79b` touches `AGENTS.md`,
`README.md`, `documents/` and `.github/` only, so no source changed and the
release build reproduced the same bytes. It was installed under a new name
(`kaseifu-bench.20261202c-414f79b`) and identified by that SHA-256. The guest
has no source checkout, so `reproducibility.kaseifu_commit` is empty in every
guest report; the binary hash plus the commit above is the identity record.
`run --help` on the installed file was checked for every flag used here
(`--discovery-terms` with `body`/`body-sanitized`/`metadata-sorted`/
`metadata-word-filter`, `--discovery-rank same-parent-first`, `--candidate-k`,
`--format`), and `--help` on the two later builds for `calibrate` and
`--shape-coefficients`.

Statements in section 14 that this round answers:

- 14.10 "a separate-corpus size series … is still unmeasured" is superseded by
  15.4–15.5, which measure a separately scattered 66,019-document corpus with
  its own Spotlight indexing. The 14.8 `--bm25-max-docs` series stays valid as
  what it says it is: a **same-corpus index-size proxy**, not a second corpus.
- 14.10 "Spotlight index-build time for a newly created root was not measured"
  is answered in 15.4 with the caveats recorded there.
- 14.10 "Issue #47's later signal variants V2, V3 and V4 are not implemented or
  measured" is superseded by 15.6.
- 14.9 / the #23 blocker ("a real user index and owner-labeled destinations")
  is **not** lifted; 15.7 measures the synthetic labelled fixture instead and
  says so.
- 14.2's gate values are unchanged for B, C and D. Condition A's index lost path
  entries during this round for the reason recorded in 15.9; that section is
  part of the result, not an appendix.

### 15.2 Gates with the current build

Capacity, processes and `mdutil` were checked before anything else. No
benchmark or `mdimport` process was running, `/System/Volumes/Data` had 10 GiB
available and the Discovery volume 10 GiB, so the 3 GiB headroom held. Direct
`mdutil -s` reported `/` enabled, `/System/Volumes/Data` disabled and
`TartTrecDiscovery` enabled. The image was attached at exactly
`/Volumes/TartTrecDiscovery`.

| Gate | A | B | C | D |
|---|---:|---:|---:|---:|
| `check-index --samples 100 --timeout-ms 30000` ready | true | true | true | true |
| Documents reported | 528,155 | 528,155 | 528,155 | 528,155 |
| Name probes found | 100/100 | 100/100 | 100/100 | 100/100 |
| Content probes found | 100/100 | 100/100 | 100/100 | 100/100 |
| Reasons | 0 | 0 | 0 | 0 |
| Checked at (UTC) | 14:58:57 | 15:03:42 | 15:09:14 | 15:14:56 |

Each gate reports the scope it probed, and each matched its condition's
scattered root. These four gates reproduce the section-14 values on the same
state. Two later re-checks were run because the index changed during the round
(15.9): condition A `ready=true`, 528,155 documents, 100/100 name, 100/100
content at 16:59:38Z, and the new subset corpus `ready=true`, 66,019 documents,
100/100 name, 100/100 content at 16:54:43Z.

### 15.3 Issue #51 at 100 inputs: `body` versus `body-sanitized` on A–D

All eight arms used the full 100-input frozen manifest, seed 42, `K = 100`, the
condition's own corpus and index, and a new private run root per arm. Only the
term source changed. Every run recorded `skipped_missing_input=0`, 0 errors, 0
timeouts, and `search_scope` equal to that condition's scattered root (A
`workspace/scattered`, B/C/D `cond-<X>/workspace/scattered`).

First pass, 15:16–15:36 UTC. Candidate metrics are ranking-deterministic; the
timing columns of this pass are marked contaminated in 15.3.1.

| Condition | Arm | Hit@1 | CandHit@5 | @10 | @20 | @50 | @100 | Coverage | Zero cand | Terms mean / median / p95 | Latency mean / p50 / p95 ms | Wall s | Max RSS |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| A | `body` | 0.15 | 0.27 | 0.38 | 0.42 | 0.47 | 0.50 | 0.73 | 27 | 19.98 / 20 / 20 | 958.11 / 427 / 2,554 | 173.70 | 359,464,960 B |
| A | `body-sanitized` | 0.14 | 0.17 | 0.17 | 0.19 | 0.19 | 0.19 | 0.27 | 73 | 19.93 / 20 / 20 | 362.88 / 285 / 694 | 153.70 | 333,021,184 B |
| B | `body` | 0.16 | 0.30 | 0.39 | 0.41 | 0.47 | 0.49 | 0.73 | 27 | 19.98 / 20 / 20 | 962.03 / 486 / 2,243 | 208.93 | 368,721,920 B |
| B | `body-sanitized` | 0.12 | 0.17 | 0.17 | 0.18 | 0.19 | 0.19 | 0.27 | 73 | 19.93 / 20 / 20 | 232.53 / 231 / 302 | 117.63 | 359,383,040 B |
| C | `body` | 0.17 | 0.28 | 0.34 | 0.34 | 0.43 | 0.45 | 0.73 | 27 | 19.98 / 20 / 20 | 725.80 / 328 / 1,814 | 188.56 | 352,911,360 B |
| C | `body-sanitized` | 0.13 | 0.17 | 0.17 | 0.18 | 0.19 | 0.19 | 0.27 | 73 | 19.93 / 20 / 20 | 207.73 / 203 / 273 | 86.02 | 342,671,360 B |
| D | `body` | 0.17 | 0.27 | 0.34 | 0.38 | 0.42 | 0.44 | 0.73 | 27 | 19.98 / 20 / 20 | 702.52 / 320 / 1,436 | 155.20 | 479,444,992 B |
| D | `body-sanitized` | 0.14 | 0.17 | 0.18 | 0.18 | 0.18 | 0.19 | 0.27 | 73 | 19.93 / 20 / 20 | 220.08 / 216 / 258 | 96.32 | 471,711,744 B |

Denominator: 100 evaluated inputs per row, 0 skipped, 0 errors, 0 timeouts.
`body` reports `inputs_with_empty_terms=0`; `body-sanitized` reports 0 empty
queries and the same 19.93 terms per input in all four conditions. The A
`body` row reproduces the section-14.4 V1 values (Hit@1 0.15, coverage 0.73, 27
zero-candidate inputs), which is a same-build check on that cell.

#### 15.3.1 Serial re-runs and contamination

A second agent was running its own measurements on this guest in the same
window: its report quotes the same gate timestamps as the table above, and its
TF-IDF run was observed at 15:53–16:00 in its own run root. Two runs sharing
4 vCPU do not measure one run's cost, so the timing and memory columns of the
first pass are **contaminated**. The four `body` arms and the four
`body-sanitized` arms were re-run serially afterwards, each preceded by
`pgrep -f kaseifu-bench` returning no process (recorded for every run).
Candidate metrics were compared before and after; no re-run changed Hit@1,
coverage or the zero-candidate count in any condition. Condition A's candidate
means moved slightly (620.58 → 618.07 for `body`, 2.38 → 2.36 for
`body-sanitized`); that is the index change recorded in 15.9, not the re-run.

| Condition | Arm | Hit@1 | CandHit@5 | @10 | @20 | @50 | @100 | Coverage | Zero cand | Latency mean / p50 / p95 ms | Wall s | Max RSS |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| A | `body` | 0.15 | 0.28 | 0.38 | 0.42 | 0.47 | 0.50 | 0.73 | 27 | 563.37 / 303 / 1,404 | 124.62 | 448,217,088 B |
| A | `body-sanitized` | 0.14 | 0.17 | 0.17 | 0.19 | 0.19 | 0.19 | 0.27 | 73 | 255.56 / 238 / 367 | 109.03 | 448,249,856 B |
| B | `body` | 0.16 | 0.30 | 0.39 | 0.41 | 0.47 | 0.49 | 0.73 | 27 | 571.10 / 314 / 1,598 | 124.52 | 479,756,288 B |
| B | `body-sanitized` | 0.12 | 0.17 | 0.17 | 0.18 | 0.19 | 0.19 | 0.27 | 73 | 361.41 / 280 / 790 | 124.80 | 479,920,128 B |
| C | `body` | 0.17 | 0.28 | 0.34 | 0.34 | 0.43 | 0.45 | 0.73 | 27 | 550.13 / 299 / 1,349 | 122.07 | 456,245,248 B |
| C | `body-sanitized` | 0.13 | 0.17 | 0.17 | 0.18 | 0.19 | 0.19 | 0.27 | 73 | 247.85 / 224 / 365 | 91.72 | 456,278,016 B |
| D | `body` | 0.17 | 0.27 | 0.34 | 0.38 | 0.42 | 0.44 | 0.73 | 27 | 577.23 / 308 / 1,445 | 120.93 | 469,499,904 B |
| D | `body-sanitized` | 0.14 | 0.17 | 0.18 | 0.18 | 0.18 | 0.19 | 0.27 | 73 | 225.18 / 217 / 281 | 90.03 | 469,696,512 B |

Denominator: 100 evaluated inputs per row, 0 skipped, 0 errors, 0 timeouts, same
manifest and scopes as the first pass. **Use these rows for latency, wall time
and peak memory.** The `body` mean latency fell from 702–962 ms to 550–577 ms
and the p95 from 1,436–2,554 ms to 1,349–1,598 ms when the guest was idle; the
`body-sanitized` arm moved in both directions (207→248 ms on C, 233→361 ms on
B), so that arm's first pass was not uniformly inflated. Reading: `body` is the
wider candidate source (coverage 0.73 versus 0.27, 27 versus 73 zero-candidate
inputs in every condition) and also the slower one. `body-sanitized` covers far
fewer inputs but has the higher top-1 rate among the inputs it does cover, in
every condition: A 14/27 versus 15/73, B 12/27 versus 16/73, C 13/27 versus
17/73, D 14/27 versus 17/73. That is a precision/coverage trade, not a better
system. At the input level the sanitized coverage is a subset of the body
coverage in every condition: no input has sanitized candidates without body
candidates (0 exceptions in A, B, C and D). Candidate ids cannot be compared
this way, because the stored lists are truncated at `K = 100` while `body`
returns hundreds of candidates per input. This is one corpus, one set of 100
inputs and one seed.

### 15.4 Issue #44: the separate 66,019-document scattered corpus

**Definition.** The subset is the first `N = 66,019` documents in sorted
`doc_id` order, taken from condition A's scatter manifest, which the tool
writes sorted by `doc_id` (`[.files[].doc_id] == ([.files[].doc_id]|sort)` was
checked true). `N` is the same count the section-14.8 `--bm25-max-docs` proxy
used. No random choice is involved; the same manifest yields the same subset.
At collection level the subset covers FBIS3 and the beginning of FBIS4.

**Scatter.** The existing `scatter` flow needs a source directory holding
exactly the selected documents, so a staging directory of hard links to the
selected condition-A files was used as `--source`; `scatter --strategy flat
--filename docno --seed 42` then copied them into a new private root. The copy
is what the benchmark reads; the staging links were temporary (see 15.9 for the
index side effect that this step caused).

| Item | Value |
|---|---|
| Files | 66,019 |
| `total_bytes` | 249,085,574 B (237.5 MiB) |
| `tree_sha256` | `caf2cb56cc07155d8d119f585a2ef245d8643d1029dc029e9b855237aad3ce4e` |
| `manifest_sha256` | `97ca08cc335c57fa3e20289069ed65c5d4bcb0f8bf47d797f2e06122d9ec416a` |
| `missing_doc_ids` | 13,553 (qrels positives outside the subset, recorded, not deleted) |
| Layout | `flat`, `docno` file names, fixed mtime, seed 42 |
| `prepare --max-inputs 100 --seed 42` | reproduced internal hash `802e5031…` exactly, so the same 100 inputs |
| Inputs present in the subset | 18 of 100 (82 are missing inputs and are skipped, not scored) |

The 18/100 denominator is a property of the mandated subset rule, not a failure:
sorted-`doc_id` order concentrates the subset in the first two collections,
while the 100 inputs are spread over all of them. Every subset row below
therefore reports 18 evaluated and 82 skipped inputs. Latency percentiles from
18 inputs are coarse; the candidate metrics are reported for completeness and
are **not** a fair retrieval sample of the corpus.

**Index build, measured separately.** Scatter finished at 15:41:57Z. The
scoped name count reached 66,019 at 16:26:00Z (2,643 s), and the first
`check-index --samples 100` that returned `ready=true` was at 16:54:43Z, i.e.
**4,366 s (72 min 46 s) after the scatter finished**. Content entries reached
65,942 of 66,019 (77 documents carry no body entry; the full corpus has 147 of
528,155). The window is an **upper bound under contention**, for three measured
reasons: another agent's TF-IDF run occupied the guest from 15:53 to 16:00, a
whole-volume Spotlight re-import (`mdbulkimport`) was running, and the image was
detached by another participant at 16:30 and re-attached, which put the volume
index in `kMDConfigSearchLevelTransitioning` for a period. A clean
single-purpose build of this size was not obtained and is still unmeasured.

| Resource | Value |
|---|---|
| Scatter on disk (`du -sk`) | 379,168 KiB (370.3 MiB) for 66,019 files |
| Spotlight store after | 6,909,756 KiB (6.59 GiB); 6.3 GiB before the subset existed |
| Store delta | about +0.29 GiB, approximate: the store is shared with A–D and was re-imported in the same window, so the delta is not attributable to the subset alone |
| `/System/Volumes/Data` free | 11 GiB before and after |
| Discovery volume free | 10 GiB before, 11 GiB after |

### 15.5 Issue #44: latency and candidate metrics on the subset corpus

Four systems, the same 100-input manifest, seed 42, `K = 100`, each in a new
private run root, run serially with no other benchmark process present
(`pgrep -f kaseifu-bench` empty before and after each). BM25 and TF-IDF indexed
66,019 documents; Spotlight and Kaseifu searched the subset root only
(`search_scope` = the subset scattered root in all four rows).

| System | Evaluated | Hit@1 | CandHit@5 | @10 | @20 | @50 | @100 | Coverage | Zero cand | Latency mean / p50 / p95 ms | Wall s | Max RSS |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| BM25 | 18 | 0.444 | 0.778 | 0.833 | 0.833 | 0.889 | 0.944 | 1.00 | 0 | 202.72 / 188 / 310 | 34.00 | 354,058,240 B |
| TF-IDF | 18 | 0.500 | 0.611 | 0.778 | 0.778 | 0.778 | 0.833 | 1.00 | 0 | 10.33 / 10 / 13 | 15.23 | 351,813,632 B |
| Spotlight | 18 | 0.167 | 0.389 | 0.444 | 0.556 | 0.556 | 0.556 | 0.67 | 6 | 328.50 / 299 / 847 | 18.15 | 89,014,272 B |
| Kaseifu Discovery (default terms) | 18 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.17 | 15 | 425.11 / 428 / 485 | 19.58 | 88,621,056 B |

Denominator: 18 evaluated inputs per row, 82 skipped as missing inputs, 0
errors, 0 timeouts, 0 empty queries. Candidate counts are 66,018 for BM25 and
TF-IDF (the whole subset minus the input), 53.3 mean for Spotlight and 1.2 mean
for Discovery.

Comparison rows, all measured earlier on the full 528,155-document corpus with
100 evaluated inputs. They are **not** re-measured here and the denominators
differ:

| System | Corpus | Evaluated | Hit@1 | CandHit@20 | CandHit@100 | Latency mean / p50 / p95 ms | Wall s | Max RSS | Source |
|---|---|---:|---:|---:|---:|---|---:|---:|---|
| BM25 | 528,155 | 100 | 0.44 | 0.81 | 0.93 | 1,462.70 / 1,335 / 2,400 | 503.4 | 2,595,094,528 B | 14.8 |
| TF-IDF | 528,155 | 100 | 0.40 | 0.71 | 0.84 | 84.64 / 82 / 105 | 338.7 | 3,171,631,104 B | 14.8 |
| BM25 | 66,019, same corpus, index truncated | 100 | 0.20 | 0.52 | 0.62 | 170.53 / 164 / 300 | 121.5 | 728,121,344 B | 14.8 proxy |
| TF-IDF | 66,019, same corpus, index truncated | 100 | 0.20 | 0.44 | 0.59 | 10.51 / 10 / 14 | 93.8 | 726,630,400 B | 14.8 proxy |
| Spotlight | 528,155 | 100 | 0.16 | 0.40 | 0.46 | not recorded per input | 152.5 | 451 MB | sections 4 and 7 |
| Kaseifu Discovery | 528,155 | 100 | 0.00 | 0.00 | 0.00 | not recorded per input | 108.2 | 451 MB | sections 4 and 7 |

The 14.8 rows are a **same-corpus index-size proxy**: they truncate the BM25 or
TF-IDF index to 66,019 documents while the corpus still holds all 528,155, so
all 100 inputs are evaluated. The 15.5 rows are a **separately scattered
corpus** of 66,019 documents with its own Spotlight index and only 18 evaluable
inputs. The two 66,019 series are therefore different experiments with different
denominators and must not be merged. What the subset adds that the proxy could
not: a real Spotlight index for a smaller tree (its own name and body entries),
and an end-to-end Spotlight and Discovery measurement on a second scattered
root. What it does not add: a 100-input denominator.

### 15.6 Issue #47: V2 (deterministic term order), V3 (word-level filter), V4 (parent-directory order)

These are **benchmark-only variants, not product behaviour**: `metadata-sorted`,
`metadata-word-filter` and `same-parent-first` exist only behind
`kaseifu-bench run` flags; the product CLI and its constants are unchanged. All
runs used condition A or B, the full 100-input manifest, seed 42, `K = 100`, a
new private run root, and a 5-sample internal gate that was ready. Denominators
are 100 evaluated, 0 skipped, 0 errors, 0 timeouts in every row.

| Arm | Condition | Hit@1 | CandHit@5 | @10 | @20 | @50 | @100 | Coverage | Zero cand | Terms mean / median / p95 / max | Latency mean / p50 / p95 ms | Wall s | Max RSS |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| V0 default, first run | A | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 | not recorded by the default path | 321.58 / 267 / 503 | 138.29 | 449,347,584 B |
| V0 default, repeat | A | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 | not recorded by the default path | 267.09 / 214 / 462 | 109.97 | 449,265,664 B |
| V2 `metadata-sorted` | A | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 | 4.04 / 4 / 4 / 5 | 253.02 / 198 / 427 | 97.96 | 449,331,200 B |
| V2 `metadata-sorted`, repeat | A | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 | 4.04 / 4 / 4 / 5 | 268.24 / 201 / 493 | 123.90 | 449,232,896 B |
| V3 `metadata-word-filter` | A | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 | 4.04 / 4 / 4 / 5 | 249.31 / 188 / 434 | 98.31 | 449,363,968 B |
| V4 `same-parent-first` | A | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 | not applicable | 284.26 / 218 / 541 | 98.72 | 449,232,896 B |
| V0 default | B | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 | not recorded by the default path | 261.71 / 210 / 438 | 95.46 | 480,821,248 B |
| V4 `same-parent-first` | B | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.24 | 76 | not applicable | 260.41 / 206 / 421 | 97.22 | 480,772,096 B |
| V4 `same-parent-first` | D | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 100 | not applicable | 171.42 / 171 / 202 | 102.81 | 470,810,624 B |

Reading:

- **V2 and V3 change nothing measurable on A.** Both report the same 4.04 terms
  per input (median 4, p95 4, maximum 5) and produce the same candidate counts
  (mean 47.19, maximum 4,336) and the same coverage as V0. The default path
  records no term counts, so V2/V3 cannot be compared to it on that column; they
  can be compared on candidates, coverage and hits, and those match. On this
  corpus the metadata terms are already few and already in a stable order, so
  neither variant can move the ranking.
- **Determinism was checked directly.** Two V0 runs and two V2 runs were made on
  A; comparing the per-input rows (source id, predicted id, hit, candidate
  count, latency excluded) gave **0 of 100 differing rows** in both pairs, and
  the V2 term statistics were identical. So the emitted queries behaved
  identically across repeats. This does not prove the query strings are
  byte-identical: the run report records term counts, not term text, and query
  text is deliberately not logged. V2's stated purpose (remove order
  nondeterminism) is therefore satisfied in effect and not directly observable
  in bytes with the current reporting.
- **V4 is a structural no-op on A, as predicted**, because every condition-A
  candidate sits in one flat directory; the A row is reported as the expected
  no-op, not as a failed variant. On B, which has 100 directories, V4 changed
  the predicted document for **2 of 100 inputs** while Hit@1 stayed 0.00 and
  coverage stayed 0.24, so the ordering path is exercised but has no effect on
  hits at this corpus and these inputs. On D (opaque names) Discovery has no
  query terms at all, so V4 returns no candidates for 100/100 inputs — the same
  result as the recorded D default row, not a V4 regression.

### 15.7 Issue #23: synthetic path-shape fixture round

This is a **controlled synthetic fixture**, not a real home folder: the tool
generates a home-shaped tree (standard folders, a repository checkout holding
copies, a deep nesting, and one inbox per labelled input), ranks four labelled
inputs against it, and prints aggregates. It measures the direction and strength
of each coefficient on a labelled layout; it does **not** measure the
distribution of a real user's folders, and the #23 blocker (a real index with
owner-assigned labels) remains. The shipped constants were not changed.

Readiness evidence: the fixture holds 16 files; after indexing,
`mdfind -onlyin <fixture> 'kMDItemFSName == "*.txt"'` returned 16 and a fresh
name query for one generated file returned 3 hits; no `mdimport` was running.
The fixture lives inside the corpus volume but outside the A–D scatter roots,
and the scoped counts did not move: A 521,729 (unchanged from the state
recorded in 15.9), B/C/D 528,155 each and the subset 66,019 before and after the
round. The fixture's own directory name and the generated file names are not
reproduced here.

| Arm | depth-per-level | worktree | known-dir | nDCG@5 | Top-1 | In top-5 | No-candidate rate | Truncated | Exit |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| baseline (shipped) | 0.015 | 0.18 | 0.10 | 1.000 | 1.00 | 1.00 | 0.00 | 0 | 0 |
| depth ladder | 0.000 | 0.18 | 0.10 | 0.631 | 0.00 | 1.00 | 0.00 | 0 | 0 |
| depth ladder | 0.005 | 0.18 | 0.10 | 0.631 | 0.00 | 1.00 | 0.00 | 0 | 0 |
| depth ladder | 0.015 | 0.18 | 0.10 | 1.000 | 1.00 | 1.00 | 0.00 | 0 | 0 |
| depth ladder | 0.030 | 0.18 | 0.10 | 1.000 | 1.00 | 1.00 | 0.00 | 0 | 0 |
| worktree ladder | 0.015 | 0.00 | 0.10 | 0.631 | 0.00 | 1.00 | 0.00 | 0 | 0 |
| worktree ladder | 0.015 | 0.09 | 0.10 | 1.000 | 1.00 | 1.00 | 0.00 | 0 | 0 |
| worktree ladder | 0.015 | 0.18 | 0.10 | 1.000 | 1.00 | 1.00 | 0.00 | 0 | 0 |
| worktree ladder | 0.015 | 0.30 | 0.10 | 1.000 | 1.00 | 1.00 | 0.00 | 0 | 0 |
| known-dir ladder | 0.015 | 0.18 | 0.00 | 0.500 | 0.00 | 1.00 | 0.00 | 0 | 0 |
| known-dir ladder | 0.015 | 0.18 | 0.05 | 0.631 | 0.00 | 1.00 | 0.00 | 0 | 0 |
| known-dir ladder | 0.015 | 0.18 | 0.10 | 1.000 | 1.00 | 1.00 | 0.00 | 0 | 0 |
| known-dir ladder | 0.015 | 0.18 | 0.20 | 1.000 | 1.00 | 1.00 | 0.00 | 0 | 0 |

Denominator: 4 labelled inputs and 16 fixture files per arm, one coefficient
moved at a time, all three coefficients always given explicitly. No arm had
`no_candidate_rate` 1.0 or `truncated_inputs` above 0. The shipped values are at
a ceiling: the correct folder is already top-1, so the ladders can only stay
level or fall, and each falls only below a threshold (depth < 0.015,
worktree < 0.09, known-dir < 0.10 gives nDCG@5 0.5). With four inputs this
fixture cannot rank the shipped values against neighbouring ones; it shows the
sign and the knee of each coefficient, which is what it is for.

One `calibrate` invocation exited 1: the first call, which generated the fixture
and measured it before Spotlight had indexed the new files
(`no_candidate_rate = 1.0`). That is a fixture-generation step, not an arm; every
arm above exited 0.

### 15.8 Issue #46 residuals: volume index states

| Volume | `mdutil -s` at the end of this round |
|---|---|
| `/` | Indexing enabled |
| `/System/Volumes/Data` | Indexing disabled |
| `TartTrecDiscovery` | Indexing enabled |
| `TartTrecIndex` (read-only attach) | `Error: unexpected indexing state. kMDConfigSearchLevelTransitioning` |

The Data-volume and Index-volume decisions are the owner's; nothing was enabled
on them. The `TartTrecIndex` image has a `Store-V2` directory and a
`VolumeConfiguration.plist`, no `.metadata_never_index` marker, and was attached
read-only and detached again (`hdiutil detach` exit 0). The `Transitioning`
string is what `mdutil` printed for a read-only mount; it is not evidence that
indexing works there, and it is not evidence of a cause.

Still unresolved, unchanged by this round: the 2026-11-30 volume-expansion
authorization. This round measured free space (11 GiB on Data and on the
Discovery volume) and passed the gates, but it did not establish who authorized
the expansion, what it covered, or whether it is still in force. No resize, no
cleanup, no `mdutil -E` and no data move was performed, so the question is
neither answered nor worsened here.

### 15.9 Index-state incident on condition A (measured; owner decided to leave it)

The 15.4 scatter needed a source directory holding exactly the 66,019 selected
documents, and used **hard links** to condition-A files for that staging step.
Spotlight keys its store by file id, so the entries of the hard-linked files were
re-pointed at the staging paths; deleting the staging links then left those
entries orphaned. Measured consequences:

- `mdfind -onlyin <condition A root> 'kMDItemFSName == "*.txt"'` returned
  **521,729** instead of 528,155: 6,426 path entries are not returned. Every one
  of them is inside the first 66,019 sorted `doc_id`s (the hard-linked set), and
  `mdls` still resolves those files, i.e. the entries exist but their stored
  path is the deleted staging path.
- The 100-sample gate still passed afterwards (A: `ready=true`, 528,155
  documents, 100/100 name, 100/100 content at 16:59:38Z), because the samples
  are probed by name and did not land on the orphaned entries.
- Candidate metrics moved slightly and only for A: `body` candidate mean 618.07
  versus 620.58 (maximum unchanged at 10,000) and `body-sanitized` 2.36 versus
  2.38 (maximum 56 versus 58). Hit@1, coverage and zero-candidate counts were
  unchanged in both arms. B, C and D stayed at 528,155 throughout.
- Repair attempts: `mdimport` on 300 of the orphaned paths recovered 11 entries
  (import is a no-op when the file id already has an entry). No reliable
  no-rebuild repair exists, and `mdutil -E` is not authorized, so the state was
  left as measured rather than improvised.

This is a state change this round caused, and it is recorded as such. The one
command that would restore the previous state is
`mdutil -E /Volumes/TartTrecDiscovery` (a full re-index of that volume, expected
to take roughly the same time as the original import). **The owner decided on
2026-12-02 not to run it.** The reasons are recorded rather than reconstructed:
the recorded Hit@1, coverage and zero-candidate figures are unchanged, the
remaining difference is about 0.4 % of A's candidate density, a rebuild costs
hours on a 4 vCPU guest, and the index store (~6.9 GB) leaves limited headroom
in the image (~9.4 GiB free) while it rebuilds. Until that decision changes,
treat condition A's scoped count as 521,729 and its candidate counts as the
values above, and keep using B, C or D when a complete-index condition is
required.

The same window had a second external event: the data image was detached by
another participant at about 16:30, mid-index-build, and re-attached; the volume
then reported `kMDConfigSearchLevelTransitioning` and re-imported. That is why
the 15.4 build window contains a gap, and why the 15.4 number is an upper bound.

### 15.10 Commands and exit codes

Placeholders: `$B` is an installed guest binary (three different builds, each
identified by SHA-256 in 15.1), `$V` the mounted data volume root, `$W` a
condition workspace, `$R` a new private run root, `$S` the subset workspace,
`$F` the fixture directory. Every command below exited 0 unless stated.

```bash
# gates, serially, A–D
$B --workspace $W check-index --samples 100 --timeout-ms 30000 --format json

# issue #51, 100 inputs, two arms, four conditions, eight private run roots
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-terms body --format json
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-terms body-sanitized --format json

# issue #44, the separate 66,019-document corpus
$B --workspace $S scatter --source $S/staging --strategy flat --filename docno \
  --seed 42 --format json
$B --workspace $S prepare --max-inputs 100 --seed 42 --format json
$B --workspace $S check-index --samples 100 --timeout-ms 30000 --format json
$B --workspace $R run --system bm25 --seed 42 --candidate-k 100 --format json
$B --workspace $R run --system tfidf --seed 42 --candidate-k 100 --format json
$B --workspace $R run --system spotlight --seed 42 --candidate-k 100 --format json
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 --format json

# issue #47 V2–V4 (benchmark-only variants)
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 --format json
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-terms metadata-sorted --format json
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-terms metadata-word-filter --format json
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-rank same-parent-first --format json

# issue #23 fixture (first call generates the fixture; it exited 1 before indexing)
$B --workspace $V calibrate --fixture $F --format json
$B --workspace $V calibrate --fixture $F \
  --shape-coefficients depth-per-level=0.015,worktree=0.18,known-dir=0.10 --format json
```

Timing and memory columns come from `/usr/bin/time -l` around each command
(`real` and `maximum resident set size`); the run report itself records no wall
time or RSS. The `--format json` output was written to a private file and only
aggregate fields were read back.

### 15.11 Private artefacts, capacity and privacy

All new output is under one new private root on the guest volume
(`measure-20261202c/`): `gates/`, `issue51/<condition>-<arm>/` (eight roots, each
with `reports/` and `runs/`), `subset-66019/` (the subset workspace),
`lat-subset/{bm25,tfidf,spotlight,kaseifu}/`, `issue47v234/<arm>/`, `fixture23/`
and `calib23/`. Directories are `0700` and the run JSON, CSV, sidecars and logs
are `0600`. The subset list, the fixture and the per-input CSVs were never
copied into this repository; the per-input CSVs (which contain document ids)
stay on the guest.

Capacity: `/System/Volumes/Data` 11 GiB free before and after; the Discovery
volume went from 10 GiB to 11 GiB free across the round while gaining a
66,019-file corpus, its index entries and the run outputs. The 3 GiB headroom
was never approached. The only temporary artefact this round created and then
removed was its own hard-link staging directory (66,019 links, deleted after the
scatter); no existing corpus, scatter, index or run was deleted or moved. Both
images were detached at the end (`hdiutil detach` exit 0, no `TartTrec` volume
mounted afterwards) and the guest was left running with no benchmark or
`mdimport` process.

### 15.12 What remains unmeasured

- A clean, uncontended Spotlight index-build time for a newly scattered root.
  The 15.4 value (72 min 46 s) is an upper bound measured with a competing run,
  a whole-volume re-import and an external detach in the window.
- A subset-corpus series with a 100-input denominator. The mandated
  sorted-`doc_id` subset keeps 18 of 100 inputs; a second subset size or a
  subset chosen to cover the inputs is a different definition and was not run.
- Full-corpus per-input latency for Spotlight and Kaseifu Discovery (only wall
  time and max RSS are recorded for those two in sections 4 and 7), so the
  subset-to-full comparison for those systems is a wall-time comparison.
- Condition A's complete index: 6,426 path entries are orphaned (15.9) and need
  an authorized `mdutil -E` rebuild to come back.
- The #23 real-index calibration with owner-assigned labels; the fixture round
  in 15.7 is synthetic.
- Issue #47 variants on the conditions not covered here: V2 and V3 were run on
  A only, and V4 on A, B and D (not C). A corpus where Discovery produces more
  than about four metadata terms would be the place where V2/V3 could matter at
  all, and none was measured.

## 16. Issue #51: acceptance record (2026-12-02)

This section ties each of #51's acceptance criteria to the evidence that
satisfies it. It is an index, not a new measurement: every figure it cites is
recorded in section 7 of
[20261201b](20261201b-discovery-body-term-normalization.md), in 9.1 and 14.3
above, or in 14.12 above.

| #51 criterion | Evidence | State |
|---|---|---|
| The rule is recorded for markup, stopwords, Unicode, weighting/selection, the 20-term cap and query order; each open decision is decided or explicitly deferred with a reason | D1–D6 (decided) and the deferred table in `20261201b` sections 3 and 4 | met |
| It is implemented as a distinct benchmark term source or variant, and V1 and the product filename/metadata default stay available and unchanged | `--discovery-terms body-sanitized` (`DiscoveryTermSource::BodySanitized`); `body` and `metadata` parse and behave as before (`src/benchmark/systems.rs`, `src/benchmark/cli.rs` tests unchanged) | met |
| The product default does not change in this issue | Product code untouched by #51; the default promotion is a separate change with its own review (`20261201b` section 4, last row) | met |
| Fixtures for punctuation, `<TEXT>` markup, stopwords, non-ASCII and mixed scripts pin the expected terms and order | `sanitized_body_query_pins_markup_stopword_and_punctuation_fixtures`, `sanitized_body_query_pins_unicode_and_mixed_script_fixtures`, `sanitized_body_query_is_empty_when_no_term_is_eligible` | met |
| The same input twice returns the same terms in the same order and never more than 20 | `sanitized_body_query_caps_at_twenty_terms_without_padding` (re-calls and compares; cap asserted), `sanitized_body_terms_read_text_and_never_fall_back` (re-calls the file path) | met |
| A body with fewer than 20 eligible terms is tested and never falls back to file name or metadata terms | Same two tests: three eligible terms stay three, and an empty body yields an empty query with no fallback | met |
| The three arms are compared on one frozen subset with the same input ids, corpus, index, seed, candidate cap and ranking | 7.4 (50 inputs, condition A) and 14.12 (100 inputs, A–D); only the term source differs | met |
| qrels are read only after the candidate list is frozen, and never for term selection or tuning | `20261201b` section 7.5 and 8 rows 8–9; scoring order is the run implementation's | met |
| Aggregate metrics with explicit denominators, no doc ids, text, qrels rows, candidate lists, payloads, credentials or private paths | 7.4, 14.3 and 14.12 are aggregates with denominators; the private artefacts are named by directory only (14.14) | met |
| If the comparison is incomplete or unreviewed, closing changes no product default | The comparison is complete (50 inputs and 100 inputs on A–D), so this clause does not bind; no default is changed by #51 either way | met |

**What #51 does not settle.** Which body rule the *product* should use. The
comparison shows a precision/coverage trade-off (`body` covers 73/100 inputs,
`body-sanitized` 27/100, and the sanitized coverage is a proper subset of the
body coverage in every condition) at one corpus and one input set. A product
default that adopts either rule needs its own measured and reviewed decision,
and must cite these sections rather than restate a general claim.

**Superseded on 2026-12-02.** The owner then directed that the product use the
body rule as its standard. The product now queries with the #51 rule's terms when
the target's body yields them and falls back to the file name and metadata when
it does not (`src/discovery/query_terms.rs`; decision record in
[20261201b](20261201b-discovery-body-term-normalization.md) section 0). The two
measured arms in 14.12 pin one rule each and do not measure that fallback, so
they are no longer rows of the product default. No new measurement was taken for
the promotion.

**Test commands for the record** (this worktree, 2026-12-02):

```bash
cargo test --lib -- sanitized_body_query sanitized_body_terms body_and_sanitized english_stopword
# 7 passed
cargo test --lib benchmark            # 132 passed
cargo fmt --all -- --check            # clean
cargo clippy --all-targets -- -D warnings   # clean
```

## 17. Issue #44: the product-default Discovery measurement on A–D (2026-12-02, third round)

This section closes the last open measurement of issue #44's "Metrics, validity
checks and reproducibility" section: the *query-term counts of the product
default*. `diagnostics.discovery_terms` used to be written only for an explicit
`--discovery-terms` run, so a `--system kaseifu` run with no flag recorded no
term count (14.10, and `20261202b` section 5 item 3). The benchmark now records
the block for every Kaseifu Discovery run, with the source the run actually
used, and this section records the first measurement of that default on A–D.
Sections 15 and 16 stand as written; nothing here restates or reinterprets
them.

### 17.1 What changed, and the identity of the measurement

The code change is benchmark-only; no product behaviour changes.

- `src/benchmark/systems.rs` records the term source on the prediction
  (`Prediction::term_source`), taken from `crate::discovery::query_terms` — the
  same function the product pipeline calls. A pinned `--discovery-terms` variant
  records none, because its one rule is already named by the request.
- `src/benchmark/run.rs` writes `diagnostics.discovery_terms` for every Kaseifu
  Discovery run. A pinned run still names its rule (`metadata`, `body`, …). The
  product path names the source its evaluated inputs took: `body`,
  `name-and-metadata`, or `body+name-and-metadata` when the fallback split them.
  The term distribution and `inputs_with_empty_terms` are the fields the
  explicit runs already recorded.
- Every other system writes no block, so its report is unchanged; `bm25` was
  checked in the tests. Old reports still parse because the field is optional.

| Item | Value |
|---|---|
| Worktree commit | `378d588e98effee1499219457169d9f65737b9e6`, with the change above **uncommitted** in the working tree when the binary was built |
| Binary | `kaseifu-bench` 0.16.0, SHA-256 `23831e7535469de2155292f992b969903a2eaed2928142db142623d38360c7db`, installed as `kaseifu-bench.20261202f-378d588b` |
| Guest | macOS 26.6.2 (25G83), arm64, 4 vCPU, 8 GiB |
| D2D manifest | 100 entries, internal hash `802e5031ca05591c14e3b58a895b1890f997e6a3308f017db46742264f3f6d6a`, seed 42, `splitmix64-ranked-selection-v1` |
| Run | `--system kaseifu`, no `--discovery-terms`, no `--discovery-rank`, `--candidate-k 100` |

One manifest copy per run root, all four with SHA-256
`395c0966d624819f360eea8d979f18b4daa5364ae6587bf679603c878473e64b`. The guest
has no source checkout, so `reproducibility.kaseifu_commit` is empty in these
reports, as in section 15; the binary hash plus the commit above is the
identity. `run --help` on the installed file was checked before the first run.

### 17.2 Gates, scoped counts, and the incomplete condition-A index

The image was attached at exactly `/Volumes/TartTrecDiscovery` (volume label
`TartTrecDiscovery`, APFS, writable, 11 GiB available on both the volume and
`/System/Volumes/Data`, direct `mdutil -s` enabled on the volume, disabled on
`/System/Volumes/Data`). No benchmark or `mdimport` process was running before
any step (`pgrep -fl kaseifu-bench` empty before each, recorded below).

| Gate | A | B | C | D |
|---|---:|---:|---:|---:|
| `check-index --samples 100 --timeout-ms 30000` ready | true | true | true | true |
| Documents reported | 528,155 | 528,155 | 528,155 | 528,155 |
| Name probes found | 100/100 | 100/100 | 100/100 | 100/100 |
| Content probes found | 100/100 | 100/100 | 100/100 | 100/100 |
| Reasons | 0 | 0 | 0 | 0 |
| Checked at (UTC) | 18:38:09 | 18:41:49 | 18:45:28 | 18:49:31 |
| `mdfind` scoped `kMDItemFSName == "*.txt"` paths | **521,729** | 528,155 | 528,155 | 528,155 |

Each gate reports the scope it probed and each matched its condition's root.
Every run then re-checks 5 samples internally before evaluating (5/5 name, 5/5
content in all four reports), so each row above is backed by two independent
gates on the same state.

**Condition A's index is still incomplete** (15.9): 6,426 of 528,155 path
entries are orphaned, so the scoped `mdfind` count is 521,729. It was not
repaired; `mdutil -E` remains unauthorized.

What that does and does not affect in this section:

- **Not affected:** readiness, the reported document count (528,155), the
  100-sample name and content probes, and the run's own 5-sample gate. B, C and
  D return 528,155 paths with no loss.
- **Affected:** A's candidate sets are drawn from an index that is missing those
  entries, so A's candidate counts, and any hit that depended on an orphaned
  entry, are a **lower bound**. A is comparable with the post-loss A rows in
  15.3, not with the pre-loss A rows in 14.3–14.4. None of the four conditions
  changed state during this round; no index was rebuilt and no scatter was
  written.

### 17.3 Result

All four runs used the full 100-input frozen manifest, seed 42, `K = 100`, each
condition's own corpus and index, and one new private run root per condition.
Every run recorded `skipped_missing_input=0`, 0 errors, 0 timeouts, and a search
scope equal to that condition's scattered root. Runs were serial; no other
benchmark process existed at any start or end check.

| Condition | Hit@1 | CandHit@5 | @10 | @20 | @50 | @100 | Coverage | Zero cand | Terms mean / median / p95 | Term source | Empty queries | Latency mean / p50 / p95 ms | Wall s | Max RSS |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|---|---:|---:|---:|
| A | 0.14 | 0.16 | 0.16 | 0.17 | 0.17 | 0.17 | 0.25 | 75 | 20.0 / 20 / 20 | `body` | 0 | 296.67 / 269 / 467 | 137.42 | 343,048,192 B |
| B | 0.12 | 0.16 | 0.16 | 0.17 | 0.17 | 0.17 | 0.25 | 75 | 20.0 / 20 / 20 | `body` | 0 | 297.71 / 279 / 426 | 116.63 | 482,459,648 B |
| C | 0.13 | 0.16 | 0.16 | 0.17 | 0.17 | 0.17 | 0.25 | 75 | 20.0 / 20 / 20 | `body` | 0 | 284.69 / 269 / 394 | 100.49 | 458,145,792 B |
| D | 0.13 | 0.16 | 0.17 | 0.17 | 0.17 | 0.17 | 0.25 | 75 | 20.0 / 20 / 20 | `body` | 0 | 308.05 / 303 / 401 | 114.33 | 471,629,824 B |

Denominator: **100 evaluated inputs per row**, 0 skipped, 0 errors, 0 timeouts.
`Coverage` is the share of inputs with at least one candidate (25/100), equal to
1 − `no_result_rate`; `Zero cand` is `diagnostics.inputs_with_zero_candidates`.
`Terms` is `diagnostics.discovery_terms.terms`; `Empty queries` is its
`inputs_with_empty_terms`, identical to the run-level count. Candidate counts
were mean 2.11 / max 48 on A and B and mean 2.11 / max 49 on C and D. Wall time
and max RSS come from `/usr/bin/time -l` around the whole command, so they
include the run's own 5-sample gate; they are single runs on a 4-vCPU VM, not a
latency series.

**The block the default path now records** (condition A shown; B, C and D are
identical in shape):

```json
"discovery_terms": {
  "source": "body",
  "terms": { "mean": 20.0, "median": 20.0, "p95": 20.0, "max": 20.0 },
  "inputs_with_empty_terms": 0
}
```

### 17.4 Reading the numbers

- **The fallback never fired on this corpus.** The recorded source is `body` on
  all 100 inputs in all four conditions and no input produced an empty query, so
  the `name-and-metadata` arm of the product rule was not exercised. The default
  row is therefore not a mixture of the two sources here; a corpus whose files
  are not readable UTF-8 text would be where the fallback shows up.
- **The default is not a re-measurement of either pinned arm.** The pinned
  `body-sanitized` arm reads only the `<TEXT>` section, lossily; the product
  path's body reader (`repo_policy::extract_text`) reads the **whole file** as
  strict UTF-8 and then applies the same markup-stripping, stopword and 20-term
  rule. On a TREC file that means the query's eligible text includes the
  `<DOCNO>` value and headline words, which the `<TEXT>`-only arms never see.
  That is why every input reaches exactly 20 terms (the pinned arm averaged
  19.93) and why coverage is 0.25 here against 0.27 for the pinned sanitized arm
  and 0.73 for the unsanitized `<TEXT>` arm (15.3): the document-number-like
  tokens narrow the query.
- **Layout does not move it.** Hit@1 moves by 0.02 across A–D and coverage,
  zero-candidate count and term statistics are identical. As in 15.3 that
  variation is not separated from run noise, so no layout effect is claimed.
- **Top-1 is concentrated.** Candidate Hit@5 is 0.16 in every condition and
  Candidate Hit@100 is 0.17, so of the 12–14 inputs with a hit, most are hit at
  rank 1 and only a few gain a relevant document deeper in the list.
- **Comparison with the pinned sanitized arm** (post-loss A, 15.3.1): Hit@1
  0.14 on A both times, 0.12/0.13/0.14 → 0.12/0.13/0.13 on B/C/D; coverage 0.27
  → 0.25 in every condition. The differences are consistent with the different
  body reader described above, not with a change in the index (B, C and D are
  complete and move the same way).

### 17.5 Commands and exit codes

Placeholders: `$B` the installed binary, `$W` a condition workspace root
(`/Volumes/TartTrecDiscovery` for A, `.../cond-<X>` for B–D), `$R` the new
private root (`measure-20261202f/`), `$D` a run root under it. Every command
exited 0.

```bash
# gates, serially, A–D (4 runs)
$B --workspace $W check-index --samples 100 --timeout-ms 30000 --format json

# scoped name counts, A–D
mdfind -onlyin $W/workspace/scattered 'kMDItemFSName == "*.txt"' | wc -l

# the product default, serially, A–D (4 runs)
/usr/bin/time -l $B --workspace $D run --system kaseifu --seed 42 \
  --candidate-k 100 --format json
```

Each run root holds symlinks to the condition's `workspace/scattered`,
`workspace/manifests/scattering.json` and the shared qrels, plus a private copy
of the frozen manifest. `pgrep -fl kaseifu-bench` was empty before and after
each of the eight commands that read the index; the four gates ran 18:34–18:49
UTC and the four runs 18:52–19:00 UTC.

### 17.6 Private artefacts

Everything new is under the new private root
`/Volumes/TartTrecDiscovery/measure-20261202f/`: `gates/` (four gate reports and
their stderr), and `default-<A–D>/` with `reports/` (stdout report, `/usr/bin/time -l`
output, stderr) and `runs/` (report JSON, per-input CSV, candidate sidecar). The
tree is `0700`, its files `0600`. No per-input CSV, candidate list, document id
or body left the guest; this section is aggregates only. The image was
detached at the end (`hdiutil detach` exit 0, only `Macintosh HD` mounted
afterwards) and the guest was left running with no benchmark process.

### 17.7 What this does and does not measure

- It measures the product default's term counts, term source and candidate
  metrics on the frozen 100-input manifest for A–D, on the index state recorded
  in 17.2.
- It does not repair or re-measure condition A's complete index, and it does not
  compare A against its pre-loss values.
- It does not measure the fallback: no input in this corpus needed it.
- It does not measure a separate Spotlight index-build time, a 100-input subset
  series, or the #23 real-index calibration; those remain as 15.12 records them.
