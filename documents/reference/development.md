# Development Guide

Developer setup for kaseifu: `.env` files, environment variables, local
builds, tests, CI, API mocks, and the configuration resolution order.
End users should start with `kaseifu setup` (see `README.md`).

## Environment variables

| Variable | Purpose |
|---|---|
| `JEV_API_URL` | Jev endpoint URL (base URL or full `/v1/systemone` URL; both work) |
| `JEV_API_BASE_URL` | Legacy alias for `JEV_API_URL` (kept for compatibility) |
| `JEV_API_KEY` | Bearer token (never stored in source, tests, fixtures, or git) |
| `JEV_MODEL` | Model alias (defaults to `jev-latest`) |
| `KASEIFU_KEY_SOURCE` | API key source: `auto` (env/.env, then Keychain), `env` (env/.env only, Keychain never touched), `keychain` (Keychain only). Process environment first, then `.env`. Debug builds default to `env`, release builds to `auto` |
| `KASEIFU_DEBUG` | `1` enables debug output on stderr |
| `KASEIFU_COMPLETION_DIR` | zsh completion directory override (skips the Homebrew/Prezto/XDG detection) |
| `KASEIFU_NO_COMPLETION_UPDATE` | Non-empty disables the automatic completion refresh |

`JEV_API_URL` wins over `JEV_API_BASE_URL` when both are set.

## `.env` files (developers only)

Copy `.env.example` to `.env` and fill in local credentials:

```bash
cp .env.example .env
```

```text
JEV_API_KEY=your-key-here
JEV_API_URL=https://your-jev-endpoint.example.com
```

The project-local `.env` is git-ignored and is read only by the
configuration resolver (CLI > environment > `.env` > user TOML/Keychain >
defaults). The Jev adapter itself never searches the working directory.

Debug builds (`cargo run`, `cargo test`) default to `KASEIFU_KEY_SOURCE=env`,
so development and tests never read or write the macOS Keychain — no
approval dialog, no hang. `auth status` and `doctor` show the effective mode
(`KASEIFU_KEY_SOURCE: env (default)`) and the source that resolved the key.
The `keychain` mode remains available explicitly
(`KASEIFU_KEY_SOURCE=keychain cargo run -- auth status`) for checking the
stored entry; release builds default to `auto` and keep the historical
Keychain behavior for end users. A `.env` may also pin the mode itself
(`KASEIFU_KEY_SOURCE=env`), which the process environment overrides.

## Local build and run

```bash
cargo build
cargo run -- classify ~/Desktop/example.pdf
```

Debug builds resolve the API key from the environment/`.env` by default; a
`.env` with `JEV_API_KEY=...` is the normal development setup (see above).

Override the endpoint or model for one invocation without touching files:

```bash
cargo run -- --jev-endpoint http://127.0.0.1:8080 --jev-model jev-latest classify ~/Desktop/example.pdf
```

## Development stages

All six phases are implemented. A phase is complete only when its acceptance
criteria are met, not when its files exist; [`design/09-roadmap.md`](../design/09-roadmap.md)
records the per-item state.

| Phase | Status | What it added |
|---|---|---|
| 1 — Observe | implemented | `FileContext` generation from the filesystem and Spotlight |
| 2 — Normalize | implemented | Noise filtering, representation unification |
| 3 — Discover | implemented | Spotlight-based candidate discovery |
| 4 — Jev | implemented | Semantic classification over validated candidates |
| 5 — Execute | implemented | Transactional move, journal, undo |
| 6 — Automate | implemented | FSEvents watcher with debounce, dedup and stability check |

What each stage owns in code is the module map in
[`ARCHITECTURE.md`](ARCHITECTURE.md).

## Project structure

