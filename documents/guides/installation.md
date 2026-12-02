# Installation

Install kaseifu, choose where the API key lives, and confirm the result with one command.

[Back to the README](../../README.md)

Every install path compiles the crate, so all of them share the same requirements.

## Requirements

| Requirement | Needed for | Notes |
|---|---|---|
| macOS 12.0 or later | running the binary | the Foundation Models bridge uses the OS Swift concurrency runtime |
| Spotlight (`mdfind`, `mdls`) | candidate discovery | on by default; `kaseifu doctor` checks it |
| A Rust toolchain | every install path | `Cargo.toml` uses `edition = "2024"`; CI pins 1.98.1 |
| Xcode 26, the full app, selected | every install path | `build.rs` compiles the Swift bridge |
| A Jev API key | `classify`, `organize`, `watch` | `inspect` and `doctor` need none |

### Why full Xcode and not Command Line Tools

`build.rs` compiles `swift/kaseifu_fm_bridge.swift`, and the `@Generable` macro
plugin that bridge needs ships inside Xcode, not in Command Line Tools. With
only Command Line Tools selected, the SDK passes the build script's own probe
and then the bridge fails to compile. Select Xcode itself:

```bash
sudo xcode-select -s /Applications/Xcode.app
```

Without a Swift compiler, or on an SDK without `import FoundationModels`, the
build does not fail: it links a Rust stub with the same C ABI, and the AI rename
feature answers `unavailable: <reason>`. Command Line Tools are the one case
that fails instead of degrading. See [Troubleshooting](troubleshooting.md#build-errors)
for the exact message.

Next: [Install with Cargo](#install-with-cargo).

## Install with Cargo

```bash
cargo install kaseifu
```

This installs two binaries, `kaseifu` and `kaseifu-bench`, into
`~/.cargo/bin`. `kaseifu-bench` is the research harness; the product workflow
never calls it.

Next: [First run: setup, key, doctor](#first-run-setup-key-doctor).

## Install with Homebrew

```bash
brew tap routeflags/tap
brew trust --formula routeflags/tap/kaseifu
brew install kaseifu
```

Homebrew treats a non-official tap as untrusted, so `brew trust` is what lets it
load the formula. `brew install routeflags/tap/kaseifu` in one step works too,
without the trust line.

The tap installs from source (about three and a half minutes on CI) and also
pulls build-only dependencies, `llvm` among them, plus `rust` 1.98.x, so the
first install is not small. The `Homebrew acceptance` workflow checks tap →
trust → install → run → `brew test` end to end on every manual run and weekly.

Next: [First run: setup, key, doctor](#first-run-setup-key-doctor).

## Install from source

```bash
git clone https://github.com/smapira/kaseifu.git
cd kaseifu
cargo install --path .
```

A checkout needs the same Xcode selection as any other source build (see
[Requirements](#requirements)). `cargo build` without installing is the
developer path: see [Development](../reference/development.md).

Next: [First run: setup, key, doctor](#first-run-setup-key-doctor).

## First run: setup, key, doctor

```bash
kaseifu setup
```

The wizard asks for the Jev endpoint, the model and the API key, then runs the
`doctor` checks and prints the summary. It needs a terminal: without one, the
prompts refuse instead of hanging.

- The endpoint and the model are written to
  `~/Library/Application Support/kaseifu/config.toml` (accepting the shown
  default saves it too).
- The API key goes to the macOS Keychain, never to a file and never to shell
  history.
- In `env` mode (`KASEIFU_KEY_SOURCE=env`) the Keychain step is skipped and
  setup points at `.env` instead.

Which key source applies depends on how the binary was built:

| `KASEIFU_KEY_SOURCE` | Key comes from | When it applies |
|---|---|---|
| `auto` | `JEV_API_KEY` (environment or `.env`) first, then the macOS Keychain | default for release builds |
| `env` | `JEV_API_KEY` (environment or `.env`) only | default for debug builds; the Keychain is never read or written |
| `keychain` | the macOS Keychain only; `JEV_API_KEY` is ignored | for checking the stored entry |

You do not have to run `setup` first. When a Jev command finds no key and stdin
is a terminal, it asks for it with hidden input and stores it where the mode
keeps keys. Without a terminal it fails immediately (non-zero exit) and names
the commands that need no key (`kaseifu inspect`, `kaseifu doctor`) plus
`kaseifu setup`.

Then check the machine:

```bash
kaseifu doctor
```

The first line is the verdict (`Ready: yes`, or `Ready: no (N check(s) failed: ...)`)
and every `FAIL` row names the next command to run.

Next: pick a task in [Usage](usage.md), or read
[Configuration](configuration.md) for the key sources in full.

## Uninstall

`kaseifu uninstall` is a dry run: it lists every target with its size and
deletes nothing.

```bash
kaseifu uninstall --execute          # delete the zsh completion script
kaseifu uninstall --purge --execute  # also delete the configuration and the journal
kaseifu uninstall --remove-key --yes # delete the Keychain item (asks unless --yes)
```

What kaseifu writes, and what removes it:

| Left behind | Where | Removed by |
|---|---|---|
| zsh completion script `_kaseifu` | the first writable completion directory ([list](usage.md#shell-completion)) | `uninstall --execute` |
| User configuration | `~/Library/Application Support/kaseifu/config.toml` | `--purge --execute` |
| Journal: undo history, label presets, the default naming rule | `~/Library/Application Support/kaseifu/kaseifu.db` | `--purge --execute`; the undo history goes with it, and the command says so first |
| API key | macOS Keychain, service `com.routeflags.kaseifu.jev`, account `default` | `--remove-key` (or `--purge`), after confirmation; or delete the entry in Keychain Access |
| Old journal `./data/kaseifu.db` | the current working directory | `--execute --purge`, and only when the file reads as a journal; journals in other directories are never touched |
| Files kaseifu moved or renamed | wherever they went | out of scope: run `kaseifu undo` first |
| The `kaseifu` command itself | `~/.cargo/bin` or the Homebrew prefix | `cargo uninstall kaseifu`, which also stops the completion script from being regenerated |

In `env` mode the Keychain is never read or deleted: the uninstall report says
so and keeps the row.

Next: [Troubleshooting](troubleshooting.md) for the failures that survive an
install, and [Configuration](configuration.md) for the settings these files hold.
