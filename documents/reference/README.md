[Back to the README](../../README.md) — the specifications of how kaseifu behaves today, as the code implements it. This file is the index of the reference set.

# Reference

These documents state rules, not tasks. They are written to be checked against
the source: every claim names the file that implements it, and a statement that
is not in the code does not belong here.

## Status words

Used throughout this directory wherever three kinds of behaviour could be
confused.

| Word | Meaning |
|---|---|
| **implemented** | Reachable in the shipped `kaseifu` binary; the file that implements it is named. |
| **benchmark-only** | Reachable only through the research binary `kaseifu-bench`; no `kaseifu` command or setting selects it. |
| **planned / not implemented** | Designed or discussed in `../plans/`, absent from the code. |

## Files

| File | The question it answers |
|---|---|
| [cli.md](cli.md) | What can I run, with which options and defaults, what does it print, and what does it refuse? Index of one page per command. |
| [discovery.md](discovery.md) | How does kaseifu decide which folders are candidate destinations? |
| [safety.md](safety.md) | What is allowed to move a file, what is never sent anywhere, and what fails closed? |
| [benchmark.md](benchmark.md) | What does the TREC Robust04 comparison measure, what do its numbers mean, and where is the labelled corpus that gates body-query rules? |

## Neighbouring documents

| Document | What it is |
|---|---|
| [architecture.md](architecture.md) | The pipeline as built, the module map, the formats classified today. |
| [development.md](development.md) | Build, test, quality gate, CI, resolution order, test seams. |
| [../benchmark-environment.md](../benchmark-environment.md) | The guest VM runbook: build, verify, scatter, drive the benchmark. |
| [../design/README.md](../design/README.md) | The phase design record (Phase 1-6); implementation status is tracked in [../design/09-roadmap.md](../design/09-roadmap.md). |
| [the plans directory](../plans/) | Planning and decision records, including the aggregate benchmark report in `../plans/dev/`. |
| [../../CHANGELOG.md](../../CHANGELOG.md) | When a rule changed and which issue decided it. |

## Where usage lives

The reference states what happens. Task-oriented walkthroughs (install, first
run, configuration recipes, what to check when something fails) belong to the
guides: [installation](../guides/installation.md), [usage](../guides/usage.md),
[configuration](../guides/configuration.md),
[troubleshooting](../guides/troubleshooting.md).