```text
src/
├── main.rs              # CLI entry point (clap), dispatch
├── lib.rs               # Library root: the module list
├── auth/                # Keychain access, key acquisition, non-TTY guidance
├── benchmark/           # TREC Robust04 harness + Phase 9 measurements (kaseifu-bench)
├── bin/
│   └── kaseifu_bench.rs  # The research binary's entry point
├── classifier/          # Jev adapter, pipeline, keywords, rules, mock
├── cluster/             # Folder grouping, naming, date buckets
├── completion/          # zsh completion generation, installation, refresh
├── config/              # User TOML, resolution order, storage paths
├── context/             # Phase 1 observation (FileContext)
├── discovery/           # Phase 3 candidate discovery
├── models/              # Shared data types
├── normalize/           # Phase 2 normalization
├── operations/          # Phase 5 plan, mover, organize, select, relocate, undo
├── platform/            # macOS: Spotlight, FSEvents, user folders
├── policy/              # AUTO MOVE / REVIEW / LEAVE decision
├── presentation/        # Renderers: rich panels, plain text, JSON
├── rename/              # Naming rules: document, image, video, folder, batch
├── repo_policy/         # .kaseifu.toml rules and the shared text reader
├── semantic/            # Foundation Models bridge + semantic provider
├── skill/               # Embedded agent skill + install/check/scan
├── storage/             # SQLite journal
├── upload/              # S3 transfer: plan, keys, credentials (issue #68)
├── watch/               # Phase 6 event coordinator and run loop
├── doctor.rs            # Environment diagnostics
└── uninstall.rs         # What kaseifu installed, and its removal

swift/
└── kaseifu_fm_bridge.swift   # C ABI bridge to Apple Foundation Models (build.rs)

config/
└── default.toml         # Built-in defaults (documentation; not read at runtime)

schemas/
├── file-context-v1.json
├── candidate-destination-v1.json
├── jev-decision-v1.json
└── fm-rename-v1.json   # Rust <-> Swift Foundation Models contract

scripts/
├── quality_check.sh     # The one quality gate: local and CI
├── complexity_report.py # Normalize, compare and baseline CC reports
└── test_complexity_report.py

tools/trec/              # Python ingest helpers for the benchmark corpus

assets/                  # Hero image and the benchmark charts

examples/
├── fm_bridge_smoke.rs   # What the Foundation Models bridge answers here
└── discovery_body_query.rs
tests/                   # Integration tests (mock Jev, isolated HOME, real binary)
reports/quality/         # Quality reports (git-ignored except baseline.json)

documents/
├── ARCHITECTURE.md
├── development.md
├── benchmark-environment.md
├── jev-api.md, JEV.md, MACOS.md
├── design/              # Per-phase design documents
├── plans/               # Planning and decision records (dev/ and user/)
└── reference/           # This reference set
```

The Foundation Models bridge is compiled by `build.rs` when the machine has a
Swift compiler and a macOS 26 SDK. It is weak-linked, so the binary still starts
on older systems and answers with an explicit `unavailable: <reason>` instead of
falling back to another model. Without a toolchain, or on an SDK where `import
FoundationModels` fails to typecheck, the build falls back to a Rust stub with
the same C ABI. Command Line Tools alone are a separate case: their SDK
typechecks the import, but the `@Generable` macro plugin ships only with Xcode,
so the bridge fails to compile. To see what the bridge answers on this machine:

```bash
cargo run --example fm_bridge_smoke
```

## Tests

```bash
cargo test --all-targets --all-features
cargo test --test v090_fm_bridge_test -- --ignored   # the inference path, only with Apple Intelligence
```

No live API key is needed: the suite uses mock Jev servers and an
in-memory secret store. Keychain tests use the reserved service id
`com.routeflags.kaseifu.jev.test` and never touch the production entry
`com.routeflags.kaseifu.jev` / `default` (verified by
`tests/v33_config_auth_test.rs`). The key-source tests inject a counting
store and assert zero `get`/`set`/`delete` calls for `env` mode
(`tests/key_source_test.rs`); the CLI tests run the real binary inside a
temporary directory with an isolated HOME and a deadline, so a regression
that reintroduces a blocking Keychain prompt fails instead of hanging
(`tests/key_source_cli_test.rs`).

## Quality gate and CI

One script runs every check, locally and in CI
(`.github/workflows/rust-quality.yml`, macOS runner):

