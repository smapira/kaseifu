# Jev pilot preflight (no API call)

Status: **implementation and offline preflight only**. No Jev request has been
made by this task; the live pilot has not run. The canonical checkout has a
configured `.env`; the Delta worktree does not. No key was read, copied,
printed, or committed.

Sections marked *historical* (the adapter-gap analysis and the dated
implementation records) describe how the current code was reached. The current
contract is "Task contract", "Body payload", "Reviewed preflight",
"Cost/telemetry gate", and "Pilot protocol after review".

## Credential and invocation

- Canonical checkout: `$HOME/OS/home/Codes/github.com/smapira/kaseifu`
  has `.env`; `KASEIFU_KEY_SOURCE=env ... kaseifu auth status` reports
  `API Key: Configured`, source `.env` (owner/agent report; secret not shown).
- Delta worktree `.env` is absent. Do not copy the canonical `.env` into the
  worktree and do not export the key into logs.
- Future pilot invocation: run the updated binary by absolute path while the
  current directory is the canonical checkout, so `dotenvy::from_path_iter(".env")`
  resolves the key; keep `KASEIFU_KEY_SOURCE=env`. The benchmark workspace stays
  at `~/Documents/kaseifu-benchmark`; no corpus data moves into the checkout.
- Never pass the key on the command line, print it, put it in a test fixture, or
  include it in a report.

## Task contract

Jev is used only as a **reranker over a fixed Spotlight top-20 candidate set**:

- one `choice` question per input;
- choices `C01`...`C20` plus the mandatory `NONE`;
- `state.target` contains the target filename, extension and type;
- each choice description contains only `File: <basename>`;
- with the explicit `--jev-include-body` opt-in, `state.target.body` also
  carries the target document's `<TEXT>` body (see the body payload section);
  without the flag the request is metadata-only and no document text is sent;
- never sent: candidate bodies, full paths, qrels, topic text/ids, ground
  truth, semantic signals, or credentials.

The default (metadata-only) request shape is:

```json
{
  "model": "jev-latest",
  "state": {
    "target": {
      "filename": "DOC-0001.txt",
      "extension": "txt",
      "type": "text/plain"
    }
  },
  "questions": {
    "candidate_file": {
      "type": "choice",
      "instructions": "Select the candidate file that is most likely to serve the same information need as the target file. Select NONE if none of the candidates is a good fit.",
      "criteria": {
        "C01": "File: DOC-0002.txt",
        "C02": "File: DOC-0003.txt",
        "C03": "File: DOC-0004.txt",
        "C04": "File: DOC-0005.txt",
        "C05": "File: DOC-0006.txt",
        "C06": "File: DOC-0007.txt",
        "C07": "File: DOC-0008.txt",
        "C08": "File: DOC-0009.txt",
        "C09": "File: DOC-0010.txt",
        "C10": "File: DOC-0011.txt",
        "C11": "File: DOC-0012.txt",
        "C12": "File: DOC-0013.txt",
        "C13": "File: DOC-0014.txt",
        "C14": "File: DOC-0015.txt",
        "C15": "File: DOC-0016.txt",
        "C16": "File: DOC-0017.txt",
        "C17": "File: DOC-0018.txt",
        "C18": "File: DOC-0019.txt",
        "C19": "File: DOC-0020.txt",
        "C20": "File: DOC-0021.txt",
        "NONE": "No suitable candidate file."
      }
    }
  }
}
```

The candidate ids are positional and must be mapped back to corpus document ids
outside the model. Candidate order is the Spotlight order; duplicate candidates
are removed before numbering. If Spotlight returns fewer than 20, use only the
returned choices; if it returns zero, make no request for that input.

### Body payload (`--jev-include-body`)

- The owner withdrew the metadata-only restriction and approved sending the
  target document body. The flag is the only way to add it; the default stays
  metadata-only so existing requests are byte-identical.
