# `kaseifu policy add` / `policy list`: write `.kaseifu.toml` on request

Last updated: 2026-12-05.

Issue: [#60](https://github.com/smapira/kaseifu/issues/60), option B. Option A
(the quote hint, `f2d3ccb`) is already on `main`; this plan covers the root
cause: a repository policy can only be written by hand, so every script, agent
and recording tool assembles TOML itself and meets the quoting rules alone.

Sequencing: after #59 (relative-path `undo`) lands, so both changes reach
`src/main.rs` in that order.

## Current state (verified)

- `src/repo_policy/toml.rs` parses the file with `deny_unknown_fields`; there is
  no writer. `src/repo_policy/mod.rs::load` is the only reader, and
  `documents/guides/configuration.md` states that kaseifu never writes or
  reformats the file - a deliberate safety property.
- `kaseifu config set` writes the user configuration only
  (`src/config/loader.rs::save_to` + `write_atomically`).
- `kaseifu skill install --write` is the existing "write only when asked"
  pattern: preview by default, write on an explicit flag, refuse a copy that
  differs unless `--force`.
- The policy is a committed, shared file: a rewrite that reorders or reformats
  it would produce review noise in every repository that holds one.

## Decisions

1. **Two verbs under one new command, `kaseifu policy`.** `add` appends one
   `[[rule]]`; `list` prints the rules the parser actually loaded. `list` is
   read-only and exists so a caller can confirm what it wrote without opening
   the file.
2. **Append only, never rewrite.** `add` reads the file as text, appends
   `\n[[rule]]\n...` with every value quoted, and leaves the existing bytes
   untouched: comments, order and quote style survive.
3. **Verify before keeping.** After appending, the whole file is re-parsed with
   the same `load` path a command uses. A failure restores the previous bytes
   and the run fails; the file is never left unparseable. A file that was
   already unparseable is refused before any write (its error names the line).
4. **A missing file is created only on an explicit `--write`.** Without it the
   command previews the text it would add and writes nothing, the same shape as
   `skill install`. A new file starts with a one-line comment naming the
   command that wrote it.
5. **Duplicate names are refused**, matching `load`'s existing rule, so `add`
   cannot create a file that `organize` will then reject.
6. **`configuration.md` keeps its promise.** The sentence
   "kaseifu never writes or reformats it" becomes "kaseifu never writes it on
   its own; `kaseifu policy add --write` appends one rule when asked, and never
   touches the bytes already in the file".
7. **Quoting is the command's job.** Values are emitted with TOML basic strings
   and escaped, so the caller passes `--name`, `--glob`, `--destination`,
   `--reason` and never sees a quote. This is the fix for #60's root cause.

## CLI

```text
kaseifu policy add --glob <PATTERN> --destination <DIR>
                   [--name <NAME>] [--reason <TEXT>]
                   [--match-contains <TEXT>...] [--match-text-contains <TEXT>]
                   [--file <PATH>] [--write] [--format <FORMAT>]
kaseifu policy list [--file <PATH>] [--format <FORMAT>]
```

`--file` defaults to `./.kaseifu.toml`. `add` without `--write` prints the block
it would append and exits 0; with `--write` it appends, re-parses and reports
`added` with the rule index. Exit 1 on refusal (duplicate name, unparseable
existing file, destination outside the policy root, write failure); 2 on usage
errors.

JSON: `policy_add{action, file, status, rule, embedded_checksum?}` and
`policy_list{file, rules[{index, name, match_glob, destination, reason}]}`, both
additive with existing `--format` rules.

## BDD scenarios

1. A repository with no policy: `policy add --glob '*.md' --destination inbox/
   --write` creates the file, and `organize` then files a matching file with no
   API key.
2. A repository with a commented, hand-written policy: after `add --write`, the
   original bytes are a prefix of the new file (no reformatting), and the new
   rule is the last one.
3. `add` without `--write`: nothing is written, the preview shows the block.
4. A duplicate `--name`: refused, file unchanged, exit 1.
5. A file that does not parse: refused before any write, exit 1, the parser's
   line and column named.
6. A destination outside the policy root (`../elsewhere`): refused, exit 1.
7. `--glob` that is not a valid pattern: refused, exit 1, nothing written.
8. `policy list` on a file kaseifu wrote prints the fields it wrote.
9. `--format json` for both verbs is one parseable document.

## Files

| File | Change |
|---|---|
| `src/repo_policy/write.rs` (new) | render one rule block, append, verify, roll back |
| `src/repo_policy/mod.rs` | expose the writer's entry point next to `load` |
| `src/main.rs` | `Commands::Policy` + `PolicyCommands::{Add, List}`, dispatch, reports |
| `src/presentation/renderers/policy.rs` (new) | text and JSON reports |
| `tests/v141_policy_add_test.rs` (new) | scenarios 1-9 against the binary |
| `documents/reference/cli/policy.md` (new), `documents/reference/cli.md` | command reference and index row |
| `documents/guides/configuration.md` | the "never writes" sentence, per decision 6 |
| `documents/guides/usage.md` | the repository policy section: the command next to the by-hand example |
| `CHANGELOG.md` | Unreleased entry naming #60 |

## Verification

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features --test v141_policy_add_test --test v111_repo_policy_test
cargo test --all-targets --all-features
```

Plus a manual run in `/Users/Shared/...` with an isolated HOME: add a rule, run
`organize` with no API key, `--execute`, `undo`.

## Verification result (2026-12-05)

- `cargo fmt --all -- --check`: PASS.
- `cargo clippy --all-targets --all-features -- -D warnings`: PASS (0 warnings).
- `tests/v141_policy_add_test.rs`: 9 passed (preview writes nothing; write then
  `organize` uses it with no key; an existing commented file keeps every byte as
  a prefix; duplicate label; unparseable file; destination outside the root;
  invalid pattern; JSON for both verbs; `list` on a missing file).
- `tests/v111_repo_policy_test.rs` (17), `tests/v140_repo_policy_quote_hint_test.rs`
  (4) and `tests/v070_zero_config_p1_help_test.rs` (8) pass unchanged apart from
  the pinned `--format` sentence, which now names both `policy` verbs.
- `cargo test --all-targets --all-features`: recorded in the commit message.
- Manual: preview left the directory untouched; `--write` appended one block and
  `organize` filed the file by the rule with `JEV_API_KEY` unset; a hand-written
  file with a trailing comment kept it; a duplicate label and a `../` destination
  were refused with the file unchanged.
- Not changed: `organize`, `plan` and `Rule::compile` semantics. The writer only
  produces text those readers already accept.
