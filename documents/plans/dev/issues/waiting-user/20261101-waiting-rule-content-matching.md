# Should a rule match what a file is *about*, not only its path? - done

- status: done (resolved 2026-12-01; the file stays in this folder because issue
  #16 links to this path)
- opened: 2026-11-01 (raised by issue [#13](https://github.com/smapira/kaseifu/issues/13))
- completed: 2026-12-01 - the file's own body shipped as issue
  [#41](https://github.com/smapira/kaseifu/issues/41), and sibling-file evidence
  is decided out of scope in
  `documents/plans/dev/20261201c-repo-policy-sibling-evidence.md`
- github: [#16](https://github.com/smapira/kaseifu/issues/16) (reported
  2026-11-01; it stays open as the decision record, and GitHub issues are
  canonical)
- milestone: M5 - user/external blockers (moved to none: the decision landed on
  2026-12-01, so what remains is repository records rather than a user blocker)
- next owner: none (the owner may close #16, or ask for the sibling question to
  be revisited under the four conditions in the decision record)
- blocker: none

## Resolution (2026-12-01)

Everything below this section is the 2026-11-01 assessment, kept as written.
It is not the plan that was followed, and its cost estimate no longer describes
what kaseifu does.

- **The body half shipped as #41** (2026-11-28): an opt-in per-rule field
  `match_text_contains` holding one literal, case-sensitive string, AND-ed with
  the path conditions, reading the candidate file's own text only - UTF-8
  plain text and Markdown, at most 1 MiB, a refused read is a non-match, one
  read per evaluation, no persistent cache, and no body or snippet in the
  report. Implementation: `src/repo_policy/mod.rs`; tests:
  `tests/v125_repo_policy_content_test.rs`. The body text of a PDF or an image
  is **not** read; that is out of scope in #41 and is tracked by #42.
- **The sibling half is decided no** (this record's successor,
  `20261201c-repo-policy-sibling-evidence.md`): a rule may use the path and the
  candidate file's own text, and may not read a sibling file or scan a
  directory. The reasons are that a sibling is a file the run does not own and
  the report cannot name, and that a false match would misroute a whole folder
  from a file the candidate carries no trace of.
- **Where the 2026-11-01 estimate was too pessimistic**: the option that
  shipped is opt-in and text-only, so a path-only policy still does zero I/O,
  and no PDF decode or OCR runs at all.
- **Where it was too optimistic**: "language" and "NFC" are not questions this
  field answers - the comparison is a byte-for-byte literal substring, so a
  needle has to be written the way the file spells it.

## The question

Issue #13 reported that the example rule could not express the real case from
#12: `content/cannabis-rescheduling-hearing-2026/brief.md` belongs to site
`thch-vape`, but the site appears nowhere in the path. Today that case is
expressed by naming the project in the rule
(`match_glob = "content/cannabis-rescheduling-hearing-2026/**"` with
`destination = "sites/thch-vape/content/"`), one rule per project/site pair.

Should a rule also be able to match the file's *content* (so a document that
names `thch-vape` is routed to that site without a per-project rule)?

## What that would cost (assessed, not built)

- `match_contains`/`match_glob` currently see only the relative path: cheap,
  deterministic, readable before a run, and testable without reading a file.
  Body matching would extract text (PDF decode, OCR for images) for every
  `organize` call in a governed repository, so a rule hit would stop being free
  of I/O and of the document pipeline.
- It would also need a decision on what "about" means (a substring? a whole
  word? NFC-folded? which languages?), on caching, and on how the report
  explains a hit that the path alone does not justify.
- Nothing in the current design blocks it: the seam is
  `Rule::matches(&self, relative: &str)`, and a second matcher could take a
  document excerpt without touching the plan layer.

## Recommendation

Keep path-only matching and the per-project rule. It is explicit, reviewable in
the committed file, and needs no extraction; a content matcher can be added
later as an opt-in rule field without breaking any existing policy. Reopen this
record if the answer is yes, and it becomes an implementation issue.
