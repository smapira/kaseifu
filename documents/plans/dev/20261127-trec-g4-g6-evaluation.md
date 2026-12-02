# TREC Robust04 G4/G6 and A-D evaluation plan

- Created: 2026-11-27
- Inputs: `documents/plans/user/20261125.md` section 7, the approved Phase 1 ingest, and the owner's expanded scope (Spotlight/scatter/evaluation/Jev/publication preparation).
- This plan is serial after Phase 1: no evaluation work starts until the ingest, DOCNO inventory, qrels coverage and `validate` gate pass.
- Boundaries that do not move: original archives read-only; no NIST corpus, derived document text, qrels, per-document docno/prediction files in Git or GitHub; feature branch/PR only, no `main` push/merge, tag, release or Homebrew update without a separate decision; no secrets in logs or commits.

## 1. G4: candidate recall@K

### Behaviour

- Every system returns a deterministic ranked candidate list in addition to its top-1 pick.
- `Prediction` gains `candidates: Vec<String>` (top `min(K, candidate_count)` doc ids, input excluded) and the run stores them outside Git under `runs/`.
- Per input, `recall_at_k = 1` when at least one qrels-positive document is in the top K candidates, else 0; aggregate is the mean over evaluated inputs.
- Reported K set: 1, 5, 10, 20, 50, 100 (configurable `--candidate-k`, default 100). `hit@1` remains unchanged and must equal `recall_at_1` for deterministic systems.
- Random has one draw; its candidate list is that one document, so recall@K equals hit@1 for every K. This is recorded, not hidden.
- Candidate ids are stored per run, never committed; the JSON summary published to Git contains aggregate metrics only.

### Candidate sets and information sources (recorded in every report)

| System | Candidate set | Query/content used |
|---|---|---|
| random | one seeded corpus draw, input excluded | none |
| bm25 | every corpus document with a positive BM25 score, top K | input body text and corpus body text |
| tfidf | every corpus document with a positive cosine score, top K | input body text and corpus body text |
| spotlight | `mdfind -onlyin <condition root>` hits, corpus-scoped, in Spotlight order, top K | input body terms as the query; Spotlight full-text/metadata index |
| kaseifu | corpus-scoped Spotlight hits ranked by the existing Discovery document score, top K | input file name + metadata terms (the product query rule when this plan was written; since 2026-12-02 the product searches the document body first and falls back to these terms); Spotlight candidate search |
| jev | fixed candidate set supplied to the API (see section 3), top K by API probability | input file name/metadata + candidate file names; with `--jev-include-body` also the target document body only (no candidate body) |

### Acceptance scenarios

| # | Scenario | Expected |
|---|---|---|
| G4-1 | BM25/TF-IDF/kaseifu/Spotlight ranked longer than K | only top K ids stored, order deterministic, input excluded |
| G4-2 | Ground truth intersects at rank 3 | recall@1=0, recall@5=1, recall@10=1 |
| G4-3 | No candidates | recall@K=0 for all K, candidate_count=0, denominator unchanged |
| G4-4 | Random | candidate list length 1 and recall@K = hit@1 |
| G4-5 | Same seed/condition | byte-identical candidate files and metrics |
| G4-6 | Published summary | aggregate only; no doc ids, corpus text or qrels rows |

## 2. G6: additional systems

### TF-IDF

- In-memory TF-IDF over corpus bodies, mirroring the existing BM25 tokenizer; query = input body tokens; cosine similarity; deterministic tie-break by doc id.
- Same memory guard as BM25 (`--bm25-max-docs` reused or a dedicated flag), measured externally; if full-corpus indexing exceeds the budget, stop and report before the pilot.

### Standalone Spotlight

- Use the existing `ScopedSearch` with `-onlyin` and the timeout; query = body terms of the input document (deterministic top-N term selection), not the file-name and metadata terms kaseifu built its query from then, so the system is a content-retrieval baseline.
- Rank = `mdfind` order; document that Spotlight does not publish a numeric relevance score and that ordering is the system's output.
- Corpus scoping and normalization checks are identical to the existing search boundary.

### Jev

- Reuse the existing `RealJevIntegration` contract; do not reimplement HTTP.
- Exactly one request attempt per eligible input, serial, with no retries.
- Request fields (reviewed before any call): target file name, extension, file type; candidate ids and candidate file names; no full paths beyond the condition root, no user paths, no qrels/ground-truth fields, no secrets. The explicit `--jev-include-body` opt-in adds `state.target.body` with only the target document's `<TEXT>` body (owner-approved); candidate bodies and other documents' text are never added. Without the flag the request is metadata-only.
- Candidate set: fixed top-N (default 20) of the **Spotlight** candidate list for that input, so the API is a reranker over a documented candidate set, not an independent retrieval system.
- Token/cost preflight: offline measurement of the payload bytes and request count for the frozen inputs before the first call; show request count, bytes, token upper bound, and projected cost. No hard request/token/spend cap applies (the owner withdrew the earlier 100-request / 1,000,000-token / $0.042 limit); the run reports projected and reported-token cost.
- Execution: serial, exactly one attempt per eligible input, no retries; stop on the first authentication/API/server error, on an invalid-response or configuration error, or after 3 consecutive transport failures, and report. The live run takes the reviewed `payloads-manifest.json` from the dry run (`--jev-preflight`) and refuses on any model/mode/D2D-manifest/sidecar/payload mismatch, then sends exactly the reviewed bytes.

## 3. A-D evaluation matrix

- Corpus: full 528,155-document ingest, fixed for every condition.
- Inputs: frozen D2D manifest, seed 42, `--max-inputs 100` for the pilot; same manifest copied into each condition workspace.
- Conditions: A docno+flat, B docno+uniform/100, C opaque+flat, D opaque+uniform/100; every condition keeps `.txt` and fixed mtime.
- Per condition: `verify-scatter` -> `check-index --samples 5` -> `random`, `bm25`, `tfidf`, `spotlight`, `kaseifu`, `jev` runs.
- Sequence: condition A first (pilot gate), then B/C/D only after A's index, results and failure modes are reviewed.
- G5: record BM25/TF-IDF index build time and peak memory with an external `/usr/bin/time -l`; do not claim full-corpus feasibility before measuring.
- Consistency checks: `random` and body-based systems must be invariant to A/C and B/D name changes; a mismatch means the input set or corpus differs, not a retrieval effect.
- Stop conditions: `check-index` not ready, timeout/empty-term dominated results, memory/index build outside budget, candidate files inconsistent, or any corpus mutation.

## 4. Publication preparation

- Branch/PR contains: code, synthetic tests, plan documents, aggregate result tables (Hit@1, coverage, recall@K, latency distributions, candidate counts, index build time/memory) and limitations.
- Never contains: TREC text, derived corpus files, qrels rows, per-document docno lists, per-input predictions, manifests with qrels-derived ids, API keys or `.env` contents.
- PR text states: qrels-derived D2D proxy, not human D2D judgement; unjudged is not negative; different information sources; Spotlight ordering caveat; Jev candidate-set caveat; pilot size and seed.
- No `main` push/merge, tag, release or Homebrew tap update without a separate owner decision.

## 5. Gates and owner decisions

1. Phase 1 ingest counts/coverage/validate/permissions pass.
2. G4/G6 unit and integration tests plus `scripts/quality_check.sh` pass.
3. Pilot index gate for condition A passes.
4. Jev field/token/cost review before the first API call.
5. Pilot (100 inputs) results reviewed before any scale-up.
6. Publication diff reviewed for NIST-derived data before the branch/PR.