```bash
bash scripts/quality_check.sh
```

The individual checks and the complexity policy are below.

What the script runs, in order (every step keeps its exit code, failures are
aggregated and the remaining checks still run):

| Step | Command | Gate |
|---|---|---|
| Formatting | `cargo fmt --all -- --check` | one violation fails |
| Lint | `cargo clippy --all-targets --all-features -- -D warnings` | one warning fails |
| Tests | `cargo test --all-targets --all-features` | one failure fails |
| Complexity | `rust-code-analysis-cli -m -p src -O json` then `python3 scripts/complexity_report.py normalize` | new or worsened CC 16+ fails |
| Baseline gate | `python3 scripts/complexity_report.py check --current reports/quality/complexity.json --baseline reports/quality/baseline.json` | see policy below |
| Report self-test | `python3 scripts/test_complexity_report.py` | the report script's own tests |
| TREC ingest tests | `python3 -m unittest discover -s tools/trec/tests -p 'test_*.py'` | synthetic archives only |
| Coverage | `cargo llvm-cov --all-features --summary-only` | report-only |

The final summary line is `OVERALL: PASS` or `OVERALL: FAIL`, and the exit code
follows it (0 / 1). Analyzers are pinned; `--locked` is required for both:

```bash
cargo install rust-code-analysis-cli --version 0.0.25 --locked
cargo install cargo-llvm-cov --version 0.9.1 --locked
```

Complexity policy (project-local thresholds, not official Rust limits):

- CC 1-10 Normal, 11-15 Review (warning), 16+ Refactor.
- Existing high-CC functions are tracked in `reports/quality/baseline.json` and
  never fail the gate by themselves; only **new** functions at CC 16+ or a
  **worsening** to CC 16+ fail.
- Cognitive complexity, function length and coverage are measured as warnings or
  reports only (staged rollout).
- Nesting depth is not measurable with the adopted analyzer, so no depth gate is
  enforced.
- Unmeasurable functions are excluded from statistics, never counted as CC 0.
- No live Jev API key is needed: the suite uses mocks.

Refresh the reviewed baseline after intentional refactoring:

```bash
bash scripts/quality_check.sh
python3 scripts/complexity_report.py baseline \
  --current reports/quality/complexity.json \
  --out reports/quality/baseline.json
```

Reports land in `reports/quality/` (git-ignored except `baseline.json`).

Coverage needs `llvm-cov` and `llvm-profdata` from the same LLVM major version
as the compiler: a raw profile written by a newer LLVM cannot be read by an
older one (`raw profile version mismatch`). The script honours
`LLVM_COV`/`LLVM_PROFDATA` when they are already set, otherwise it takes the
first pair whose major version matches `rustc -vV`'s `LLVM version:` line, from
the toolchain, Homebrew's LLVM (`/opt/homebrew/opt/llvm/bin`) and `PATH`, and
falls back to Xcode's copy only when nothing matches. The chosen tools and the
reason are the first lines of `reports/quality/logs/coverage.log`, so a failure
there says which pair was used.

### The CI workflow

`.github/workflows/rust-quality.yml` runs on every pull request and on every
push to `main`, on a `macos-latest` runner (Spotlight and the macOS APIs mean a
Linux runner cannot run the suite):

1. check out, install Rust `1.98.1` with `rustfmt`, `clippy` and
   `llvm-tools-preview`;
2. restore the build cache;
3. install `cargo-llvm-cov` 0.9.1 and `rust-code-analysis-cli` 0.0.25 (`--locked`);
4. run `bash scripts/quality_check.sh`;
5. upload `reports/quality` as an artifact, always.

No secrets are involved and no live API key is used.

A second workflow, `.github/workflows/homebrew-acceptance.yml`, checks the tap the
way a user installs it (tap, trust, install, run, formula test). It runs on
manual dispatch and weekly, not per pull request, and needs no secrets either.

## Contribution flow

There is no `CONTRIBUTING.md` in this repository; the flow is the one the
workflows and the agent instructions describe.

