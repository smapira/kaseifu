# Sibling-file evidence for repository policy rules: decided no (#16)

Last updated: 2026-12-01. Status: decided; no code change.

Issue: [#16](https://github.com/smapira/kaseifu/issues/16), which stays open as
the decision record (GitHub issues are canonical; this file is the repository
side of the same decision). Shipped neighbour: [#41](https://github.com/smapira/kaseifu/issues/41),
the candidate file's own body. Not decided here: media extraction
([#42](https://github.com/smapira/kaseifu/issues/42)).

Earlier local record, kept as written: `issues/waiting-user/20261101-waiting-rule-content-matching.md`

## 1. The question

A repository policy (`.kaseifu.toml`) states placement rules. A rule matches a
workspace-relative path and names a destination. The motivating case from #12:
`content/cannabis-rescheduling-hearing-2026/brief.md` belongs to site
`thch-vape`, and the site name appears nowhere in the path.

#16 asked two things: whether a rule may use the file's *body* as evidence, and
whether it may use a *sibling file*. The first is answered and shipped (#41).
The second is open, and this record answers it: **no**. A rule may use the path
and the candidate file's own text, and nothing else.

## 2. What a rule may use as evidence today

Everything below is the shipped behaviour, in `src/repo_policy/mod.rs`:

| Field | Evidence | Cost |
|---|---|---|
| `match_glob` (required) | the whole path relative to the policy root | no I/O |
| `match_contains` (optional) | substrings of that same relative path, never the body | no I/O |
| `match_text_contains` (optional, #41) | the candidate file's own text, one literal string | at most one read of the candidate file, only after that rule's path conditions hold |

A rule hit decides the file on its own: Discovery and Jev are not consulted, the
report shows the rule label, its pattern, the resolved destination and the
author's `reason`, and the journal records `rule:<label>`.

## 3. The three options

**(a) No sibling evidence.** Path plus the candidate's own body. The evidence set
is exactly: the committed policy text, the path, and (when a rule opts in) the
bytes of the file being decided.

**(b) One well-known sibling name.** A rule may also read one file with a fixed
name in the candidate's own directory (the shape that suggested itself in #16: a
same-directory `README` or manifest), with the same reader as #41: opt-in per
rule, UTF-8 text only, 1 MiB cap, a refused read is a non-match.

**(c) General sibling scanning.** Any file in the candidate's directory (or its
folder chain) may serve as evidence, selected by a name glob and/or a list of
needles, first match wins.

## 4. How they compare

| | (a) path + own body | (b) one well-known sibling | (c) general scanning |
|---|---|---|---|
| I/O per rule evaluation | none; at most one read of the candidate when a rule opts in | one extra open per opted-in rule, of a file the run does not otherwise touch | a directory listing plus up to one read per candidate sibling, per opted-in rule |
| Determinism | a function of the policy text, the path and (opt-in) the candidate's bytes | also a function of another file's presence, name and bytes, which can change without the candidate or the policy changing | also a function of which siblings exist, their names and their order |
| Explanation in the report | a path hit needs none; a body hit is explained by the `reason` the author wrote | the report cannot name the sibling (the `reason` is free text, not evidence), so the output would state a conclusion whose evidence it never shows | the same gap, with one line of output standing for an unknown set of files |
| Cost of one false match | one file; the phrase and the file are visible together, the dry run shows it, `undo` reverses it | every file in the folder: a stale or template `README` misroutes the whole project, and the candidate itself carries no trace of why | every file in the folder, for a trigger the author cannot even enumerate |

Two facts about the code make the I/O column matter more than it may look.

- Policy evaluation runs per candidate file (`operations::organize::rule_hit`),
  so with K opted-in rules a body or sibling read costs up to K opens per file.
  `LocalRuleText` memoises only inside one evaluation, i.e. for one file; no
  text is shared across a workspace, and sharing would need the persistent
  cache that #41 excluded.
- The report and the journal have no field for "which other file made this
  decision". #41 deliberately excluded a matched-text key, and the JSON `rule`
  object is pinned to `name`, `match_glob`, `destination`, `reason` (asserted in
  `tests/v125_repo_policy_content_test.rs`). A sibling hit would therefore be
  unexplainable in the place people look, unless that decision is reopened.

## 5. Why (b) and (c) lose

1. **The benefit is narrower than it looks.** Sibling evidence buys one thing:
   the site declaration can live inside the project folder, written by whoever
   creates the folder, instead of in the committed policy. Everywhere the
   folder is created or reviewed by the same people who review the policy, a
   four-line `match_glob` rule states the same thing, is greppable, and is
   visible in the diff that adds it.
2. **It does not remove the failure that motivated #16; it adds a worse one.**
   #16's stated risk is that a project without a rule falls silently to the
   classifier. Sibling evidence leaves that path in place (a folder without the
   well-known sibling still falls through) and adds a second silent path: the
   declaration is visibly present in the tree, yet the tool cannot see it
   because the sibling is missing, unreadable, over 1 MiB, not UTF-8, or spelled
   with a different case on a different filesystem. A person debugging that
   needs the tool's sibling-name list, extension list, size cap and encoding
   rule in their head - precisely the contract #41 had to write down.
3. **It leaves the decision unreconstructable.** Today a wrong destination can be
   traced to a rule and a reason that the report prints. A sibling-driven hit
   would print a rule whose stated evidence lives in a file the output does not
   name, so review and `undo` cannot ask "on what grounds?".
4. **The blast radius is a folder, not a file.** A false positive on the
   candidate's own body is bounded to that file, visible in the dry run, and
   reversible in one `undo`. A stale `README` (the project was reassigned to
   another site, or the file was copied from a template) misroutes every file in
   the folder, including files whose own text contradicts the sibling.
5. **General scanning (c) is repository-wide scanning one folder at a time.**
   #41 already put repository-wide body scanning out of scope for the same
   reasons; (c) needs an ordering rule, a name glob and a per-folder cache to
   stay finite, and it inherits every problem in 2-4 with a larger multiplier.
6. **There is no sibling-name convention to reuse.** Nothing in the product
   reads a `README` or a project manifest today (the only "manifest" in the tree
   is the benchmark scatter manifest), so (b) would introduce a new convention
   that authors must be taught, including its case rules and its interaction
   with a rule that also matches the candidate's own body.

## 6. Decision

A repository policy rule may use the workspace-relative path (`match_glob`,
`match_contains`) and the candidate file's own text (`match_text_contains`,
opt-in). It may not use a sibling file, a directory listing, or any other file
in the repository. #16's "or a sibling file" half is answered **no**, and #41's
scope stands unchanged.

Should a sibling case ever be supported, it is (b) or nothing: a closed,
fixed list of one or two names, same directory only, never (c).

## 7. What would have to be true to revisit

All four, in this order:

1. **A concrete case that (a) plus #41 cannot express.** A real folder whose
   owner site is stated only in a file *inside* it, whose candidate files cannot
   state the site in their own text, and where a policy edit per folder is not
   possible (for example folders are generated faster than a policy can be
   reviewed). One named repository and one named folder is the bar; a
   hypothetical is not.
2. **The report can name the evidence source.** A deliberate reopening of #41's
   explainability decision, adding one field that names the sibling (text and
   JSON), so a sibling-driven hit is as auditable as a path hit.
3. **The shape is (b), not (c).** Fixed names only, same directory only, no
   ancestor walk and no glob; opt-in per rule; the same reader as #41 (UTF-8
   text and Markdown only, 1 MiB cap, a refused read is a non-match) and at most
   one extra open per evaluation.
4. **The cost is measured on a real tree** and the owner accepts it for a
   workspace-wide dry run, where K opted-in rules multiply the opens per file.

If 1 and 2 cannot both be met, the answer stays (a), and the case is written as
one `match_glob` rule per project with a `reason` naming the site.

## 8. What a rule author does instead

The case from #12 needs no new evidence source:

```toml
[[rule]]
name = "hearing-blog-to-thch-vape"
match_glob = "content/cannabis-rescheduling-hearing-2026/**"
destination = "sites/thch-vape/content/"
reason = "this project is commissioned for thch-vape"
```

If the document says in its own words who it belongs to, add
`match_text_contains` instead of a per-project pattern (#41). Because the
policy is the single file that decides, one grep for the site name lists every
project it owns.

## 9. Verification: the record against the shipped code

Run 2026-12-01 in the plan's worktree, on the tree this record describes. Each
#41 property claimed above was checked in the code and pinned by a test.

| #41 property | Where it is true | Test that pins it |
|---|---|---|
| Opt-in per rule; a rule without the field reads nothing | `Rule::matches` returns after the path checks when `match_text_contains` is `None`; `Rule::reads_text` | unit `a_rule_without_the_text_field_never_reads_the_file` (panicking reader); `v125_a_path_only_rule_decides_a_file_it_could_not_read` (a `chmod 000` candidate still matches its path rule) |
| Read only after that rule's path conditions hold | path checks precede `RuleText::read` in `Rule::matches` | unit `the_text_is_read_only_after_the_path_conditions_hold` (0 calls) |
| One read per evaluation, no persistent cache | `LocalRuleText` holds one `(path, text)` per `evaluate` call | unit `the_local_reader_reuses_the_text_within_one_evaluation`, `the_local_reader_does_not_answer_for_another_file`; `every_opted_in_rule_asks_the_reader` records that the seam is consulted once per opted-in rule |
| A refused read is a non-match, never a path-only match | `read_supported_text` returns `None`; `Rule::matches` maps `None` to no match | unit `a_refused_extraction_is_not_a_path_only_match`, `the_local_reader_refuses_what_cannot_be_evidence`; integration `v125_a_body_without_the_phrase_falls_through_to_the_next_rule`, `v125_a_pdf_is_never_content_matched`, `v125_an_oversized_file_is_never_content_matched`, `v125_a_file_that_is_not_utf8_is_never_content_matched`. A path that is not a regular file is refused by the same `metadata.is_file()` guard; that one is read from the code and has no test of its own, and a symbolic link is followed to its target as the module doc states |
| 1 MiB cap (1,048,576 bytes), checked from metadata before the open and again on the read | `MATCH_TEXT_MAX_BYTES`, `std::fs::metadata`, `.take(cap + 1)` | unit `the_local_reader_refuses_what_cannot_be_evidence` (over the cap, exactly at the cap, and a non-UTF-8 file) |
| Formats: `.txt`, `.md`, `.markdown`, extension compared case-insensitively | `MATCH_TEXT_EXTENSIONS`, `supported_text_file` | unit `only_plain_text_and_markdown_are_supported` |
| A literal, case-sensitive substring; no trim, no folding, no normalisation | `body.contains(needle)` with the needle stored as written; an empty or whitespace-only needle is a policy error | unit `the_text_comparison_is_literal_and_case_sensitive`, `the_text_field_takes_one_non_empty_string` |
| One string, not a list | `RuleEntry::match_text_contains: Option<String>` (a list is a TOML type error) | unit `the_text_field_takes_one_non_empty_string` |
| The report keeps its pre-#41 shape and never carries the body | `RuleMatch` has no evidence field; `renderers::organize::rule_lines` prints four rows; the JSON `rule` object has four keys | integration `v125_a_content_hit_reports_the_rule_and_not_the_body` (asserts the exact key set), `v125_a_content_hit_plans_the_move_without_moving` |
| Path-only policies are unchanged | the early returns above | `tests/v111_repo_policy_test.rs`, 17 of 17 |

Commands and results:

```text
cargo test --all-features --lib repo_policy
  test result: ok. 26 passed; 0 failed                     (12 of them #41)
cargo test --all-features --test v125_repo_policy_content_test
  test result: ok. 8 passed; 0 failed
cargo test --all-features --test v111_repo_policy_test
  test result: ok. 17 passed; 0 failed
cargo test --all-targets --all-features
  exit 0; 87 test binaries, 1284 passed, 0 failed
cargo fmt --all -- --check
  exit 0
cargo clippy --all-targets --all-features -- -D warnings
  exit 0
```

**No contradiction between the code and this record was found**, so nothing was
fixed in either direction. One wording precision, for a future author: the
*candidate file* is read at most once per evaluation, while the reader seam is
consulted once per opted-in rule; the README's "read at most once per decision"
means the disk read and stays correct.

What the record does **not** claim, because the code does not do it: media
formats, PDF text layers, OCR, a persistent cache, matched-text or offset
display, a schema version marker (#41's out-of-scope list, unchanged), and any
sibling-file or repository-wide reading (this record).

## 10. Records this decision touches

- `issues/waiting-user/20261101-waiting-rule-content-matching.md`: status moved
  from `waiting-user` to resolved, with a forward pointer to this file. Its own
  text stays as the pre-decision assessment; the path stays the same because
  issue #16 links to it.
- `20261128b-repo-policy-content-matching.md`: one pointer added from its
  out-of-scope note; its conclusions are untouched (it is a dated record of the
  #41 implementation).
- `README.md`, `src/skill/kaseifu/SKILL.md`,
  `.github/skills/kaseifu/SKILL.md`: checked against this decision and left
  unchanged. They already describe the evidence a rule may use as the path plus,
  opt-in, the file's own text, and never another file, so they agree with it.
