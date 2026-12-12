---
name: spotlight-body-query-measurement
description: Measure how macOS Spotlight matches a document body before changing Kaseifu's Discovery query rules. Use when altering body term rules, the mdfind query shape, or non-ASCII/script handling; when someone asks what Spotlight does with a given script or term; or when a proposal needs numbers instead of inference.
---

# Measuring Spotlight body matching

Discovery builds one `mdfind` query from the target's own body
(`src/discovery/similarity.rs`, terms from `src/discovery/query_terms.rs`). Every claim
about what Spotlight matches must be measured. A character-bigram plan (#55) was
written, then withdrawn after this measurement contradicted it.

Do not infer Spotlight's behaviour from other search engines, from the presence of
`kMDItemTextContent`, or from a query that only returns the target document.

## 1. First check whether the host index is usable

```bash
mdutil -s /
mdfind "kMDItemFSName == '*.md'" | wc -l
mdfind -onlyin /Applications "kind:application" | wc -l
```

`mdutil` can report `Indexing enabled` while the index is effectively empty. The
development Mac used in 2026-12 measured 0 Markdown files machine-wide and 1
application, with no e-mail or `mdls` attribute for files under `$HOME`
(`mdls` returned nothing after ~11 s).

- Do not measure user data on such a host, and do not enable indexing on the user's
  home or data volumes to make a measurement possible.
- `/tmp` is never indexed (`src/benchmark/gate.rs` records the same fact).
- The TREC corpus volume is a different case: enabling its index needs the owner's
  authorization, per `.github/skills/trec-robust04-validation/SKILL.md`.

## 2. Build an isolated indexed volume

A disk image is the cheapest indexable volume that touches no user data.
Disk images are excluded from indexing by default, so `mdutil -s` reports
`Indexing disabled` until it is switched on; a user-created image needs no `sudo`.

```bash
IMG="$HOME/kaseifu-measure.sparseimage"
hdiutil create -size 200m -fs APFS -volname KASEIFUMEASURE -type SPARSE -quiet "$IMG"
hdiutil attach "$IMG" -nobrowse -noautoopen
mdutil -i on /Volumes/KASEIFUMEASURE        # without this the volume stays unindexed
mdimport -i /Volumes/KASEIFUMEASURE/corpus
# poll: indexing is asynchronous
mdfind -onlyin /Volumes/KASEIFUMEASURE/corpus "東京"
```

**Wait until the count stops moving, not until the first non-zero answer.** A
count that is stable for two consecutive polls is the minimum; a single early
answer is a false negative waiting to be written down. Measured 2026-12-12: a
query 3 seconds after `mdimport -i` returned 0 documents where the settled index
returned 2 for the same predicate and corpus, and an `mdutil -s` in between
reported `kMDConfigSearchLevelTransitioning`. If a measurement looks surprising
in the direction of "nothing matches", re-run it after the count has been
identical twice before recording or explaining it.
```bash
previous=-1; for _ in $(seq 1 30); do
  count=$(mdfind -onlyin /Volumes/KASEIFUMEASURE/corpus "東京" | wc -l | tr -d ' ')
  [ "$count" = "$previous" ] && break
  previous=$count; sleep 3
done
```

The volume label must be mountable at the path you then pass to `mdfind -onlyin`.

## 3. Take the terms from the implementation, not from a re-derivation

Write a throwaway example, run it, delete it:

```rust
// examples/_measure_terms.rs  (temporary; never commit)
use kaseifu::discovery::sanitized_body_terms;

fn main() {
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        println!("{path}\t{}", sanitized_body_terms(&text).join(" "));
    }
}
```

```bash
cargo run -q --example _measure_terms -- /Volumes/KASEIFUMEASURE/corpus/*/target.txt
rm examples/_measure_terms.rs
```

Copying a rule by hand into a script lets the measurement and the product drift apart.

## 4. Build the query the way the product builds it

`build_search_query` chooses between three shapes. Use the same one for the terms
you measured:

| Target | Query |
|---|---|
| Body terms, Han or Katakana present | `kMDItemTextContent == 'term' || kMDItemTextContent == 'term'` |
| Any other terms | the terms joined by spaces (AND) |
| Image | `kMDItemContentTypeTree == 'public.image' && (kMDItemFSName == '*term*'c || …)` |

```bash
mdfind -onlyin /Volumes/KASEIFUMEASURE/corpus \
  "kMDItemTextContent == 'コーヒー' || kMDItemTextContent == '会社' || kMDItemTextContent == '住'"
```

## 5. Design the corpus so the number means something

- One topic = one target plus siblings that share **part** of the vocabulary. A corpus
  whose siblings repeat the target's words measures nothing: every shape passes.
- Always include an ASCII topic as a control, because ASCII terms and the word query
  must not move.
- Report, per topic: the terms, the query shape, and which siblings were retrieved out
  of how many. Counts with denominators. No `Hit@1` from a hand-written corpus, and no
  precision claim from one target.
- The corpus is synthetic text only. Never copy a user's document, path, or a TREC body
  into a measurement file or a report.
- **Do not invent a corpus for a body-query rule change.** `tests/fixtures/quality-corpus`
  already holds a labelled one (24 synthetic documents, 8 topics, dev and test splits that
  share no topic, a policy matrix) and `bash scripts/quality_baseline.sh --split dev|test`
  measures it with the bench's own `hit@1` and `recall_at_k`. Its record is
  `documents/plans/dev/20261212e-issue66-quality-measurement.md`, and that page states the
  gate: a rule change must not make either split worse.

## 6. Confirm through the product path when you can

`kaseifu discover` is hidden from `--help`, needs no model or API key, and runs the
same Discovery step:

```bash
./target/debug/kaseifu discover /Volumes/KASEIFUMEASURE/corpus/inbox/note.txt \
  --roots /Volumes/KASEIFUMEASURE/corpus
```

The candidates name directories, with `evidence_count`. A rule that changes the query
should move this output, not only an `mdfind` run copied by hand.

## 7. What Spotlight was measured to do (2026-12-10)

| Query | Indexed body | Matches |
|---|---|---|
| `京` | `京都` | yes |
| `京` | `東京` / `東京都` | no |
| `京都` | `東京都` | **no** |
| `東京` | `東京都` | yes |
| `東京都` | `東京都庁` | yes |
| `都庁` | `東京都庁` | yes |
| `東京都庁` | `東京都庁舎` | yes |
| `庁舎` | `東京都庁舎` | **no** |
| `コー` | `コーヒー` | yes |
| `ーヒ`, `ヒー` | `コーヒー` | **no** |
| `かん` | `かんたん` | yes |
| `たん` | `かんたん` | **no** |
| `ภาษา` | `ภาษาไทย` | yes |
| `ไทย`, `ภาษาไทย` | `ภาษาไทย` | **no** |
| `東京 || 会社` (bare words) | any | **no** — not an OR |
| `kMDItemTextContent == '東京' \|\| … == '会社'` | any | yes — an OR |

Rules that follow from it:

- Index and query are both segmented into words; a term matches when it is a **prefix**
  of an indexed word. A slice that starts mid-word never matches.
- Space-separated terms are **ANDed**, so every added term shrinks the result set. On a
  four-document corpus a two-term query returned two files and a three-term query one.
- One `kMDItemTextContent == 'term'` condition matches exactly like the bare word it
  replaces, which is why the OR form above works at all.
- Index-side and query-side segmentation can disagree: `ภาษา` matched `ภาษาไทย`
  while the full string did not. Scripts without spaces (Thai, Chinese written only in
  Han) are therefore unreliable; #62 tracks them.

### 7.1 Measured again, 2026-12-12: the match is a token, not a prefix

A second corpus (32 synthetic files, Han, Thai, Cyrillic, Arabic, accented
Latin) fits a different model: `kMDItemTextContent == '<term>'` matches when the
**query-side segmentation of `term` equals an index-side token**, not when `term`
is a prefix of one.

Variance first, or the table will be over-read: on two separately created
volumes with the same corpus (two samples each, 90 s of settling), the sibling
counts were identical every time, while whether a *whole-sentence* term matched
its own document moved between 0 and 1. Quote sibling counts; treat a bare zero
on a self-match as "no answer".

| Query | Indexed body | Matches |
|---|---|---|
| `== '今'` | `我今天去公司开会` | **no** (0 of 5)
| `== '今天'` | same | yes (4 of 5)
| `== '我今'` | same | no
| `== 'รายงาน'` | that word as the whole document | yes, once the index settled
| `== 'ประจำปี'` | that word as the whole document | **no**
| `== 'สำนักงาน'` | a document containing it | yes (5 of 7 Thai documents)
| `== 'zar'` | `zarnex` | **no**
| `== 'zarnex quillon'` | adjacent words | yes (phrase), but one document dropped out

Under the prefix model `== '今'` and `== 'zar'` should have matched; they did not.
Both models agree on what matters for a rule: **a slice that starts mid-word
never matches**, and adding terms to a space-separated query can only shrink the
result (the 5-term ASCII query matched 4 of 32 files; the same body's 2-term
query matched 7).

Do not re-derive a rule from the model alone - measure the exact terms the
implementation produces, in the shape it will send them (§3 and §4 of this
file).


## 8. One failure that is not a regression: a backgrounded quality gate

`tests/v070_zero_config_p1_select_test.rs::pty_select_sigint_changes_nothing` sends
`SIGINT` to the child and asserts that it dies from that signal. When
`scripts/quality_check.sh` is started as a background job of a non-interactive
shell (`(nohup … &)`, `cmd &` in a script), POSIX puts `SIGINT` in `SIG_IGN` for
that job and every descendant, so the signal does nothing, the child stays
alive, and the test fails after its 30 s budget with the panel on screen. The
same suite passes when the gate runs in the foreground.

Measured 2026-12-10: identical code, `trap '' INT; cargo test --test
v070_zero_config_p1_select_test` fails, foreground passes in ~4.5 s.

- Run the gate in the foreground (or with `SIGINT` reset before exec) before
  blaming a change or a slow machine.
- Do not "fix" this by lengthening the PTY deadline or by making the deadline
  idle-based: both leave the test unable to see the signal it is testing.

## 9. Clean up

```bash
hdiutil detach /Volumes/KASEIFUMEASURE
rm -f "$IMG"
rm -f examples/_measure_terms.rs
git --no-optional-locks status --short   # only the intended files
```

Record the numbers and the corpus shape in the plan document for the change (for
example `documents/plans/dev/20261205c-non-ascii-proposal.md` §10), with the limits:
hand-written corpus, one machine, no qrels.
