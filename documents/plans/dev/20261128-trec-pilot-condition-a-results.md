# TREC Robust04 D2D pilot: condition A results (aggregate)

- Date: 2026-11-28
- Status: condition A complete for all six systems; the body-only systems are
  confirmed across conditions A–D; Spotlight, Kaseifu Discovery and Jev could
  not be measured on B–D because the host Spotlight index was lost mid-run.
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
seed 42, candidate depth `K = 100`**, on **condition A** (one flat directory,
the document's `DOCNO` as the `.txt` file name, pinned modification time).

| System | Implementation | Candidate set |
|---|---|---|
| Random | Seeded draw, one corpus document per input | the single draw |
| BM25 | In-memory inverted index over every corpus body (`k1=1.2`, `b=0.75`) | every document with a positive score |
| TF-IDF | In-memory cosine similarity over every corpus body | every document with a positive score |
| Spotlight | Body-term query against the Spotlight index, `mdfind` order | corpus-scoped hits, 10,000-hit window |
| Kaseifu Discovery | Product search terms from file name and metadata, ranked by the product document score | corpus-scoped Spotlight hits |
| Jev | File-choice rerank over the Spotlight candidates (at most 20 offered) | Spotlight top-20, target `<TEXT>` body in the request |

All six systems read the same corpus and the same manifest. They do **not** use
the same information: BM25 and TF-IDF read bodies, Spotlight queries its own
full-text index, Discovery sees names and metadata, and Jev reranks a Spotlight
candidate set. These are end-to-end pipeline results, not retrieval quality
under equal information.

## 2. Reproducibility identity

| Item | Value |
|---|---|
| Source | commit `d4f12a4` with the worktree's uncommitted TREC/JeV changes |
| Binary | `target/release/kaseifu-bench` 0.16.0, SHA-256 `96b9fd7dadc8d5ec…` (byte-identical on host and guest) |
| Toolchain | rustc 1.99.1, cargo 1.99.1 |
| Host | macOS 26.4.1 (25E253), arm64, 8 CPU, 16 GiB |
| Guest | macOS 26.6.2 (25G83) under Tart 2.42.0, arm64, 4 vCPU, 8 GiB |
| Qrels | 6,543,541 B, SHA-256 `f8f2c972…`, 249 topics (topic 672 absent), 17,412 positive judgments, 15,940 positive documents |
| Corpus | 528,155 files, 1,996,177,038 bytes, tree SHA-256 `37d8175d…` |
| D2D manifest | file SHA-256 `395c0966…`, internal hash `802e5031…`, identical on host A–D and guest |
| Denominator | 100 evaluated inputs, 0 skipped (every manifest input has a corpus file) |
| Tests | 66 Rust (`v090`, `v016` G4/G6, Jev, scatter-filename) and 71 Python ingest tests, all passing |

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
- `verify-scatter`: pass on conditions A–D and on the guest workspace. Each run
  checked 528,155 files with every mismatch list (`missing`, `size_mismatch`,
  `digest_mismatch`, `mtime_mismatch`, `filename_mismatch`, `extra_files`) empty.
- `check-index --samples 5`: the five probes are spread evenly over the sorted
  path list (indices 0, 105,631, 211,262, 316,893 and 422,524 of 528,155), each
  checked by exact file name and by file name plus a body token. Five probes
  prove that the index answers, **not** that it is complete; the 07:24Z event
  below is exactly the false-negative case.
- Full coverage (measured separately, no rebuild):
  `mdfind -onlyin <scattered>/ 'kMDItemFSName == "*.txt"'` and
  `'kMDItemTextContent == "*"'`. Host conditions A–D each returned
  **528,155/528,155 name hits and 528,008/528,155 non-empty body attributes**;
  the independent guest index returned the same two numbers. The 147 documents
  without a body attribute appear in both indexes, so they are a document
  property (no extractable text), not an indexing failure.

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

## 4. Results — condition A

Hit@1 over the same 100 inputs. The existing chart is unchanged:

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

### Latency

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

- 24 of 100 inputs produced any candidate (76 zero-candidate inputs);
- no input had a judged-relevant document at any K, so Hit@1 and every Candidate
  Hit@K are 0.00;
- when non-empty, the candidate set averaged 47.2 documents (max 4,336);
- 108.2 s wall time and 451 MB max RSS for the 100 inputs;
- two runs 90 minutes apart produced byte-identical candidate sidecars, so the
  ordering is deterministic for a fixed corpus and index.

This is a property of the condition, not a missed retrieval: on a corpus whose
file names carry no body words, Discovery has no content term to search with.

### Spotlight coverage and stability

Index coverage and result coverage are different numbers: the index held
528,155/528,155 file names, while 29 of 100 inputs produced no Spotlight hit
for their body-term query (coverage 0.71). Those empty result sets are real, not
timeouts.

Two Spotlight runs 90 minutes apart kept the same top-1 on 95/100 inputs and
shared 97.8% of their top-20 sets, but the order moved enough to change
Candidate Hit@20 by 0.01 (0.39 in the earlier K=20 pilot, 0.40 here). Treat
Spotlight deltas below about 0.02 as noise.

## 5. Filename and layout analysis (conditions A–D)

| Condition | Layout | File name | State |
|---|---|---|---|
| A | flat | `DOCNO.txt` | measured, all six systems |
| B | 100 seeded directories | `DOCNO.txt` | body-only measured; index systems blocked |
| C | flat | deterministic opaque `.txt` | body-only measured; index systems blocked |
| D | 100 seeded directories | deterministic opaque `.txt` | body-only measured; index systems blocked |

All four conditions scatter the same 528,155 documents (1,996,177,038 bytes) with
seed 42, the same `.txt` extension and a pinned modification time; only the name
and the directory placement change.

**Measured:** random, BM25 and TF-IDF are unaffected by the filename strategy and
the layout. Their candidate sidecars are byte-identical across A–D, and the
fresh condition-A runs reproduce those exact bytes. A host-versus-guest run also
produced byte-identical sidecars for all three. This is expected: they read
bodies and document ids, never names or paths. Fresh random runs on A–D all
scored Hit@1 0.00 with coverage 1.00.

**Not measured:** Spotlight, Kaseifu Discovery and Jev on B–D. The one host
index was lost (section 3), and the guest has a single condition-A workspace
with about 11 GiB free — three more scatters plus indexes would need roughly
13 GB, so no additional condition or index was created. Consequently this
report makes **no claim** about how opaque names or directory depth change
Spotlight or Discovery. Discovery's query terms come from the file name, so an
effect is plausible for C/D, but that remains a hypothesis to measure, not a
result.

One design tradeoff is independent of the scores: `DOCNO` names expose the TREC
document id in the path (acceptable only inside the private corpus), while
opaque names hide it at the cost of removing every content word Discovery could
use.

## 6. Jev status and cost

The live pilot ran once on condition A after the owner confirmed in-thread that
the NIST and Jev terms are settled and directed the run to proceed. No other
live call was made.

- Reviewed preflight: model `jev-latest`, body-inclusive (target `<TEXT>` body
  plus target file name/extension/type and candidate basenames), 71 requests,
  628,254 payload bytes, token upper bound 628,254, projected spend **$0.02639**.
  The live run refuses unless the model, payload mode, D2D manifest, candidate
  sidecar and every payload hash match the preflight; it did match.
- Execution: 71 requests over 71 attempts, one attempt per eligible input, no
  retries, 0 failures, 0 transport errors, 0 inputs without a body.
- Answers: 7 inputs received a document choice, 64 received `NONE`.
- Reported usage: **189,286 input tokens**, reported spend **$0.007950012**
  (the earlier run of the same plan reported 189,287 tokens and $0.007950054;
  the one-token difference is server-reported usage, and the retrieval metrics
  are identical).
- Results: Hit@1 0.00, Candidate Hit@5 0.04, @10–@100 0.05, coverage 0.07,
  29 zero-candidate inputs (the same inputs that had no Spotlight candidate).
- 170.5 s wall time, 452 MB max RSS.
- Credentials: resolved from the environment only (`KASEIFU_KEY_SOURCE=env`),
  passed over SSH stdin, never printed, stored on the guest, or written to a
  file.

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

## 8. Missing capability: equal-candidate reranking for BM25/TF-IDF

The harness can rerank only a **Spotlight** candidate set. `run --system jev
--jev-candidates <sidecar>` refuses any other sidecar:

```text
FAIL jev: --jev-candidates must be a real Spotlight sidecar (...),
not 'bm25'
note: BM25/TF-IDF outputs are not an approved candidate source
```

So a same-candidate comparison (the same 20 candidate documents reranked by
BM25, TF-IDF and Jev) cannot be run today. Closing this needs a candidate-source
option that accepts a BM25/TF-IDF sidecar and keeps the existing preflight
checks; it is a code change, not a measurement, and was not made here. It does
not overlap the open benchmark issues #30–#40, which cover other defects
(preflight ordering, file permissions, JSON logging, payload duplication,
invalid-response handling, partial results). Recommended as a follow-up once
the parent decides the candidate-source interface.

## 9. Limitations

1. **B–D index systems are missing.** Spotlight, Discovery and Jev were not
   measured on B–D; only the body-only systems are invariant claims.
2. **The host index loss is unexplained.** The whole Data-volume index vanished
   while mdworkers were running; no reset command was issued. The condition-A
   Spotlight run at 07:24Z is invalid and must not be used.
3. **Pilot size.** 100 inputs, seed 42; not full-population performance.
4. **Ground truth.** Qrels-derived D2D proxy; unjudged is not negative.
5. **Different information sources.** The table compares pipelines, not
   algorithms with equal inputs.
6. **Spotlight caveats.** No numeric score, order varies by about ±0.01–0.02.
7. **Candidate sets are not equal.** BM25/TF-IDF cover all 528,154 documents,
   Spotlight caps at its hit window, Jev offers at most 20.
8. **147 documents have no body attribute** in either index; content probes
   report them as "no token" rather than as a miss.
9. **Latency is environment-specific** (4-vCPU guest) and was measured at one
   corpus size only.
10. **New sidecars keep the tool's existing 0644 mode** (open issue #36); the
    directory is private and nothing is added to Git.

## 10. Reproduction

Paths are placeholders: `$REPO` is the checkout, `$B` the release binary, `$W`
the benchmark workspace on the host, `$GUEST_WORKSPACE` the dedicated APFS
workspace inside the test VM.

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
$B --workspace $W/cond-A verify-scatter --format json
$B --workspace $W/cond-A check-index --samples 5 --timeout-ms 30000 --format json
mdfind -onlyin $W/cond-A/workspace/scattered 'kMDItemFSName == "*.txt"' | wc -l
mdfind -onlyin $W/cond-A/workspace/scattered 'kMDItemTextContent == "*"' | wc -l

# body-only systems (host, no index needed)
for S in random tfidf bm25; do
  $B --workspace $W/cond-A run --system $S --seed 42 --candidate-k 100
done

# index systems (guest, after its gate passes)
$B --workspace $GUEST_WORKSPACE run --system spotlight --seed 42 --candidate-k 100
$B --workspace $GUEST_WORKSPACE run --system kaseifu --seed 42 --candidate-k 100

# Jev: offline preflight, review, then the live run from the checkout holding .env
KASEIFU_KEY_SOURCE=env $B --workspace $GUEST_WORKSPACE run --system jev \
  --seed 42 --candidate-k 100 \
  --jev-candidates $GUEST_WORKSPACE/runs/candidates-spotlight-<tag>.json \
  --jev-dry-run --jev-include-body
KASEIFU_KEY_SOURCE=env $B --workspace $GUEST_WORKSPACE run --system jev \
  --seed 42 --candidate-k 100 \
  --jev-candidates $GUEST_WORKSPACE/runs/candidates-spotlight-<tag>.json \
  --jev-preflight $GUEST_WORKSPACE/runs/jev-payloads-<tag>/payloads-manifest.json \
  --jev-include-body --jev-live
```

## 11. Privacy and artefacts

- The corpus, qrels rows, per-document predictions, candidate sidecars,
  Jev payloads and payload manifests stay in the private benchmark workspace
  and on the private guest volume; none of them is in this repository.
- This document contains only aggregates, counts, timings, byte sizes and
  hashes that identify the public datasets and the build.
- The previous chart (`assets/trec-pilot-hit1.svg`) is unchanged; the two charts
  added here are `assets/trec-pilot-candidate-hitk.svg` and
  `assets/trec-pilot-latency.svg`.
