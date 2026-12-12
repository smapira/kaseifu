# Quality baseline corpus (issue #66)

Synthetic, labelled, and public on purpose: a third party must be able to run
`scripts/quality_baseline.sh` and get the same numbers (plan:
`documents/plans/dev/20261212e-issue66-quality-measurement.md`).

## What is here

| Path | What it is |
|---|---|
| `docs/<topic>-<role>.txt` | 24 documents: 8 topics, each with `target`, `sibling` and `unrelated`. All text is invented or a neutral domain word - no real person, organisation, path or TREC text. |
| `qrels.txt` | The labels, in TREC qrels form (`topic 0 docid 1`). Target and sibling share a topic; `unrelated` shares none. |
| `qrels-dev.txt` / `qrels-test.txt` | The same labels split by topic: dev = topics 1-5, test = topics 6-8. The topics are disjoint. |
| `policy/` | The policy recall matrix: `.kaseifu.toml` (3 rules) and 10 files whose expected match is listed in `tests/v144_quality_policy_recall_test.rs`. |

## Rules that keep the numbers meaningful

1. **Write the labels before the change.** `qrels.txt` and the policy expectations
   are the ground truth; a rule change is measured against them, never the other
   way round. If a label looks wrong, fix it in a commit of its own, with the
   reason, before measuring anything.
2. **Do not tune on the test split.** Build and debug on `dev`, then open `test`
   once per change. Adjusting a rule after seeing `test` turns the number into a
   memory of that rule.
3. **Keep the shape of the languages.** English, Russian and Arabic queries are
   ANDed, so their siblings carry every term the target yields and differ only by
   extra words; Han and Katakana bodies are ORed, so their siblings may share a
   subset. A sibling that repeats nothing measures nothing, and a sibling that
   repeats everything measures only the fixture.
4. **Formats are measured outside the bench.** `kaseifu-bench scatter` fixes every
   scattered document's extension to `.txt`, so a PDF or a Shift_JIS file would be
   read as plain-text bytes. `scripts/quality_baseline.sh` therefore measures the
   four format topics through the product's own `discover`.

## Measured baseline

`main` at `4cd4a19`, 2026-12-12: dev hit@1 8/10, recall@5 8/10, coverage 0.800,
2/10 inputs with no candidate; test hit@1 2/6, recall@5 2/6; policy recall 10/10;
format topics 4/4. The gate is "not worse": re-run and compare both splits.
