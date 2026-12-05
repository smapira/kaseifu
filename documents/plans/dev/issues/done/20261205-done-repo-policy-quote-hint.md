# `.kaseifu.toml` のクォート漏れに次の一手を出す（GitHub #60） - done

- status: done
- completed: 2026-12-05
- milestone: M4 - Measurement and release hygiene
- next owner: none（マージ時に検証）
- blocker: none
- 出典: 広報側の VHS デモ録画の実測（2026-12-05）、[GitHub issue #60](https://github.com/smapira/kaseifu/issues/60)

## 問題

リポジトリポリシーを書く正規の入口はエディタでの手書きだけ。`kaseifu config set`
はユーザー設定にしか触れず、`.kaseifu.toml` は書かない（意図した安全側の設計）。
そのため、TOML を機械的に組み立てる側がクォートを落とすと、位置は出るが
「値をクォートする」という次の一手が出ず、作者ごとに同じ失敗を繰り返していた。

```text
Error: repository policy /Users/Shared/demo/.kaseifu.toml

Caused by:
    0: parse repository policy TOML
    1: TOML parse error at line 2, column 8
       2 | name = notes-to-inbox
         |        ^
       invalid string
       expected `"`, `'`
```

## 変更

- `src/repo_policy/mod.rs`: `UNQUOTED_STRING_HINT`（1 行）と `is_unquoted_string`（パーサーの
  `invalid string` だけを見る判定）。
- `src/main.rs`: `main` が `ExitCode` を返し、失敗時に `Error: ...` の後ろへヒントを 1 行だけ出す。
  エラー本文・位置・終了コードは変わらない（従来の `Result` main と同じ書式・同じ 1）。
- `documents/guides/usage.md`: リポジトリポリシー節に両方のクォート形式と、クォート無しの
  ときの挙動を追記。
- `tests/v140_repo_policy_quote_hint_test.rs`（4 件）: クォート無しでヒント 1 行・終了 1、
  クォート済みとリテラル文字列で出力不変・ヒント無し、別のパース失敗でヒント無し。

## 検証

| コマンド | 結果 |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --all-targets --all-features -- -D warnings` | PASS（0 warnings） |
| `cargo test --all-targets --all-features` | 1385 passed, 0 failed（新規 4 件を含む） |
| 手動（隔離 HOME、`/Users/Shared/...`） | クォート無しで終了 1・ヒントが最終行、クォート済みで dry run が通る |

## 案B（実装した）

`kaseifu policy add` / `policy list`。**`configuration.md` の「never writes」を
「自分からは書かない。`--write` を明示したときだけ 1 ルール追記する」に改めた**。
追記のみ・クォートはコマンド側・全体再パース検証・失敗時ロールバック・
`--dry-run` 相当の既定（プレビュー）という条件で実装した。
詳細は [計画書](../20261205b-policy-add.md)、参照は
[cli/policy.md](../../../reference/cli/policy.md)。