- Only the target document's body travels: the `<TEXT>...</TEXT>` content of
  the source SGML document, extracted case-insensitively in source order.
  Multiple closed sections are trimmed and joined with a blank line. Nothing
  outside those sections is sent (`<DOCNO>`, `<HEADLINE>` and surrounding markup
  are dropped); an unclosed trailing `<TEXT>` is ignored, so a document without
  a closed `<TEXT>` section stays a metadata-only request instead of sending
  wrapper markup, and the run reports how many requests carried no body.
- The body is decoded the same way the body-reading systems read the corpus:
  lossy UTF-8 (`read_corpus_text`), so invalid bytes appear as U+FFFD and the
  source file is never modified. It is not re-normalized beyond trimming.
- Candidate descriptions remain `File: <basename>`; candidate bodies, full
  paths, qrels and topic text are never added.
- The body is serialized into `state.target.body` of the same request struct,
  so the live wire bytes and the offline dry-run bytes stay identical (pinned
  by a byte-parity test).
- Body text is never logged or written to reports: terminal output carries
  counts and hashes only, `Debug` output is redacted to a character count, and
  the JSON dry-run summary is aggregate-only. Dry-run payload files do contain
  it, so the payload directory is created `0700` and every payload/manifest
  file `0600`.

### Reviewed preflight (`--jev-preflight`)

A dry run and a live run are two separate invocations. To make that safe, the
live run does not rebuild requests:

- `--jev-dry-run` writes a private `payloads-manifest.json` recording the model
  alias, `include_body`, the D2D manifest hash, the candidate-sidecar hash, and
  one `{source doc id, hashed payload file, bytes, sha256}` record per request.
- `--jev-live` requires `--jev-preflight <payloads-manifest.json>`. It refuses
  unless the model, payload mode, D2D manifest hash, sidecar hash, request set,
  and every payload file's size/sha256 match; a payload that no longer equals
  the current serializer's bytes is refused rather than sent.
- The adapter posts the reviewed bytes verbatim (`decide_file_choice_payload`);
  nothing is re-serialized at call time. Payload file names are a truncated
  sha256 of the source doc id, never the id itself, so a slash/colon id cannot
  escape the directory.
- Each dry run creates a unique `runs/jev-payloads-<tag>[-N]/` directory
  exclusively; a same-second rerun gets its own directory and never truncates
  an earlier reviewed payload. Existing payload directories met on the way are
  tightened to `0700`.
- `--format json` on the dry run prints one aggregate-only JSON object (counts,
  bytes, token upper bound, projected cost, model, mode, manifest/sidecar
  hashes). Source doc ids, paths, and payload text stay in the `0600` files.

## Adapter gap (historical — resolved)

Status: historical. The pre-implementation gap analysis is kept below for
context; every item is implemented in `src/classifier/jev.rs` (file-choice
question and instructions, optional `usage` parsing), `src/models/decision.rs`
(`from_file_choice`), and the benchmark runner.

At the time, `RealJevIntegration` could not send the shape above without a
change:

- `DecisionContext` target fields are private; `from_candidates` leaves the
  target empty and is intended for id-membership tests, not retrieval.
- `SystemOneRequest::from_context_with_privacy` hard-codes
  `DESTINATION_INSTRUCTIONS` ("Select the existing directory...") and
  `describe_candidate` ("Directory: ... — N related file(s)").
- `DESTINATION_QUESTION` is hard-coded to `destination`, and the response DTO
  reads only `answers`; the API's `usage` object is currently discarded.

Recommended minimal change (as proposed then; now implemented): add a
**file-choice mode** to the adapter, leaving the directory mode unchanged:

- `DecisionContext::from_file_choice(target_filename, extension, file_type, candidates)`
  with candidate `path` = basename and zero evidence; or a small `JevTask` enum
  carrying the question name/instructions/description policy;
- parameterize the question name and instructions while keeping
  `destination` as the default for existing callers;
- add `usage` to the response DTO (optional, for budget telemetry);
- tests for both modes, payload redaction (no full path/qrels; target body only
  when explicitly attached), and unchanged directory behavior. No live call in
  tests.

Alternative, not recommended: a benchmark-local HTTP client. It would duplicate
auth/error handling and diverge from the product adapter.

