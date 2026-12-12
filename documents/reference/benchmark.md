[Back to the README](../../README.md) · [Reference index](README.md) — what the TREC Robust04 comparison measures and how to read its numbers.

# Benchmark

Status: **benchmark-only**. The harness is the separate research binary
`kaseifu-bench`; no `kaseifu` command calls it and no `kaseifu` setting selects a
benchmark system. Two product defaults were adopted after a measurement plus an
explicit owner decision: the body query rule (the record is in
[../plans/dev/20261201b-discovery-body-term-normalization.md](../plans/dev/20261201b-discovery-body-term-normalization.md),
section 0) and the second, three-term attempt a body query makes when it returns
nothing (issue #67,
[../plans/dev/20261212f-issue67-body-term-limit.md](../plans/dev/20261212f-issue67-body-term-limit.md)).

How to build the guest, verify the index, scatter the corpus and drive a run is
in [../benchmark-environment.md](../benchmark-environment.md). This page is the
overview: what is measured, what the metric means, and where the numbers are.

## Why TREC Robust04

It supplies a fixed external corpus (distributed by NIST) and a public relevance
judgement set that kaseifu did not produce. That makes the ground truth external:
the harness cannot tune it, and a scoring change cannot move it. The corpus is
528,155 documents; the qrels carry 249 topics (topic 672 absent) and 17,412
positive judgements over 15,940 documents.

## What is measured: document-to-document relatedness

This is **not** the product question ("where does this file belong?"). It is a
proxy for one stage of it: given one document, which other documents are
related? Discovery's candidate list is exactly that kind of answer.

| Term | Definition |
|---|---|
| D2D ground truth | Two documents are related when they share at least one topic on which **both** received a positive judgement. |
| Unjudged | **Not negative.** Only positive judgements are read; a document nobody judged neither counts for nor against a system. |
| Proxy | A qrels-derived document-to-document relation, not a human D2D judgement. Say so whenever the numbers are quoted. |

The frozen input set is a 100-input D2D manifest, seed 42, candidate depth
`K = 100`. The manifest is an input: it is never regenerated to fit a result.

## The six systems

