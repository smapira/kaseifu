[Back to the README](../../../README.md) · [Reference index](../README.md) · [CLI index](../cli.md) — `kaseifu policy`: append a rule to `.kaseifu.toml`, or list the rules it holds.

# kaseifu policy

Status: **implemented** (`src/main.rs::handle_policy`, `src/repo_policy/write.rs`).

```bash
kaseifu policy add --glob <PATTERN> --destination <DIR>
                   [--name <NAME>] [--reason <TEXT>]
                   [--match-contains <TEXT>...] [--match-text-contains <TEXT>]
                   [--file <PATH>] [--write]
kaseifu policy list [--file <PATH>]
```

`add` appends one `[[rule]]` to a repository policy and `list` prints the rules
that `organize` loads. The command exists because a policy is TOML: a caller
that builds the file itself has to know that every value is a quoted string,
and a missing quote used to surface as a parser message with no next step. Here
no TOML is typed: every value is written quoted.

## Options

| Option | Value | Default | Meaning |
|---|---|---|---|
| `--glob <PATTERN>` | pattern | (required by `add`) | Matched against a file's path relative to the policy root. |
| `--destination <DIR>` | directory, relative to the policy root | (required by `add`) | Where matching files go. |
| `--name <NAME>` | text | (none) | Label shown in the proposal; a duplicate of an existing label is refused. |
| `--reason <TEXT>` | text | (none) | Why the rule exists, shown in the proposal. |
| `--match-contains <TEXT>` | text, repeatable | (none) | Substrings the same relative path must contain. |
| `--match-text-contains <TEXT>` | text | (none) | One literal string the file's text must contain. |
| `--file <PATH>` | file | `./.kaseifu.toml` | The policy file to read or write. |
| `--write` | flag | off | Write the rule. Without it the block is printed and nothing is written. |
| `--format <FORMAT>` | `auto`, `rich`, `json` | `auto` | Output mode for both verbs. JSON requires `--format json`. |

## What `add` guarantees

- **Append only.** The bytes already in the file stay a prefix of the result:
  comments, rule order and quote style survive. A missing file is created.
- **Quoted values.** The caller passes text, never TOML; quotes and backslashes
  in a value are escaped.
- **Verified.** The rule is compiled by the same code that reads a policy (glob
  syntax, destination template, placeholders), then the whole resulting text is
  parsed and its labels checked. A failure writes nothing.
- **Written atomically, then checked again from disk.** A failure after the
  write restores the previous bytes; a file this run created is removed.
- **Nothing on its own.** Without `--write` the block is printed and no file is
  touched, completion upkeep included.

`--destination` must stay inside the directory that holds the policy file, and
the existing file must already parse: a policy kaseifu cannot read is repaired
by hand, not appended to.

## Examples

```bash
kaseifu policy add --glob '*.md' --destination inbox/ --name notes-to-inbox   # preview
kaseifu policy add --glob '*.md' --destination inbox/ --name notes-to-inbox --write
kaseifu policy add --glob 'receipts/**' --destination 'archive/' --match-contains receipts
kaseifu policy add --file docs/.kaseifu.toml --glob '*.pdf' --destination 'papers/' --write
kaseifu policy list
```

## Output

`add` in text: `file`, `status` (`preview` / `added`), the rule index and the
block exactly as appended. `list` in text: `file`, the rule count and one line
per rule (`#N label: glob -> destination`).

JSON (`--format json`) is one object:

| Key | Content |
|---|---|
| `policy.action` | `add` or `list`. |
| `policy.file` | The policy file. |
| `policy.status` | `preview` or `added` (`add` only). |
| `policy.detail` | The same sentence the text report shows (`add` only). |
| `policy.rule` | The 1-based index the rule has (`add` only). |
| `policy.created_file` | Whether the run created the file (`add` only). |
| `policy.block` | The appended block, verbatim (`add` only). |
| `policy.rules[]` | `index`, `label`, `name`, `match_glob`, `match_contains`, `match_text_contains`, `destination`, `reason` (`list` only). |

## Exit codes

| Code | When |
|---|---|
| 0 | The rule was appended, the preview printed, or the rules were listed. |
| 1 | The existing file does not parse, the rule would not compile, the label duplicates an existing one, the destination leaves the policy root, the file cannot be read or written, or `list` names a missing file. |
| 2 | Usage error. |

## Constraints

- The file is a committed, shared input: `add` never reorders, reformats or
  rewrites what is already there.
- A rule is appended as written and shown back in full, so a caller can see the
  exact bytes before `--write`.
- The destination rules are the same as a hand-written policy: inside the
  workspace, an existing folder, never `~/Library` or a cache.
