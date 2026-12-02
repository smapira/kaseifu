# Troubleshooting

The failures that happen most often, what causes them, and the command that
tells you which one you have.

[Back to the README](../../README.md) · [Guides](README.md) · [Configuration](configuration.md)

Start with the diagnosis rather than the guess:

```bash
kaseifu doctor
```

The first line is the verdict — `Ready: yes`, or `Ready: no (N check(s) failed:
...)` — and every `FAIL` row names the command to run next. `doctor` reads
configuration, the API key source, Spotlight, the journal (including pending
rows), and the completion script; it does not touch the network.

## No candidates found

Discovery returned no folder. Work through these in order:

1. **The file is not indexed yet.** Spotlight indexing is asynchronous, so a
   file that was just created, copied or moved may not appear in `mdfind` yet;
   about 4 s was measured on an idle machine, longer under load or after a bulk
   copy. Wait and rerun, or force an import: `mdimport <file>`.
2. **`organize` already said so.** When the target itself has no index entry the
   verdict carries `Index  not indexed yet; candidates may be incomplete` and
   `--format json` adds `target_indexed` (`true` / `false` / `null`, where `null`
   means no search ran). The row is a disclosure: the plan and `--execute`
   behave as before.
3. **The scope is narrower than you think.** The search is scoped to your home
   directory unless you name another directory. An external volume is never
   searched until it is named with `--roots DIR` or `[discovery] roots`; see
   [Configuration](configuration.md#discovery-scope).
4. **The file is in a path Spotlight does not return.** Hidden paths (any
   `.`-prefixed component, such as a `.delta/` worktree), `/tmp`, and anything on
   the Spotlight privacy list are excluded. `mdls` can still print values for
   those files, so "`mdls` shows it" does not mean "search finds it".
5. **The body query found nothing usable.** For `.txt` and `.md` targets the
   query comes from the body; a `NONE` verdict on a body-only file is a real
   answer, not an error. See [Discovery](../reference/discovery.md) for the rule.

Use the debug output to see which of these applies:

```bash
KASEIFU_DEBUG=1 kaseifu classify ~/Desktop/example.pdf
```

It reports the term source (`body` or `name-and-metadata`), the term count, the
query size and the hit count. It never prints a term that came from a document
body.

## Build errors

A source build — `cargo install --path .`, or Homebrew, which builds from source
— compiles the Swift bridge in `build.rs`, so it needs **full Xcode 26 or later
selected**, not Command Line Tools:

```bash
sudo xcode-select -s /Applications/Xcode.app
```

With only Command Line Tools selected, the SDK passes the build script's probe
and the bridge then fails to compile; that is the one case that fails instead of
degrading. Without a Swift compiler, or on an SDK without `import
FoundationModels`, the build succeeds and links a Rust stub with the same C ABI:
the AI rename feature then answers `unavailable: <reason>` instead of naming a
file. A crates.io install needs no Xcode because it ships the same fallback.

Other build failures worth checking before opening an issue:

- `cargo run` fails with "could not determine which binary to run" — the package
  has two binaries; add `--bin kaseifu` or `--bin kaseifu-bench`.
- `rust-code-analysis-cli` or `cargo-llvm-cov` missing — `scripts/quality_check.sh`
  needs the pinned versions; see [Development](../reference/development.md).

## Authentication errors

| Symptom | Cause | Fix |
|---|---|---|
| `no API key configured` on a script | no key and no terminal to prompt | `kaseifu setup`, or set `JEV_API_KEY` and `KASEIFU_KEY_SOURCE=env` |
| The Keychain prompt never appears in `env` mode | the Keychain is deliberately not consulted | expected; put the key in `.env` or the environment |
| `auth status` says `not configured` although setup ran | setup stored the key in the other mode | compare `KASEIFU_KEY_SOURCE` with the build; see [Configuration](configuration.md#api-key-sources) |
| An invalid key was pasted | an empty or interrupted entry stores nothing | rerun `kaseifu auth set-key` |

The key value is never printed, logged or put into JSON. `auth status` reports
only where it resolved.

## Journal and undo problems

The journal lives at `~/Library/Application Support/kaseifu/kaseifu.db`;
`doctor` prints the resolved path. If a move was interrupted between the rename
and the journal write, a `pending` row stays behind: `undo` reports it before
restoring, and `doctor` shows the count with each file's age and current
location. Pending rows are never repaired, deleted or undone automatically — the
journal cannot tell an interrupted move from one still in flight, so only you can
judge the on-disk state. The old working-directory-relative journal
(`./data/kaseifu.db`, used by earlier builds) is not migrated and is reported by
`doctor` while it exists.

## Completions and the agent skill file

`doctor` reports the completion script as `installed`, `stale` or `missing` with
the directory it uses. The installed script is regenerated automatically on the
next command when it is missing or older than the binary; every failure (no
directory, no permission, concurrent write) is ignored so the command you ran is
not affected, and `KASEIFU_NO_COMPLETION_UPDATE` (non-empty) turns the update off.
`kaseifu skill --check` reports the agent skill file the same way.

## When you report a problem

Include: the command, its exit code, `kaseifu doctor`'s verdict rows, the
`KASEIFU_DEBUG=1` output, `kaseifu --version`, and whether the build came from
crates.io or a source checkout. Do not paste an API key, and do not paste a
document body.
