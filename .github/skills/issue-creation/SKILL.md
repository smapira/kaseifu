---
name: issue-creation
description: Write and file a GitHub issue in smapira/kaseifu so the next reader can reproduce the problem and start from a decision instead of a guess. Use when asked to create, split or refine an issue, when a change needs an owner decision, or when a measurement turns up a follow-up that must not be lost.
---

# Writing an issue for kaseifu

An issue here is one decision or one change, with the evidence that justifies it.
It is read by the owner (who writes Japanese), by the next agent, and by whoever
picks it up after a month. Write so that all three can act without asking what
the numbers meant.

## 1. Before you write

- **Search first.** `gh issue list --repo smapira/kaseifu --state all --search "<words>"`
  and read `documents/plans/dev/` for the decision already taken. A closed issue
  and its plan document are the record; do not reopen a settled question in a
  fresh issue.
- **One outcome per issue.** If the work needs independent owner decisions,
  either split them or list them as numbered questions the owner answers one at
  a time.
- **Measure before you choose a rule.** This repository decides retrieval rules
  from numbers, not from plausibility. If the issue exists to choose, say which
  command produces the measurement and where the record will go:
  `scripts/quality_baseline.sh --split dev|test` (labelled corpus, 24 synthetic
  documents), `scripts/spotlight_body_probe.sh` (isolated indexed volume).
- **Check whether it is a defect or a decision.** A wrong number is a bug with a
  fix; a rule that trades recall for precision is a decision with options.

## 2. The shape of the body

Every body has these parts, in this order. Small issues may drop a part; none
may drop the evidence.

| Part | What goes in it |
|---|---|
| 背景 (why) | The fact in the code today - file, function, limit - not a guess. What the user sees because of it. |
| 実測 (evidence) | Numbers **with denominators** (`8 / 10`, `0 / 1`), the command that produced them, and what they cannot tell you. If nothing is measured, say `未測定` and what would measure it. |
| 決めること (decisions) | Each open choice with its options, what each costs, and what stays out of scope. |
| 受け入れ案 (acceptance) | Given/When/Then, one per behaviour. Include the regression the change must not cause. |
| 参考 | Related issues, plan documents, skills, and the plan document the decision will be recorded in. |

A worked skeleton:

```markdown
## 背景

本文クエリは `<file>:<line>` で 20 語を AND で送る。短い文書では語彙のほぼ全部が
AND 条件になり、兄弟が 1 語多いだけで候補 0 件になる。

## 実測（`scripts/quality_baseline.sh`、2026-12-12）

| 分割 | 落ちた入力 | 内訳 |
|---|---|---|
| dev（10 入力）| 2 | 英語の逆方向 |

## 決めること

1. 語数上限を下げるか、0 件のときだけ問い直すか。

## 受け入れ案

- **Given** 兄弟が入力より 1 語多い **When** `discover` **Then** 兄弟のディレクトリが候補に入る。

## 参考

- #66（測定基盤）、`documents/plans/dev/20261212e-issue66-quality-measurement.md`
```

## 3. Evidence rules

- **Numbers carry their denominator.** `8 / 10`, never `80%` alone, and never a
  rate from one input.
- **Never paste what cannot be published:** TREC bodies or qrels
  (`.github/skills/trec-robust04-validation/SKILL.md`), a user's real paths or
  documents, credentials, API keys. Point at the synthetic fixture instead of
  pasting its text.
- **Name the measurement's limits:** sample size, machine, what the corpus does
  not represent, whether a difference is above the noise
  (`.github/skills/spotlight-body-query-measurement/SKILL.md` §5).
- **Rewriting a label to make a change look better is out of bounds.** If a
  fixture looks wrong, fix it in its own change, with the reason.

## 4. Titles

`<area>: <the symptom or the decision>`, lowercase, no trailing period.

- Areas in use: `discovery:`, `policy:`, `benchmark:`, `cli:`, `docs:`.
- State what is observed or what must be decided, not the fix:
  - `discovery: a short document whose sibling carries one extra word gets no candidate`
  - `discovery: decide whether Shift_JIS and other encodings are read as body text`

## 5. Filing

```bash
cat > /tmp/issue.md <<'MD'
...body...
MD
gh issue create --repo smapira/kaseifu --title 'discovery: ...' --body-file /tmp/issue.md
rm /tmp/issue.md
```

- Write the body to a file and hand that over; do not inline long markdown in a
  shell argument.
- There is no issue template; this skill is it.
- The repository has only the GitHub default labels (`bug`, `enhancement`,
  `documentation`, ...). Use one only when it is accurate; recent issues carry
  none.

## 6. After the work lands

- Comment on the issue with: the commit, what changed, the numbers before and
  after, the checks that ran, and what remains.
- Close with `--reason completed` only when the acceptance in §2 is met.
  Otherwise say what is still open.
- When the owner made the decision, write it to
  `documents/plans/dev/<date>-issue<N>-<topic>.md` as decision, date, who, and
  reason, so the body does not have to be re-read to know why.

## 7. When the owner must decide

- Ask **one question at a time**, and say how many there are in total.
- Each option gets a name, a recommendation with its evidence, what changes if it
  is chosen, and the words to reply with.
- Do not ask what the code, a plan document, or the repository's instructions
  already answer.
