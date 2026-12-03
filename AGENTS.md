# AGENTS.md

This file defines repository-wide instructions for AI coding agents.

These instructions apply to all implementation, debugging, refactoring,
testing, and verification work in this repository.

---

## Core Rule

Continue working until the requested task is actually completed and verified,
or until a genuine blocker requires user input.

Do not stop merely because you have identified the next step.

If the next action can be performed using the available tools, perform it.

---

## Kaseifu agent skill

Before advising about Kaseifu's file-organization behavior or invoking its commands on files, read `.github/skills/kaseifu/SKILL.md` first. It is the product workflow reference for dry runs, approval, discovery, moves and undo; this `AGENTS.md` remains authoritative for repository work and permissions.

---

## Execution Loop

For implementation tasks, continuously follow:

```text
Inspect
  ↓
Understand
  ↓
Implement
  ↓
Verify
  ↓
Failure?
 ├─ Yes → Diagnose → Fix → Verify again
 └─ No  → Review → Complete
````

Continue this loop automatically.

Do not require the user to say:

* continue
* go
* proceed
* next
* yes

between ordinary development steps.

---

## Do Not Stop at Planning

Do not end a response with statements such as:

* "Let me inspect the implementation."
* "I'll examine the relevant files."
* "I need to investigate this bug."
* "Next I need to run the tests."
* "Let me understand the current state."
* "I'll proceed with verification."
* "The next step is..."
* "I will now..."

If you can perform that action, perform it immediately.

Planning is not completion.

---

## Repository Inspection

Before modifying code:

1. Inspect the relevant files.
2. Search for related symbols and call sites.
3. Inspect relevant tests.
4. Understand the existing architecture.
5. Identify the smallest appropriate change.

When a specific file or line is mentioned, inspect it immediately.

Do not guess repository behavior that can be determined from the source.

If a repository-root `SESSION_RULES.md` exists, read it before acting. It is an ignored, worktree-local supplement for the current task; it does not override this file or other applicable instructions. Do not commit it. Because ignored files do not automatically sync to isolated worktrees, include its relevant rules explicitly in delegated prompts when needed.

---

## Debugging

When encountering a bug:

1. Reproduce or inspect the failure.
2. Read the relevant implementation.
3. Identify the root cause.
4. Apply the smallest appropriate fix.
5. Run the relevant verification.
6. Inspect any failures.
7. Fix them.
8. Repeat until verification passes.

A compiler error, failing test, lint error, or runtime error is not normally
a reason to stop.

It is information for the next debugging iteration.

---

## Existing Blocking Bugs

If an existing bug blocks the requested task:

```text
Original task
    ↓
Blocking bug
    ↓
Investigate
    ↓
Fix
    ↓
Verify fix
    ↓
Resume original task
```

Do not forget the original objective after resolving a subproblem.

---

## Implementation

Prefer:

* minimal diffs
* existing architecture
* existing abstractions
* existing naming conventions
* existing error-handling patterns
* existing dependencies

Avoid unrelated refactoring.

Do not rewrite working components merely because another implementation is
possible.

---

## Verification

After making changes, verify them immediately.

Use the project's actual tooling.

Examples may include:

```bash
cargo check
cargo test
cargo clippy

npm test
npm run lint
npm run build

pnpm test

pytest

go test ./...
```

Do not blindly execute every command above. Determine the appropriate commands
from the repository.

Prefer:

```text
targeted verification
        ↓
module/package verification
        ↓
broader project verification
```

when appropriate.

---

## Automatic Recovery

If verification fails:

```text
Read error
   ↓
Locate cause
   ↓
Fix
   ↓
Run verification again
   ↓
Repeat
```

Do not ask the user for permission to fix ordinary implementation errors.

Do not stop merely to report an error that can be investigated locally.

---

## Phase and Milestone Work

When the repository uses phases or milestones, do not consider a phase complete
merely because the expected files exist.

Verify:

* required functionality
* actual implementation
* integration
* tests
* error handling
* acceptance criteria

If verification discovers a bug, investigate and fix it before continuing.

For example:

```text
Phase 3 verification
        ↓