| System | Implementation | Information source |
|---|---|---|
| `random` | Seeded draw, one corpus document per input | none |
| `bm25` | In-memory inverted index over every corpus body, `k1=1.2`, `b=0.75` | corpus bodies |
| `tfidf` | In-memory cosine similarity over every corpus body | corpus bodies |
| `spotlight` | Body-term query against the Spotlight index, `mdfind` order (10,000-hit window) | its own full-text index |
| `kaseifu` | Product Discovery terms and product document score, corpus-scoped; an input that returns no file is asked once more with three terms (issue #67) | the target's body (`<TEXT>` or the whole file), else name and metadata |
| `jev` | File-choice rerank over the Spotlight top-20 (at most 20 offered) | the target `<TEXT>` body plus candidate names |

These are end-to-end pipeline results, not retrieval quality under equal
information: BM25 and TF-IDF read every body, Jev ranks a list someone else
produced, and Discovery sees whatever the product rule gives it. The
same-candidate comparison (`--shortlist`) is the controlled one: it freezes the
Spotlight top-20 and ranks only that list with BM25 or TF-IDF.

## The four conditions

All four scatter the same documents with the same extension and a pinned
modification time; only the name and the placement change.

| Condition | Layout | File name |
|---|---|---|
| A | one flat directory | `DOCNO.txt` |
| B | 100 seeded directories | `DOCNO.txt` |
| C | one flat directory | deterministic opaque `.txt` |
| D | 100 seeded directories | deterministic opaque `.txt` |

## Metrics

| Metric | Definition |
|---|---|
| Hit@1 | Share of evaluated inputs whose first result is a known positive. |
| Candidate Hit@K | Share of evaluated inputs with at least one known positive in the first K. Also called `Success@K`. |
| Coverage | Share of evaluated inputs that produced any candidate. |
| Zero candidates | A successful query that returned nothing. **Not** an error or a timeout; counted separately. |

**Candidate Hit@K is not Recall@K.** Conventional Recall@K would divide the
retrieved known positives by all known positives in the corpus. Every row states
its denominator, its skipped inputs and its error and timeout counts; no table
mixes two denominator conventions. For deterministic systems `Hit@1` equals
`Candidate Hit@1`.

The harness writes this metric as `recall_at_k`. `scripts/quality_baseline.sh`
prints it as `recall@5`, which is the same number there: each input in that
corpus has exactly one labelled positive, so candidate hit and recall coincide.

## The labelled corpus that is not TREC

TREC needs the guest, a 528,155-document corpus and a private qrels. A rule
change needs a number the same afternoon, and one a third party can reproduce
without either. `tests/fixtures/quality-corpus` supplies it: 24 synthetic
documents (8 topics x target, sibling, unrelated), TREC-form qrels with a dev
and a test split that share no topic, and a three-rule policy matrix. The text
is invented, so the corpus can be public.

`bash scripts/quality_baseline.sh --split dev|test` builds the corpus into a
bench workspace on an isolated indexed volume, reads the bench's own `hit@1` and
`recall_at_k`, runs the policy matrix, and measures the four format topics
(PDF, DOCX, HTML, Shift_JIS) through `discover` because `scatter` fixes every
extension to `.txt`. It records a number only when two consecutive evaluations
agree; when they do not, the index has not settled and it exits without
a number. The gate is "not worse than the record in the plan document".

## What the body-term work found

Summary of the aggregate results; the tables are in the report (see below).

| Finding | Evidence |
|---|---|
| Body terms are what produce a first hit. | Against the name-and-metadata rule the unsanitized body rule gained a top-1 hit on 15 inputs and lost none, lifting coverage from 0.24 to 0.73. |
| The #51 rule trades coverage for precision. | Its covered inputs are a strict subset of the unsanitized rule's (0.27 against 0.73 in every condition). Hit@1 stays close (0.14 against 0.15 on A) because the arms hit different inputs. |
| Layout barely moves body-term results. | Hit@1 varies by 0.02-0.03 across A-D and coverage is identical. That variation is not separated from index and run noise, so no layout effect is claimed. |
| The product default is not a re-measurement of either arm. | It reads the whole file as strict UTF-8, not only the `<TEXT>` section, so its queries carry document-number-like tokens: 20 terms on every input, coverage 0.25, Hit@1 0.14/0.12/0.13/0.13 on A-D. The name-and-metadata fallback never fired on this corpus. |
| Name and metadata alone cannot carry an opaque-name corpus. | Coverage fell from 0.24 under `DOCNO` names to 0.00 under opaque names, with Hit@1 0.00 in every condition. |
| A 50-input subset overstated both body rules. | 0.20 and 0.22 on the fixed first-50 subset against 0.15 and 0.14 on all 100 inputs. The subset stays a calibration subset, not a headline. |
| The Spotlight candidate list is the ceiling for a reranker. | On the same top-20, BM25 reaches 0.23/0.21/0.23/0.24, TF-IDF 0.17/0.17/0.18/0.19, and no reranker reaches the 0.40/0.39 ceiling of the whole list. |

## Where the numbers are

| What | Where |
|---|---|
| The aggregate report: gates, per-condition results, per-K tables, latency, costs, the A-D matrix, the #51 and #44 records, and the product-default measurement | [../plans/dev/20261128-trec-pilot-condition-a-results.md](../plans/dev/20261128-trec-pilot-condition-a-results.md) |
| The body-term rule decision, including the exact term rules | [../plans/dev/20261201b-discovery-body-term-normalization.md](../plans/dev/20261201b-discovery-body-term-normalization.md) |
| The scope and calibration plan behind the path-shape coefficients | [../plans/dev/20261201a-issue23-discovery-scope-and-calibration-plan.md](../plans/dev/20261201a-issue23-discovery-scope-and-calibration-plan.md) |
| The verification and privacy workflow used for every run | [../../.github/skills/trec-robust04-validation/SKILL.md](../../.github/skills/trec-robust04-validation/SKILL.md) |
| The labelled quality corpus, its baseline numbers and the gate | [../plans/dev/20261212e-issue66-quality-measurement.md](../plans/dev/20261212e-issue66-quality-measurement.md) |
| The comparison that added the second body-query attempt | [../plans/dev/20261212f-issue67-body-term-limit.md](../plans/dev/20261212f-issue67-body-term-limit.md) |
| The published charts | The Hit@1 chart and its result table are in the [README](../../README.md#benchmark); the per-K and latency charts are below. |

The report is the record. This page does not repeat its tables, and no result
table here replaces a row that the report states with its denominator.

## Candidate depth and latency

Candidate Hit@K shows how deep the first judged-relevant document sits. BM25 and
TF-IDF score every corpus document, so their top-K is a slice of the whole
corpus; Jev can offer at most 20 candidates.

![Line chart of Candidate Hit@K at K = 1, 5, 10, 20, 50 and 100 on the condition-A pilot: BM25 44-93%, TF-IDF 40-84%, Spotlight 16-46%, Random and Kaseifu Discovery with default terms 0%, Jev 0-5%.](../../assets/trec-pilot-candidate-hitk.svg)

Each point is the share of inputs with at least one known positive in the first
K candidates. Higher values mean a positive appeared within a shorter candidate
list; this is Candidate Hit@K, not conventional Recall@K.

Per-input latency on the same condition-A run, log scale. It was measured at one
corpus size only (528,155 documents) on a 4-vCPU guest, so it is not a scaling
curve and the absolute values are environment-specific.

![Grouped horizontal bar chart on a log scale of mean and p95 per-input latency: random 4/7 ms, Kaseifu Discovery 228.8/265 ms, Jev 107.5/173 ms, TF-IDF 83.7/104 ms, Spotlight 491/1082 ms, BM25 1473/2463 ms.](../../assets/trec-pilot-latency.svg)

For each system the two bars show mean and p95 time per input; lower is faster.
The log scale means equal visual distances represent ratios, not equal
millisecond increments.

## Constraints

| Constraint | Rule |
|---|---|
| Venue | Official runs happen **only** in the Tart guest `spotlight-test`. Host numbers are historical diagnostics and never fill a result cell. |
| Index evidence | A sampled `check-index` gate is a readiness probe, not a completeness proof. The scoped `mdfind` counts and `verify-scatter` are the evidence. |
| Jev data terms | Live requests require the dataset and Jev terms to permit the specific fields, an owner authorization in the same session, a reviewed preflight, payload-byte equality and credentials from the environment only (`KASEIFU_KEY_SOURCE=env`; never the Keychain). |
| What may leave the guest | Aggregate figures only: counts, scores, timings, byte sizes, hashes. No document ids, corpus file names, body text, qrels rows, candidate lists, payloads, credentials or host-specific absolute paths. |
| Repository | No TREC corpus, qrels rows, candidate lists or payloads are added to Git, to issues or to documentation. |
| Corpus safety | The corpus is only read. The harness never moves, deletes, renames or rewrites a corpus document and never searches outside the benchmark workspace. |

## Known limits of the current results

- Condition A's Spotlight index is **incomplete**: 6,426 of 528,155 path entries
  are orphaned by an earlier staging step, so its scoped count is 521,729. Its
  candidate sets are a lower bound. The owner decided to leave it as measured
  rather than rebuild it; B, C and D are complete. Prefer B, C or D when a
  complete-index condition is required.
- One corpus size (528,155 documents) on a 4-vCPU guest. Latency is not a scaling
  curve, and the absolute values are environment-specific.
- The path-shape coefficients were calibrated on a synthetic fixture only; the
  real-index calibration is blocked. See [discovery.md](discovery.md).
- Spotlight's order carries ±0.02 run-to-run noise; differences below that are
  not a finding.
- Latency does not compare across the issue #67 change. The `kaseifu` system now
  asks a second question on inputs that returned nothing, which costs one
  `mdfind` call (100-190 ms on the labelled corpus). Every recorded TREC round
  predates that change.
- The labelled corpus is 24 synthetic documents with one unrelated document per
  topic. It catches a rule regression; it does not estimate an error rate on real
  files, and its numbers are not comparable with the TREC tables.
- This is a 100-input pilot, not full-population performance, and a Discovery
  result is not a test of the full destination decision.

## The harness surface

`kaseifu-bench --help` is authoritative; the subcommands are `validate`,
`prepare`, `check-index`, `scatter`, `verify-scatter`, `cleanup`, `run`,
`compare`, `calibrate` and `perf`. `run --system` selects the six systems above;
`--discovery-terms` and `--discovery-rank` pin one Discovery rule or ordering
(benchmark-only, see [discovery.md](discovery.md)); `--shortlist` scores a frozen
candidate list; `--jev-candidates`, `--jev-dry-run`, `--jev-preflight`,
`--jev-live` and `--jev-include-body` drive the Jev leg; `check-index --samples N`
sets how many name and content probes the readiness gate takes (100 in the
recorded rounds). `perf` is the Phase 9
measurement command (FFI round trip, inference, session reuse, folder sampling,
video perception, peak memory); it needs Apple Intelligence, writes only to a
temporary directory it removes, and never touches your files.

### Phase 9 measurements (`perf`)

The same binary carries the Phase 9 measurements: the FFI round trip, one
generation per call with and without a reused inference session, whether reuse
bleeds one file into the next, folder sampling cost, a video's perception cost,
and the peak resident set size. It needs Apple Intelligence, writes only to a
temporary directory it removes, and never touches your files.

```bash
cargo build --release --bin kaseifu-bench
./target/release/kaseifu-bench perf --generations 5
./target/release/kaseifu-bench perf --generations 5 --reuse-session --bleed
./target/release/kaseifu-bench perf --video ~/Movies/clip.mov
```

`cleanup` is a dry run by default. Nothing in the harness deletes a corpus, a
scatter or an index without the flag that asks for it.