## Request and token estimate

Inputs: the existing 100 seed-42 entries. Candidate set: assumed 20 filenames
(actual Spotlight top-20 is not available while Spotlight is blocked). Filename
statistics from the condition-A scatter manifest: min 11, median 15, p95 20,
max 20 UTF-8 bytes (all `.txt`).

Using the compact JSON above with 20 synthetic candidate filenames:

| measure | per request | 100 requests |
|---|---:|---:|
| compact JSON bytes (mean) | 966.3 | 96,630 |
| compact JSON bytes (worst, max filename x20) | 1,067 | 106,700 |
| token upper bound (1 token/byte) | 1,067 | 106,700 |
| token estimate (bytes/4, heuristic) | 267 | 26,675 |

These are **structural** numbers, not actual Spotlight candidates. The project
has no Jev tokenizer contract, so the byte count is used as a conservative
token upper bound for a byte-level tokenizer; the actual count may be lower.
The request count is at most 100 (one per input, zero requests for empty
candidate sets).

Price: **$0.042 per 1M input tokens; output tokens are free** ([TypeSafe
pricing](https://help.typesafe.ai/articles/5187202169-how-much-does-jev-cost),
[model limits](https://docs.typesafe.ai/models), checked 2026-11-26). Therefore:

- 100-input upper bound: 106,700 tokens = **$0.00448**;
- 100-input mean/byte estimate: 96,630 tokens = **$0.00406**;
- 100-input bytes/4 estimate: **$0.00101** (mean) to **$0.00112** (worst);
- full 15,940-input upper bound at the same per-request size: 17,007,980
  tokens = **$0.714**; mean bytes/4 estimate = **$0.162**.

Context limits are 64k tokens per request and 32k per question; a ~1 KB
metadata-only request is far below both. The pilot is serial and makes exactly
one HTTP attempt per eligible input, with no retries. Nothing is capped: the
request count, payload bytes, reported tokens and the projected/actual cost are
recorded and printed. These numbers are the metadata-only envelope; with
`--jev-include-body` each request grows by the target `<TEXT>` body, so read the
dry-run byte count before a live run instead of reusing the table.

## Cost/telemetry gate

The preflight contract is:

1. the file-choice payload contract above: metadata-only by default, target
   body only under `--jev-include-body`;
2. the real Spotlight top-20 candidate source (not BM25/TF-IDF output);
3. serial execution, one attempt per eligible input, no retries; stop
   immediately on the first authentication, API, server, invalid-response, or
   configuration error, and after 3 consecutive transport failures;
4. no hard request, token, or spend cap (the owner withdrew the earlier
   100-request / 1,000,000-token / $0.042 limit);
5. report the request count, payload bytes, the byte-based token upper bound,
   the API-reported input tokens when available, and both the projected and the
   reported-token cost. The manifest never expands or drops the input set:
   exactly the eligible manifest inputs are attempted.

## Privacy and license

The owner confirmed that the NIST license permits this limited external use and
approved the payload, including the target document body behind
`--jev-include-body`. Sent without the flag: target filename/extension/type and
up to 20 candidate filenames (docnos). With the flag: the same, plus the target
document's `<TEXT>` body. Not sent in either mode: candidate bodies, full
paths, qrels, topics, ground-truth ids, semantic signals, or credentials. The
body is sent only because the owner explicitly approved it; do not enable the
flag in a run the owner has not approved.

## Methodological limits

Jev is a choice classifier, not a 100-candidate ranker. Its probabilities rank
only the offered 20 candidates plus NONE. Therefore:

- recall@K for K <= 20 is the fraction of inputs whose ground truth intersects
  the first K candidates by probability;
- recall@K for K > 20 is identical to recall@20, not comparable to BM25/TF-IDF
  runs with 100 candidates;
- `NONE` is a no-result decision, not an error;
- filename-only input is weaker than body-text systems and may be confounded by
docno prefixes/collections; the metadata-only default inherits that limit, and
`--jev-include-body` is the mode that gives Jev the target's own content (still
without any candidate body). Report which mode a run used.

## Pilot protocol after review

1. Repair/verify Spotlight and generate the fixed top-20 candidate sidecar for
the 100 inputs (read-only over the corpus).
2. Build payloads offline, record byte counts and a payload hash, and review a
   synthetic/redacted sample. No HTTP. Decide the payload mode
   (`--jev-include-body`) before the first call and keep it fixed for the run:
   the private `preflight:` path the dry run prints is what the live run takes.
3. Confirm auth from the canonical `.env`, without displaying it.
4. Run the eligible inputs serially with `--jev-preflight <payloads-manifest.json>`:
   exactly one attempt per input, no retries, a 15 s timeout, and no hard cap.
   The run refuses on any model/mode/manifest/sidecar/payload mismatch. Stop on
   the first authentication/API/server error, or after 3 consecutive transport
   failures.
5. Record only aggregate/choice/probability/usage data; keep payloads and
   per-document candidates outside Git.
6. Evaluate and report recall@1/5/10/20, NONE rate, coverage, latency, and actual
   usage/cost; do not report K>20 as a 100-candidate comparison.

## Acceptance criteria (BDD)

- Given the canonical `.env`, when auth is checked, then the key is reported
  configured and no key value appears in output.
- Given the 100 inputs and a 20-candidate sidecar, when payloads are built
  without `--jev-include-body`, then each request contains only target
  filename/extension/type and candidate filenames, has <=21 choices including
  NONE, and no body/path/qrels.
- Given the same inputs with `--jev-include-body`, when payloads are built,
  then only the target document's `<TEXT>` body is added, no candidate body,
  full path or qrels appears, and the dry-run bytes equal the live wire bytes.
- Given the same candidate set, when payloads are rebuilt, then the byte count,
  candidate order, payload hash, and payload mode are identical, and a
  same-second rebuild gets a distinct private payload directory.
- Given a reviewed preflight, when the live run starts with a different model,
  payload mode, D2D manifest, candidate sidecar, or payload bytes, then it
  refuses before any request; with a matching preflight it sends exactly the
  reviewed bytes.
- Given `--format json` on a dry run, when it finishes, then stdout is one JSON
  object with no source doc ids, private paths, or payload text.
- Given a zero-candidate input, when the pilot starts, then no request is made
  for it.
- Given a 401/403, when a call fails, then the run stops and reports the failure
  without printing credentials; a large request count or token total never stops
  the run by itself.
- Given successful responses, when evaluated, then every choice is one of the
  offered ids or NONE, probabilities are recorded, and K>20 is never reported
  as a 100-candidate metric.

## Implementation record (2026-11-26, offline only — historical)

The adapter file-choice extension is implemented and verified; no live call
exists yet:

- `DecisionContext::from_file_choice` (positional `C01`... ids, basenames
  only, zero evidence, no signals) in `src/models/decision.rs`;
- `SystemOneRequest::from_file_choice` + `file_choice_payload_value`
  (question `candidate_file`, `File: <basename>` criteria plus `NONE`, empty
  signals) and optional `usage` parsing in `src/classifier/jev.rs`;
  the directory request path is unchanged (covered by test);
- `System::Jev` (`jev-file-choice-rerank`, Spotlight gate required) and
  `predict_jev_rerank` (probability ranking with Spotlight-order tiebreak,
  `NONE` as no-result with full `candidate_count`, unknown choice/key errors,
  20-candidate cap) in `src/benchmark/systems.rs`; the recorded information
  source now depends on the payload mode (`jev_information_source`).
- `evaluate_with_jev_hooks` (Jev requires hooks; unready gate refuses before
  any rerank call) and `jev_dry_run_payloads` (exclusive private payload dir +
  `payloads-manifest.json` with the model alias, payload mode, D2D manifest
  hash, candidate-sidecar hash, byte counts, payload sha256 records, and the
  projected cost) in `src/benchmark/run.rs`;
- `run --system jev --jev-candidates <sidecar> --jev-dry-run` in
  `src/benchmark/cli.rs`; without `--jev-dry-run` or `--jev-live` the command
  refuses instead of calling, and `--jev-live` additionally requires
  `--jev-preflight`.
- Tests: adapter, CLI, and integration tests
  (`tests/v016_trec_jev_file_choice_test.rs`) cover the golden payload,
  redaction (no candidate body/paths/qrels/ground-truth), determinism, choice
  mapping, and refusals. `cargo test --all-targets --all-features` passes 1187
  tests (0 failed, 5 ignored) as of 2026-11-27.
- Real-workspace check: `run --system jev --jev-dry-run` on cond-A is
  refused by `check-index` (content probes still miss) with no payload dir
  and no API call, as designed.

Remaining before any live call: a ready Spotlight gate, a real Spotlight
top-20 sidecar, and a payload dry-run on that sidecar. The payload (metadata-only
by default, target body under `--jev-include-body`) and the owner's permission
are recorded above; the implementation makes no retries and applies no caps.

## Live implementation record (2026-11-26, code only, no live call — historical)

The explicit opt-in live path is implemented behind `--jev-live`:

- `RealJevIntegration::decide_file_choice_payload` posts the reviewed bytes
  verbatim; `decide_file_choice` (context → bytes) is only the convenience
  wrapper. `FileChoiceAnswer` carries the choice, probabilities, and reported
  input tokens. The pilot does not retry.
- `load_jev_preflight` in `src/benchmark/run.rs` verifies model, payload mode,
  D2D manifest hash, sidecar hash, request set, and every payload file's
  size/sha256 before returning the reviewed inputs; `evaluate_jev_live` sends
  those inputs and never rebuilds a request.
- `evaluate_jev_live` makes exactly one serial attempt for each eligible
  manifest input, stops immediately on authentication, API, server,
  configuration, or invalid-response errors, and stops after 3 consecutive
  transport failures. Transport failures degrade to no-result rows with the
  full offered count; model `NONE` is a decision; aggregate stats land in
  `diagnostics.jev_live` (old reports still parse).
- `run --system jev --jev-candidates <spotlight-sidecar> --jev-live
  --jev-preflight <payloads-manifest.json>` in `src/benchmark/cli.rs` refuses
  unless the Spotlight gate passed, the sidecar `system` is exactly
  `spotlight`, the reviewed preflight matches, and a key resolves. It resolves
  credentials from the process environment or checkout-local `.env` (run with
  the canonical checkout as working directory and the Delta binary by absolute
  path; never copy `.env`). The key is never printed, stored, or logged;
  per-call lines carry only the payload SHA prefix and outcome class; aggregate
  stats (requests/attempts/failed/none/requests without body/reported
  tokens/upper bound/projected and reported cost) print at the end alongside
  the normal run report, JSON, CSV, and candidate sidecar (workspace-local,
  never Git).
- The mock-server adapter test proves the reviewed bytes travel verbatim and
  the key travels in the auth header, never the body; tests pin wire/preflight
  byte parity, preflight mismatches, one attempt per input, stop-after-three
  failures, uncapped token aggregation, and degraded-result behavior with
  stubbed transport.

- Real-workspace check: `run --system jev ... --jev-live` on cond-A is
refused by `check-index` (content probes still miss) before any key,
sidecar, or network access, with no workspace writes.
- Current verification (2026-11-27): `cargo test --test
  v016_trec_jev_file_choice_test` passes 30 tests; `cargo fmt --all --check`
  and `cargo clippy --all-targets --all-features -- -D warnings` are clean;
  `cargo test --all-targets --all-features` passes 1187 tests (0 failed,
  5 ignored).

Live pilot invocation (only after the gate passes and the real Spotlight
top-20 sidecar exists): from the canonical checkout directory, run the
Delta-built binary by absolute path with `--system jev --jev-candidates
<real-spotlight-sidecar> --jev-preflight <payloads-manifest.json> --jev-live`
(the path the matching dry run printed on its `preflight:` line); confirm the
preflight line (100 requests, ~96 KB upper bound, ~$0.004) before the calls
proceed.

## Follow-up review resolutions (2026-11-26, all tested, no live call)

- **Byte parity and reviewed bytes**: the live body and the preflight
  hash/size share one serialization, `file_choice_request_bytes` (struct
  order, not the order-normalized `Value` map). The dry run writes those bytes
  to a private file; `--jev-live` loads them through `load_jev_preflight`
  (model/mode/manifest/sidecar/size/sha256 checks, equal to the current
  serializer) and `decide_file_choice_payload` posts them verbatim. The
  mock-wire test asserts the captured body equals the reviewed file with a
  non-default model, and an integration test asserts dry-run file == preflight
  bytes == wire body with matching SHA-256 records.
- **Model alias**: `resolve_jev_model` (process env → checkout `.env` →
  user TOML → built-in default) reads no credential and never touches
  the Keychain. Dry-run and live both use it; live additionally refuses
  on drift vs the fully resolved model. A non-default `jev-1.14.0`
  alias is covered by the wire test.
- **No retries**: the pilot makes exactly one HTTP attempt per input, so
  attempts always equal requests. A 4-input test pins calls == requests == 4;
  the fatal server-error stop trips after 1 call, and the transport-failure stop
  after 3 consecutive calls. Request and token totals are recorded, never
  capped.
- **Choice-first ranking**: a non-NONE choice is the top-1 answer
  (`doc_id` == `candidates[0]` == choice mapping); the rest follow
  probability descending with Spotlight-order tiebreak. `hit@1` therefore
  equals `recall@1` whenever candidate K >= 1, pinned by an
  evaluate-level test with a deliberately disagreeing distribution.

## Body payload change (2026-11-27, code and tests only, no live call)

The owner approved sending the target document body and withdrew the request,
token and spend caps. Implemented without a live call:

- `DecisionContext::with_target_body` carries the body; it starts absent, so the
  directory decision path and every existing caller stay metadata-only.
- `TargetDto` serializes `state.target.body` only when a body is attached; the
  file-choice request, the offline dry-run and the live wire bytes share that
  one serialization.
- `trec_text_body` / `corpus_document_body` in `src/benchmark/systems.rs`
  extract only `<TEXT>` sections (case-insensitive, source order, multiple
  sections joined by a blank line); a document without a closed `<TEXT>`
  section stays metadata-only.
- `--jev-include-body` opts in for `--jev-dry-run` and `--jev-live`; the
  preflight manifest records `include_body` and per-payload `body_included`, the
  live stats record `inputs_without_body`, `token_upper_bound`,
  `estimated_spend_usd` and `reported_spend_usd`, and the report's information
  source names the actual payload mode.
- The hard caps are removed (`JevLiveCaps`, the 100-request / 1,000,000-token
  limits and the token stop). Serial execution, one attempt per input, no
  retries, and the error/transport stops are unchanged.
- Dry-run artifacts are private: unique directory per run (`0700`, exclusive
  create, `-2`, `-3`, ... on a same-second collision), files created
  exclusively as `0600`, and payload files named by a truncated sha256 of the
  source doc id rather than the id.
- `--format json` prints one aggregate-only object (no source ids, paths, or
  payload text); `Debug` for `DecisionContext`/`JevLiveInput` is redacted to
  counts and lengths.
- Tests pin body extraction (including lossy UTF-8 → U+FFFD), `state.target.body`
  serialization, dry-run == wire byte parity with the body, exclusion of
  candidate bodies/full paths/qrels, the metadata-only default, the
  no-`<TEXT>` fallback, preflight mismatch refusals, exact reviewed-byte reuse,
  unique same-second directories, hashed/duplicate doc ids, aggregate-only
  JSON, Debug redaction, uncapped request/token aggregation, and the unchanged
  failure semantics.

## Current decision

**Do not call Jev yet.** The code path exists and refuses safely, but the
Spotlight candidate source (gate still unready) and the reviewed payload
preflight on the real sidecar are pending. A live run without a matching
`--jev-preflight` is refused. No live call has been made by this task.