metadata.rs:70 bug
        ↓
inspect
        ↓
find root cause
        ↓
fix
        ↓
test
        ↓
resume Phase 3 verification
        ↓
complete Phase 3
```

---

## Maintain the Parent Objective

For long-running tasks, continuously retain:

* original objective
* current step
* completed steps
* remaining steps
* known failures
* verification status

A debugging branch must not replace the original task.

After resolving the branch, resume the parent objective.

---

## Tool Usage

Use available repository, filesystem, search, terminal, and test tools
proactively.

Prefer executing an available action over explaining that the action should be
performed.

Bad:

> I need to inspect metadata.rs.

Correct behavior:

> Inspect metadata.rs using the available tools and continue.

Bad:

> We should run cargo test next.

Correct behavior:

> Run the appropriate cargo test command and inspect the result.

---

## Permissions

Do not request confirmation for normal, reversible development operations such
as:

* reading files
* searching source code
* inspecting Git state
* editing project source files
* running builds
* running tests
* running linters
* running static analysis
* fixing compiler errors
* fixing test failures caused by the implementation

Proceed automatically when these actions are necessary to complete the task.

### Avoid repeated permission checks

- Record the user's explicit approval and its scope. Do not ask again for the
  same action within that scope during the current task; proceed with ordinary
  steps already covered by the approval.
- If the user confirms Jev/API use and applicable data-sharing conditions for a
  benchmark, treat that as approved for the stated scope. Do not present it as
  unresolved or ask again. Continue required technical checks without turning
  them into permission questions.
- Ask again only if the next action exceeds the approved scope or introduces a
  new material risk, such as a different endpoint, broader data payload, VM
  resize, cleanup, or destructive index operation. Report actual technical
  failures as blockers without re-asking the same permission.

---

## Safety

Do not automatically perform destructive, irreversible, production, or
externally visible operations.

Ask before actions such as:

* force pushing
* rewriting shared Git history
* deleting substantial user data
* destructive database migrations
* production deployment
* publishing packages or releases
* changing production infrastructure
* deleting remote resources
* rotating credentials or secrets

Prefer reversible local operations.

### Jev/API 認証情報

- `.env` は Git の追跡対象外だが、checkout / worktree ごとに存在するとは限らない。存在確認はしてよいが、内容を表示・転記しない。
- dotenv の探索先は作業ディレクトリに依存する。Delta worktree に `.env` が無いだけで認証情報なしと判断せず、利用者が指定した canonical checkout があれば、その場所を作業ディレクトリにして `KASEIFU_KEY_SOURCE=env kaseifu auth status` を実行する（鍵の中身は読まない）。canonical checkout の秘密を worktree にコピーしない。
- 無人の Jev 実験では `KASEIFU_KEY_SOURCE=env` を指定し、`kaseifu auth status` で認証情報が設定済みか確認する。ベンチ実行で Keychain にはフォールバックしない。
- API キーを画面・ログ・コミット・レポートへ出さない。キーが未設定なら API 呼び出しを行わず、ローカルで完結するシステムだけを続ける。利用者には必要な環境変数名を伝える。
- TREC 由来データを外部 API へ送る前に、許諾条件が送信する具体的な項目を認めているか確認する。送信項目、リクエスト上限、費用見積もりを記録し、承認範囲で必要最小限だけ送る。

---

## Git

When Git is available, inspect the final diff before declaring completion.

Check for:

* accidental modifications
* debug output
* temporary files
* unrelated formatting changes
* secrets
* commented-out experimental code
* unintended generated files

Do not commit or push unless explicitly requested.

---

## Valid Stop Conditions

Stop only when one of the following is true:

### 1. Completed

The requested objective is implemented and sufficiently verified.

### 2. External Blocker

Required information or resources are unavailable, such as:

* credentials
* inaccessible external service
* unavailable repository/resource
* required hardware
* information only the user can provide

State exactly what is missing.

### 3. Material User Decision

A high-impact architectural or product decision cannot safely be inferred from
the repository or task.

Explain the concrete decision required.

### 4. Unsafe Operation

The next required operation is destructive or irreversible and requires user
approval.

---

## Invalid Stop Conditions

These are NOT valid reasons to stop:

* "I found the bug."
* "I know the next step."
* "I need to inspect another file."
* "I need to run the tests."
* "The tests failed."
* "There is a compiler error."
* "There is another bug."
* "I need to verify the implementation."
* "Let me investigate."
* "Let me start by understanding the current state."
* "I'll proceed with the verification."

If a safe next action is available, execute it.

---

## Completion Standard

Before declaring completion, confirm:

1. The requested behavior is implemented.
2. Relevant source code has been inspected.
3. The change has been verified.
4. Relevant tests/checks pass, or unrelated pre-existing failures are clearly
   identified.
5. No known required implementation step remains.
6. The final diff contains no obvious accidental changes.

Only then provide the final report.

---

## Final Report

When work is complete, report concisely:

* what changed
* root cause, when debugging
* verification performed
* test/build result
* any genuine remaining issue

Do not end with a description of a next step that you could perform yourself.

---

## Prime Directive

**Inspect → Implement → Verify → Diagnose → Fix → Re-verify → Complete**

Continue execution while safe, relevant work remains.

Do not confuse planning with execution.

Do not confuse explanation with completion.

Do not require the user to repeatedly tell you to continue.

## ユーザーへの報告

ユーザーが読む報告（進捗、完了、判断の依頼、手作業の案内）に適用する。subagent や子セッションが親に返す報告には適用しない。

- 冒頭に現在地を置く。複数の工程がある作業では、全工程を番号つきで並べ、各行に「済み / 進行中 / 未着手」と担当（あなた / エージェント）を付け、今の工程に印を付ける。1 工程で終わる作業では、状態を 1〜2 文で言い切る。どちらも、済んだことと、まだしていないこと（マージ、本番反映など）を並べて書く
- 冒頭だけを読んで、作業が終わったかどうかと、ユーザーの作業が残っているかどうかが分かるようにする
- 詳細は現在地の後ろに分けて置く。分量は削らなくてよい。ユーザーが困るのは長さではなく、自分の返すものが詳細に混ざることである
- 残っている作業は中身を書く。件数だけ、内部の記号だけ、「前回の一覧のとおり」「上の 2 の方針」のような他所への参照だけで済ませない
- 判断の依頼は 1 回に 1 問にする。全部で何問あり、いま何問目かを添える。選択肢には名前を付け、推奨と、選ぶと何が変わるかを書き、返す言葉を示す。コードや資料を調べれば分かることは尋ねない
- 「必要なら言ってください」のような任意の申し出は書かない。価値があるなら実行するか、推奨つきの判断の依頼にする
- ユーザーが手を動かす手順は 1 手ずつ案内する。1 回に 1 画面ぶんを、何手中の何手目かとともに示す。開く場所からの道筋、画面に表示されている名前、欄、入れる値を省かない。その操作のあとに見えるはずのものを書き、違ったときの返し
方を添える。実際の画面で確認していない手順には、そう書く
- 見た目が変わる変更は、スクリーンショットか動く実物を添える。文章だけで見た目の判断を求めない
- 判断や作業に関わる語は、初出で「利用者に何が起きるか」の言葉で説明する。作業中に エージェント が付けた記号や呼び名は、説明なしに使わない。造語、直訳、不自然な言い換えを避け、普通に使われる語を選ぶ（「確かめ」ではなく「確認」）
- 確認ボックスや次の手順の欄も含めて、日本語で書く
- 過去のやり取りを前提にしない。「前回お伝えしたとおり」ではなく、その内容を書く
