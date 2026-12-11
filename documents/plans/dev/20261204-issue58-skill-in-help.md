# Show the embedded agent skill from CLI help (#58)

Last updated: 2026-12-04.

Issue: [#58](https://github.com/smapira/kaseifu/issues/58). Reuses the embedded
skill (`src/skill/kaseifu/SKILL.md` via `include_str!` in `src/skill/mod.rs`),
the existing `skill install` / `skill check` verbs, and the CLI help contract
pinned by `tests/v070_zero_config_p1_help_test.rs`.

## Current state (verified before planning)

- `kaseifu --help`, `kaseifu -h` and `kaseifu help` print the clap help plus the
  `after_help` paragraphs, and none of them names the skill file.
- `kaseifu skill --help` lists `install` and `check`;
  `kaseifu skill show` exits 2 with `unrecognized subcommand 'show'`.
- `kaseifu::skill::embedded()` already returns the exact bytes that
  `install --write` places. `.github/skills/kaseifu/SKILL.md` is kept
  byte-identical to `src/skill/kaseifu/SKILL.md` by
  `tests/v109_skill_distribution_test.rs`.
- Help exits inside `Cli::parse()`, and `Commands::Skill` is already excluded
  from the completion refresh in `main`. Help and the `skill` command therefore
  write nothing today; the new path must keep that true.

## Design decisions

1. **One new verb, `kaseifu skill show`, not a global flag and not a new
   top-level command.** The skill lifecycle already lives under `skill`, the
   repository uses `config show` for "print this thing", and clap gives
   `kaseifu help skill show` and `skill show --help` for free. A global
   `--skill` flag would sit outside the `Commands:` list and would be harder to
   find from `--help`.

2. **`show` writes the embedded bytes to stdout verbatim, not a framed report
   and not JSON.** The artifact is a Markdown file an agent reads; framing it
   would corrupt the file, and `completions <shell>` already prints its script
   the same way. `--format` therefore does not apply to `show`, and the
   `--format` help is narrowed from "skill" to `skill install` and `skill
   check` (the two verbs that produce reports). `show` also never reads a
   repository copy: an edited or stale `.github/skills/kaseifu/SKILL.md` cannot
   change what it prints. The consistency requirement is with `install
   --write`, which writes the same `EMBEDDED` constant.

3. **Top-level help gains a short "Agent skill" paragraph** naming
   `kaseifu skill show` and `kaseifu skill install --to <DIR> --write`. The
   paragraph must not contain the word `scan`: the v0.7.0 help contract asserts
   that the top-level help never offers the removed `scan` command, while
   `--scan` stays documented on `skill install --help`.

4. **`show` changes nothing but stdout.** No file, directory, journal,
   completion script, network call or configuration read. Because `Commands::
   Skill` is outside the completion refresh, `show` inherits the existing
   no-write guarantee of the command group; tests prove it with the refresh
   enabled.

5. **Exit codes stay conventional:** 0 for `show`, 2 for arguments
   (`KASEIFU skill show extra`), 1 only if stdout itself fails (the same
   behavior as `completions`).

6. **Do not touch `SKILL.md`.** Its content is current after #57, and changing
   it would change the embedded digest that `skill check` reports. The issue is
   about reachability, not content.

## BDD scenarios

Feature: the embedded agent skill is reachable from CLI help and prints the
same file that `skill install` places.

### Scenario 1: top-level help points at the skill (normal)

- Given a built `kaseifu` and an isolated HOME
- When `kaseifu -h`, `kaseifu --help` or `kaseifu help` runs
- Then it exits 0 and stdout contains
  `kaseifu skill show`, `.github/skills/kaseifu/SKILL.md`, and
  `kaseifu skill install --to <DIR> --write`
- And the output is ASCII

### Scenario 2: the skill command's help names the verb (normal)

- When `kaseifu skill --help` or `kaseifu help skill` runs
- Then `show` is listed as `Print the embedded skill file (writes nothing)`
- When `kaseifu skill show --help` or `kaseifu help skill show` runs
- Then it exits 0 and states that the text is what `install --write` places and
  that `--format` does not apply

### Scenario 3: show prints the canonical file byte for byte (normal)

- Given an empty working directory with no `.github` directory
- When `kaseifu skill show` runs with stdout captured (not a TTY)
- Then exit is 0, stderr is empty, and stdout equals
  `src/skill/kaseifu/SKILL.md` and `.github/skills/kaseifu/SKILL.md` byte for
  byte (18004 bytes, starting `---\nname: kaseifu\n`)
- And no file is created in the working directory or HOME

### Scenario 4: show and install agree (normal)

- Given a repository directory under the sandbox
- When `kaseifu skill install --to repo --write` then `kaseifu skill show` run
- Then `repo/.github/skills/kaseifu/SKILL.md`, the shown bytes and the canonical
  file are byte-identical
- And `kaseifu skill check --path repo/.github/skills/kaseifu/SKILL.md` exits 0
  with `status: match`

### Scenario 5: help display writes nothing (normal / side-effect guard)

- Given HOME inside the sandbox and the completion refresh enabled
  (`KASEIFU_COMPLETION_DIR` set, `KASEIFU_NO_COMPLETION_UPDATE` unset)
- When each help form runs (`-h`, `--help`, `help`, `skill --help`,
  `help skill`, `skill show --help`)
- Then each exits 0, no `_kaseifu` completion script exists, HOME is empty and
  the working directory is empty
- And a control run of `kaseifu config show` in the same sandbox does create
  `_kaseifu`, so the check can detect a write

### Scenario 6: show writes nothing (side-effect guard)

- Given the same sandbox with the completion refresh enabled
- When `kaseifu skill show` runs
- Then no completion script, no `kaseifu.db` journal and no repository change
  appears

### Scenario 7: show takes no arguments (abnormal)

- When `kaseifu skill show extra` runs
- Then it exits 2, stdout is empty, and stderr names the unexpected argument

### Scenario 8: an edited copy does not change show (edge)

- Given `repo/.github/skills/kaseifu/SKILL.md` contains `edited by hand\n`
- When `kaseifu skill show` runs
- Then stdout is still the embedded canonical file, not the edited copy

### Scenario 9: format does not alter the artifact (edge)

- When `kaseifu --format json skill show` runs
- Then stdout is the same raw Markdown bytes as without the flag (the file is
  the output, not a report)

## Tasks

- [x] **T1 - `skill show` verb (`src/main.rs`).** Add `SkillCommands::Show`
  (first in the enum so help reads show / install / check), dispatch it in
  `handle_skill`, and implement `handle_skill_show` with
  `stdout.write_all(kaseifu::skill::embedded().as_bytes())` plus `flush`, the
  same shape as `handle_completions`' print path. Expected behavior: exact
  bytes, no added newline, no filesystem access, no config read.
- [x] **T2 - help discoverability (`src/main.rs`).** Extend `after_help` with
  the "Agent skill" paragraph; change the `Skill` short about to "Place, show
  or check ..."; document `Show` and narrow the `--format` doc to
  `skill install` and `skill check`. Expected behavior: scenarios 1, 2 and 9.
- [x] **T3 - CLI help tests (`tests/v139_skill_show_help_test.rs`).** New
  sandboxed integration file covering scenarios 1-9 with the same helpers as
  `v109` / `v070` (`CARGO_BIN_EXE_kaseifu`, isolated HOME, completion-dir
  control, byte comparisons). Update
  `tests/v070_zero_config_p1_help_test.rs::format_help_states_which_commands_support_json`
  for the narrowed sentence and
  `tests/v109_skill_distribution_test.rs::v109_help_names_the_two_verbs_and_stays_ascii`
  to expect three verbs.
- [x] **T4 - reference docs.** `documents/reference/cli/skill.md` (syntax,
  example, output, exit codes, constraints),
  `documents/reference/cli.md` (command row and `--format` bullet),
  `documents/guides/usage.md` (agent skill section), `README.md` (AI agents
  paragraph). Expected behavior: documented output and no-write guarantees
  match the binary.
- [x] **T5 - changelog.** `CHANGELOG.md` Unreleased / Added bullet naming issue
  #58 and `tests/v139_skill_show_help_test.rs`.
- [x] **T6 - verification.** fmt, clippy with `-D warnings`, the three targeted
  test binaries, the full suite, and a manual byte comparison of
  `skill show` against `src/skill/kaseifu/SKILL.md`.

## Files touched

| File | Change |
|---|---|
| `src/main.rs` | `skill show` variant, handler, help text, `--format` wording |
| `tests/v139_skill_show_help_test.rs` | new help / show integration tests |
| `tests/v070_zero_config_p1_help_test.rs` | update the pinned `--format` sentence |
| `tests/v109_skill_distribution_test.rs` | expect the three verbs |
| `documents/reference/cli/skill.md` | `show` syntax, output and guarantees |
| `documents/reference/cli.md` | command row and `--format` scope |
| `documents/guides/usage.md` | show example |
| `README.md` | agents can print the embedded copy |
| `CHANGELOG.md` | Unreleased entry |
| `documents/plans/dev/20261204-issue58-skill-in-help.md` | this plan |

## Plan Architect review

Checked against the existing code and tests before implementation:

- `handle_completions` (`src/main.rs:4212`) is the existing raw-artifact print
  pattern; `show` copies it instead of inventing a report shape.
- `Commands::Skill` is already excluded from `completion::refresh_if_stale`
  (`src/main.rs:589`), so the no-write guarantee needs no new branch.
- `v070_zero_config_p1_help_test.rs` bans `scan` from the top-level help and
  pins two exact `--format` substrings; the paragraph avoids `scan` and the
  test update is limited to the narrowed sentence.
- `v109_skill_distribution_test.rs` keeps the two skill copies identical and
  proves the command group writes nothing outside the named file; the new tests
  reuse that harness and add the help cases it lacks.
- Complexity gate: the new handler is a single write and flush, far below the
  CC>=16 baseline gate.
- Test numbering: v138 is the latest file, so the new file is v139.

Adjustments made during review: (a) the top-level paragraph originally named
`skill install --scan`; it was reduced to `--to` so the v070 ban stays true;
(b) a JSON envelope for `show` was rejected because `auto` and a pipe must stay
the raw file, and `completions` already sets the raw-artifact precedent;
(c) `SKILL.md` stays untouched to avoid a digest change unrelated to the issue.

Residual risks: the help paragraph could wrap differently across clap widths,
so tests assert substrings on `-h`, `--help` and `help`; `--format json skill
show` intentionally prints Markdown, which the local help and reference page
state explicitly.

## Verification plan

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --test v139_skill_show_help_test --test v070_zero_config_p1_help_test --test v109_skill_distribution_test
cargo test --all-targets --all-features
```

Manual check in a temporary HOME:

```bash
kaseifu skill show > /tmp/kaseifu-skill.md
cmp /tmp/kaseifu-skill.md src/skill/kaseifu/SKILL.md
kaseifu --help | grep -F 'kaseifu skill show'
```

## Verification result (2026-12-04)

- `cargo fmt --all -- --check`: PASS.
- `cargo clippy --all-targets --all-features -- -D warnings`: PASS (0 warnings).
- Targeted help/skill tests: `v070` 8 passed, `v109` 11 passed, `v139`
  9 passed, 0 failed.
- `cargo test --all-targets --all-features`: 1381 passed, 0 failed (2 ignored
  Apple Vision tests, pre-existing).
- `bash scripts/quality_check.sh`: OVERALL PASS. rustfmt, clippy, cargo-test,
  complexity (max CC 15, 0 functions at CC >= 16), baseline gate, report
  self-tests and TREC ingest tests all PASS. Coverage is report-only and failed
  on a local `llvm-profdata` raw-profile version mismatch (11 vs 10), which is
  an environment issue and does not gate.
- Manual: `skill show` is byte-identical to `src/skill/kaseifu/SKILL.md` and
  to the file `skill install --to repo --write` places; `--help` contains no
  `scan`; `help` and `skill show` write no completion script with the refresh
  enabled; HOME stays empty.

## Reviewer and QA notes

- Reviewer: every acceptance criterion maps to an executable assertion; the new
  handler has no filesystem or network path; the help paragraph cannot
  regress the removed-`scan` contract; the only existing-test edits are the two
  assertions whose text intentionally changed.
- QA: the new test file uses the repository's sandbox/harness conventions,
  compares bytes (not trimmed strings) and its no-write checks have a positive
  control (`config show` writes the completion script). No generated files or
  unrelated changes remain in the diff.

## Verification on `main` (2026-12-12)

The implementation is not stranded in a worktree: `2a97c99` ("feat: add skill
show command and help entry") is an ancestor of `main` at `17cc025`, so every
acceptance criterion below is checked against `main` itself, and #58 needs no
further code. The issue stays open only for the owner's closure.

| Criterion | Evidence on `main` |
|---|---|
| `--help` / `help` name the way to the skill file | `kaseifu help` prints the `Agent skill:` paragraph with `kaseifu skill show` and `skill install --to <DIR> --write` (`src/main.rs`, `after_help`) |
| The skill body shown equals what `install --write` places | `kaseifu skill show` prints 18599 bytes, byte-identical to `src/skill/kaseifu/SKILL.md`; `src/skill/kaseifu/SKILL.md` and `.github/skills/kaseifu/SKILL.md` compare equal (`cmp`) |
| Help and `show` write nothing | `tests/v139_skill_show_help_test.rs`, 9 tests, all PASS |
| CLI help tests updated | `tests/v139_skill_show_help_test.rs` (new), `tests/v070_zero_config_p1_help_test.rs` (8 PASS), `tests/v109_skill_distribution_test.rs` (11 PASS) |
| Docs | `documents/reference/cli/skill.md` documents `show` and the `--format` limit; `CHANGELOG.md` Unreleased carries the entry |

Reproduce: `cargo test --test v139_skill_show_help_test --test
v109_skill_distribution_test --test v070_zero_config_p1_help_test` (28 tests,
0 failed) and `cmp src/skill/kaseifu/SKILL.md .github/skills/kaseifu/SKILL.md`.