1. **Branch.** Do the work on a branch, not on `main`.
2. **Run the gate locally** before opening the pull request:
   `bash scripts/quality_check.sh`. A new function at CC 16+, a clippy warning or
   a failed test is a failure here rather than a review comment later.
3. **Open a pull request.** That is what triggers the quality workflow, so the
   first CI verdict is available before anything lands on `main`.
4. **Merge.** The same workflow runs again on `main` after the merge.

Landing goes through a pull request: a direct push to `main` skips the first
verdict, and is not how a change is meant to arrive. The repository's own agent
instructions in [`../AGENTS.md`](../../AGENTS.md) are stricter still - do not commit
or push unless explicitly asked - and they also define the verification loop for
implementation work. Read that file rather than a summary of it; this page
documents the developer setup, not the policy.

## Jev API mocks

`RealJevIntegration::new(endpoint, api_key)` plus `with_model(model)`
inject any base URL, so tests point the adapter at a local mock HTTP
server (see `tests/phase4_real_jev_adapter_test.rs`). Production code
prefers `RealJevIntegration::from_resolved(&resolved.jev)`; the legacy
`from_env()` constructor is kept for compatibility.

## Shell completion (developers)

`kaseifu completions zsh` prints the script; `--install` writes `_kaseifu`
into the first writable directory of the documented detection order (see
[`reference/cli/completions.md`](cli/completions.md)). Any other
command also refreshes the
installed script when it is missing or stale, best effort: failures never
change the exit code or the output, and the only diagnostic is
`[debug] completion refresh …` with `KASEIFU_DEBUG=1`.

When developing the CLI surface:

- `tests/completion_test.rs` asserts that the script carries every command
  from `--help`, that nested `auth`/`config` subcommands are present, and that
  no hidden command leaks. Run it after adding or hiding a command.
- Hidden commands are excluded by a zsh post-processor (`src/completion/zsh.rs`)
  because `clap_complete` renders hidden subcommands and `clap` cannot remove
  a subcommand from a tree (clap-rs/clap#1335). When upstream fixes this the
  filter becomes a no-op and can be deleted.
- Tests must never point at a real site-functions directory:
  `KASEIFU_COMPLETION_DIR` always addresses a temporary directory, or the
  library API is driven directly with an injected `RefreshPlan`.

## Resolution order (reference)

```text
CLI flags (--jev-endpoint, --jev-model)
  -> JEV_API_URL / JEV_API_BASE_URL / JEV_MODEL (environment)
  -> project-local .env (developers/CI)
  -> ~/Library/Application Support/kaseifu/config.toml + macOS Keychain
  -> application defaults (src/config/defaults.rs)

API key, selected by KASEIFU_KEY_SOURCE:
  auto     -> JEV_API_KEY (environment or .env) -> macOS Keychain
  env      -> JEV_API_KEY (environment or .env) only (never the Keychain)
  keychain -> macOS Keychain only (JEV_API_KEY ignored)
```

The API key is never accepted as a CLI argument (it would linger in shell
history) and is never written to TOML or logs.

## Local Jev mocks and the key check

`classify` / `organize` / `watch` resolve the key first. With a terminal and
no key configured they ask for it and store it where `KASEIFU_KEY_SOURCE`
keeps keys (Keychain for `auto`/`keychain`, `.env` for `env`); without a
terminal they fail fast with the commands that need no key (`inspect`,
`doctor`) and `kaseifu setup`. When pointing kaseifu at a local mock that
ignores authentication, set any dummy value, e.g.

```bash
JEV_API_KEY=dummy cargo run -- --jev-endpoint http://127.0.0.1:8080 classify file.pdf
```

The acquisition path is tested without a terminal: `auth::acquire` takes the
secret reader and the `SecretStore` as arguments, so tests inject both and
prove the storage location (`tests/v052_zero_config_key_test.rs`); the CLI
level uses a real PTY (`libc::openpty`) and never touches the developer's
`.env` or Keychain (`tests/v052_zero_config_cli_test.rs`).
