# Issue #24 - how the standard-folder prior is presented

Status: implemented (2026-12-01). Scope: the *presentation* of the prior only.

- Issue: `smapira/kaseifu#24` ("discovery: prior 候補の提示（並び順・reason・Jev ペイロード）")
- Predecessor: #18 (the prior itself), #19 (path-shape terms)
- Out of scope (belongs to #23): path-shape coefficients, thresholds, scoring
  weights, Discovery ranking rules.

## 1. What the issue measured, and what could be moved

The prior is the operating system folder a file's type belongs in. It is
appended after the ranked candidates, with `origin: prior`, `score: 0.0`,
`evidence_count: 0`.

| Measured case (issue, build `96b946b`) | Candidates | Prior position | Answer |
|---|---|---|---|
| Unindexed PNG (`cbd-common-scale-5y.p…`) | 21 | last (`D21`) | `NONE` (confidence 0.150) |
| Unindexed ZIP (`routeflagsinc-corpora…`) | 1 | `D1` | `REVIEW` (confidence 0.77…) |

The scores never reach Jev: `DecisionCandidate` carries `id` / `path` /
`evidence_count` / `reasons` / `origin` only, because `from_normalized` does not
copy `CandidateDestination.score`. So only three things can be changed, and the
issue names them:

1. **Order** - where the prior sits relative to the ranked candidates.
2. **Reason wording** - `standard folder for pictures (prior)`.
3. **Presentation to Jev** - how the prior is described next to ordinary
   candidates.

## 2. The reproduction fixture

`tests/v136_prior_presentation_test.rs` builds the measured shape without an
index:

- target: `<sandbox>/inbox/chart-common-scale-5y.png` (unindexed: the stub
  search never returns it, so `target_indexed = Some(false)`);
- 20 competing directories `<sandbox>/albums/album-01 … album-20`, one similar
  picture each, all returned by the stub search;
- the prior: `<sandbox>/home/Pictures`, passed as an explicit standard-folder
  list so no test depends on the machine's own `~/Pictures`.

The fixture also asserts `target_indexed == Some(false)` (the discovery outcome
reports the target had no index entry), because "unindexed" is the property the
measured case turns on.

Observed candidate list (assertions in
`v131_the_unindexed_png_fixture_keeps_the_prior_last_with_its_id`):

```text
D1  …/albums/album-01  score 0.5429  evidence 1  origin spotlight
D2  …/albums/album-02  score 0.5429  evidence 1  origin spotlight
…
D20 …/albums/album-20  score 0.5429  evidence 1  origin spotlight
D21 …/home/Pictures    score 0.0000  evidence 0  origin prior
```

This is the same shape as the measured case: 21 candidates, the prior last, one
evidence-backed directory per competing folder. (The absolute score includes the
path-shape terms of the sandbox, which is why the fixture pins the *order*, the
ids and the prior's `0.0`, not the competitor score.)

The wire order of the criteria object is *not* the vector order: `criteria` is a
`BTreeMap<String, _>`, so the 21 ids serialize lexicographically. In the fixture
the prior (`D21`) is entry 13 of 22:

```text
D1, D10, D11, D12, D13, D14, D15, D16, D17, D18, D19, D2, D20, D21, D3, … D9, NONE
                                                ^^^ 14th of 22
```

That measurement is the basis for rejecting lever 1 below: moving the prior in
the vector renumbers ids, and it can only change the wire position by giving the
prior a *different* id, not by moving it where the model reads it.

## 3. The three levers, measured

Each variant below was produced by the same fixture and the same
`DecisionContext`; only the presentation differs. Request bytes are the
`serde_json` bytes of the `destination` request
(`classifier::jev::destination_request_bytes`).

| Variant | Prior position (vector / wire) | Prior description the classifier reads | Wire bytes |
|---|---|---|---|
| A. Current (before this change) | 21st / 14th of 22 | `Directory: <path> — 0 related file(s); evidence: standard folder for pictures (prior)` | 8036 |
| B. Prior first (renumbered) | 1st / 1st of 22 | identical to A | 8036 |
| C. Wording + presentation (**adopted**) | 21st / 14th of 22 | `Directory: <path> — standard folder for this file's type, offered from the file's extension rather than from the index; evidence: standard folder for pictures (type default for png)` | 8410 |

B was measured against the wording in A (it was a pure reordering); with the
adopted wording its description would be C's, so B differs from C only in the
prior's position and in the twenty ids it shifts.

ZIP-shaped case (prior is the only candidate): A = 665 bytes, C = 1039 bytes;
both keep the prior at `D1`, entry 0 of 2 - reordering costs nothing there,
because the prior is already first.

The byte difference is accounted for exactly by the two changed strings: prior
description +96 bytes, instructions +278 bytes, total +374 - which is what the
request grew by in both cases.

### Lever 1 (order): rejected

- **Cost, measured.** Making the prior first renumbers 20 of 21 ids in the PNG
  fixture (`D1…D20` become `D2…D21`, the prior becomes `D1`). Every recorded
  decision that names an id then points at another directory, and #23's
  calibration baseline (measured 2026-11-08 against the vector-tail
  presentation) would have to be retaken.
- **Benefit, not measurable offline.** The only observable change is the prior's
  position in the serialized criteria object (entry 0 instead of 13). Whether
  that shifts the classifier's answer cannot be measured here: this environment
  has no Jev key and no network, and inventing an answer would be exactly the
  kind of number this issue asks not to fabricate.
- A variant that keeps ids stable *and* moves the prior to the front would have
to change how `criteria` is serialized (order-preserving map) - a larger change
in the request shape for the same unmeasurable benefit. If a later issue wants
the prior first, it should change the ordering rule in one place and record the
id diff the way this document does.

What stays true either way: `D<n>` still names the n-th offered candidate, and
`--select` resolves a number to the same position (section 6).

### Lever 2 (reason wording): adopted

The reason is the one field that travels into both the classifier payload and the
`discover` listing, so it is where the misreading starts. `0 related file(s)`
reads as "the index looked here and found nothing"; the prior was never a search
result. `(prior)` is statistical jargon and does not say what the folder is.

| | Before | After |
|---|---|---|
| reason | `standard folder for pictures (prior)` | `standard folder for pictures (type default for png)` |

It keeps the folder name (which folder this is), drops the jargon, and names the
extension the folder answers for - the fact that separates "the operating system
puts PNGs here" from "the index found related files here".

### Lever 3 (presentation to Jev): adopted

Two changes, both additive to what the classifier reads:

- the prior's criteria description no longer states a related-file count it can
  never have, and says where it came from;
- one extra instruction sentence, appended **only** when the offered set contains
a prior (a request without a prior keeps the bare instructions byte-for-byte).

## 4. Presentation spec (what a later change must keep)

**Order rule.** The prior is appended after the ranked candidates and keeps the
last id (`D<candidates.len()>`); the ranked candidates keep `D1…Dn` exactly as
Discovery produced them. No reordering, no renumbering. (This is the pre-existing
#18 rule, deliberately unchanged - see lever 1 above.)

**Reason wording.** One reason, no path, ASCII:

```text
standard folder for <kind label> (type default for <extension>)
```

`<kind label>` is `UserDirKind::label()` (`documents`, `pictures`, `video`,
`audio`, `downloads`); `<extension>` is the target's extension, lowercased and
without a leading dot.

**What Jev sees.** The prior is one entry of `questions.destination.criteria`,
keyed by its `D<n>` id like every other choice:

```text
Directory: <path> — standard folder for this file's type, offered from the file's extension rather than from the index; evidence: standard folder for pictures (type default for png)
```

A ranked candidate keeps its historical description
(`Directory: <path> — <n> related file(s); evidence: …`), so the two are
distinguishable by their first clause alone. When at least one prior is offered,
the question instructions gain one sentence:

```text
One candidate may be the operating system's standard folder for this file's type:
it was offered because of the file's extension, not because the index found related
files, so its empty evidence says nothing about fit. Choose it when no other
candidate fits the file's subject.
```

The sentence neither forces the prior (a subject-matching directory still wins)
nor lets the classifier read `0 related files` as a bad match. That is what makes
both measured answers explainable from the payload alone:

- PNG case: 20 candidates each state `1 related file(s)`; the prior states it is
the type default with no index evidence. `NONE` and `D21` are both decisions
  about whether a subject-matching folder exists, and the payload says so.
- ZIP case: the only choice besides `NONE` is the type default, so `D1` (and the
`REVIEW` the issue observed) is a decision about that one folder.

## 5. `--format json` diff

`discover --format json` prints `Vec<CandidateDestination>`; the change is one
string inside `reasons` for the prior and nothing else:

```diff
   {
     "id": "D21",
     "path": "<home>/Pictures",
     "score": 0.0,
     "evidence_count": 0,
-    "reasons": ["standard folder for pictures (prior)"],
+    "reasons": ["standard folder for pictures (type default for png)"],
     "origin": "prior"
   }
```

The document stays additive: the same keys in the same order (`id`, `path`,
`score`, `evidence_count`, `reasons`, `origin`) for every candidate. `origin`
itself is #18's additive key and is still written for every candidate (a reader
that never learned about it ignores it; one that reads a pre-#18 document gets
`spotlight` back through `#[serde(default)]`). Verified by
`v131_discover_json_stays_additive_for_a_prior` (document shape) and
`v131_the_cli_offers_the_same_prior_in_discover_and_select_json` (real binary).

Observed with the real binary on the fixture (isolated `HOME`, fake `mdfind`):
21 candidates, `D1…D21`, the prior last:

```json
{"id": "D21", "path": "<home>/Pictures", "score": 0.0, "evidence_count": 0,
 "reasons": ["standard folder for pictures (type default for png)"], "origin": "prior"}
```

## 6. `--select` view

The interactive menu numbers rows and prints the id next to the number, so the
identifier a human answers with stays the id they see:

```text
Target: <sandbox>/inbox/chart-common-scale-5y.png
Candidates are discovered destinations; you choose (Jev is not consulted).

  1) D1  <sandbox>/albums/album-01  score 0.54  (1 related file)
  2) D2  <sandbox>/albums/album-02  score 0.54  (1 related file)
  …
 20) D20 <sandbox>/albums/album-20  score 0.54  (1 related file)
 21) D21 <sandbox>/home/Pictures   score 0.00  (type default, no index evidence)

q) cancel (nothing changes)
```

What changed here: row 21 said `(0 related files)` and now says `(type default,
no index evidence)` - the same distinction the classifier is given, in the
human-facing view. `organize --select`'s plan row changes the same way
(`Basis: D21 - <path> (score 0.00, type default, no index evidence; you
selected it)`). Answering `21` still selects the same directory (`Choose(20)` ->
`<home>/Pictures`), which is what
`v131_select_still_names_the_same_destinations` pins.

`organize <file> --select --format json` lists the same 21 ids and paths as
`discover --format json` (same pipeline, same append rule); the CLI test asserts
id/path/origin equality element by element.

## 7. Existing decisions that change

Enumerated, as the issue requires (no id, path, score, threshold or ranking
changed):

1. `reasons[0]` of a prior candidate: `standard folder for <kind> (prior)` ->
   `standard folder for <kind> (type default for <ext>)`. Visible in
   `discover` (text and `--format json`), in `classify`/`organize` explanations
   that print reasons, and in the Jev payload.
2. The classifier's description of a prior: `… — 0 related file(s); evidence: …`
   -> `… — standard folder for this file's type, offered from the file's
   extension rather than from the index; evidence: …`.
3. The `destination` question instructions: one extra sentence, only when a prior
   is in the offered set. Requests without a prior are unchanged.
4. `--select` menu row and plan basis for a prior: `(0 related files)` ->
   `(type default, no index evidence)`.
5. The `--explain` listing "Candidates sent to Jev": a prior prints
   `(standard folder for the file's type)` instead of `(0 related files)`.
6. `tests/v118_known_user_dirs_test.rs` pinned the old reason string and now pins
   the new one.

Not changed: candidate ids, order, paths, scores, `evidence_count`, `origin`,
the request shape, the `NONE` choice, thresholds and every scoring coefficient.
`documents/plans/dev/20261108-qa-issues-18-22.md` keeps its historical quote of
the pre-#24 reason (it records that run).

## 8. Tests added (`tests/v136_prior_presentation_test.rs`)

| Test | What it pins |
|---|---|
| `v131_the_unindexed_png_fixture_keeps_the_prior_last_with_its_id` | The reproduction fixture: `target_indexed == Some(false)`, ids `D1…D21`, order `album-01…album-20` then the prior, prior at `D21`, `origin: prior`, `score 0.0`, `evidence_count 0`, and the new reason verbatim. |
| `v131_the_prior_is_offered_as_the_type_default_not_as_empty_evidence` | What the classifier reads: the prior's criteria text names the file's type and that it is not index evidence, carries no related-file count, keeps its path; competitors keep `1 related file(s)`; the extra instruction sentence is present; `NONE` is still offered. |
| `v131_a_request_without_a_prior_gets_the_unchanged_instructions` | The extra sentence belongs to runs that offer a prior; without one the instructions are the historical string. |
| `v131_a_prior_that_is_the_only_candidate_is_d1` | The ZIP-shaped case: one candidate, `D1`, `origin: prior`, reason `standard folder for downloads (type default for zip)`, criteria `D1` + `NONE`. |
| `v131_select_still_names_the_same_destinations` | `--select` mapping: row 21 is `D21`, answering `21` selects the same directory, row 1 is still `D1`/`album-01`, and the menu no longer prints `0 related files` for the prior. |
| `v131_discover_json_stays_additive_for_a_prior` | `--format json` document shape: same keys in the same order per candidate, `origin` last, a pre-#18 document still deserializes (`spotlight` default), nothing removed or renamed. |
| `v131_the_cli_offers_the_same_prior_in_discover_and_select_json` | The same claims through the real binary with an isolated `HOME` and a stubbed `mdfind`: 21 candidates, prior at `D21`, and `organize --select --format json` listing identical ids/paths/origins; nothing moves and no journal is written. |

## 9. Reproduction

```bash
cargo test --all-features --test v136_prior_presentation_test
cargo test --all-features --test v118_known_user_dirs_test
```

To re-measure the payload by hand, build a `DecisionContext` from the fixture
candidates and print
`kaseifu::classifier::jev::destination_request_bytes(&context, "jev-latest")`;
the public helper exists for exactly this (it mirrors
`file_choice_request_bytes`).
