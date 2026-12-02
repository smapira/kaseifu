# repo policy の本文マッチ（#41）実装計画（2026-11-28）

> **状態: 実装済み（IMPLEMENTED）— 2026-11-28**
>
> 親から確定した 9 点の決定を受けて実装した。以下の本文は「実装前の設計ドラフト」を
> 最終決定に合わせて更新したもので、実装は同じ範囲に収まっている。
>
> - 変更ファイル: `src/repo_policy/mod.rs`, `src/repo_policy/toml.rs`,
>   `tests/v125_repo_policy_content_test.rs`（新規）、`README.md`, 2 つの `SKILL.md`,
>   `CHANGELOG.md`
> - 中断時に退避したパッチ `target/paused/20261128-issue-41-wip.patch` は使い終わったので残置
>   （復元用ではなく記録用）
> - テスト: 単体 12 本（新規）、統合 7 本（新規）。既存の `tests/v111_repo_policy_test.rs` 17 本も緑
> - issue への追記は行っていない（別 worker が #41 / #42 の issue を扱うため）

- 対象: `smapira/kaseifu` issue #41（#16 の選択肢 B）
- 決定: 単一文字列・AND・大文字小文字を区別するリテラル子串・UTF-8 の text/Markdown のみ・
  失敗は非マッチ・opt-in ルールのみ読み取り（1 評価 1 回、永続キャッシュなし）・
  診断は既存の `reason` のみ・フィールド無しは従来どおり
- 制約: コミット・push・PR・リリース・live API なし。未コミットの TREC 変更に触れない

| 項目 | 決定 |
|---|---|
| フィールド名 | `match_text_contains`（**単一の文字列**。配列は policy エラー） |
| 組合せ | 既存のパス条件と AND。`match_glob` は引き続き必須 |
| マッチング | 大文字小文字を区別するリテラル子串。トリム・正規化なし |
| 対象形式 | UTF-8 の `.txt` / `.md` / `.markdown` のみ（拡張子で判定、大文字小文字を無視） |
| PDF / OCR / メディア | 対象外（別 issue #42 で扱う） |
| サイズ上限 | 1 MiB（1,048,576 bytes）。超えるファイルは開かない |
| 失敗時 | 未対応形式 / 読めない / 通常ファイルでない / 上限超え / 空テキスト → **その rule は不一致**。
  「本文条件が無い」とも「パスだけで一致」とも解釈しない |
| キャッシュ | 永続キャッシュなし。1 回の評価の中でだけメモリに保持 |
| 説明表示 | 既存の `reason` のみ。本文・スニペット・新しいキーを追加しない |
| 旧バージョン | 新フィールドを知らないバイナリはロード時点で拒否（現行の未知キー拒否）。fail-closed |

## 2. BDD タスク分解

### T1: パーサ / 検証

| # | 分類 | 入力 | 期待 |
|---|---|---|---|
| T1-1 | 正常 | `match_text_contains = "commissioned for thch-vape"` | ロードできる |
| T1-2 | 正常 | `match_text_contains = ["a", "b"]` | 全件が必要（AND） |
| T1-3 | 異常 | `match_text_contains = ""` | ロード時に拒否（フィールド名を含むメッセージ） |
| T1-4 | 異常 | `match_glob` 無し + `match_text_contains` のみ | 従来どおり拒否（`match_glob` は必須） |
| T1-5 | 異常 | `match_text_contains` の綴り違い | 未知キーとして拒否（従来の `deny_unknown_fields`） |

### T2: マッチング（パス先行・呼び出し回数で固定）

| # | 分類 | 入力 | 期待 |
|---|---|---|---|
| T2-1 | 正常 | フィールドなしの rule、パスが合う `.md` | 一致。テキスト読み出しは **0 回**（記録する seam で検証） |
| T2-2 | 正常 | フィールドありの rule、パスと本文が合う | 一致。読み出しは **1 回** |
| T2-3 | 正常 | フィールドあり、パスは合うが本文が合わない | 不一致。次の rule へ |
| T2-4 | 境界 | フィールドあり、パスが合わない | 不一致。読み出しは **0 回**（パス先行の証拠） |
| T2-5 | 異常 | 未対応拡張子（`.pdf`） | 不一致。パスだけでは一致しない |
| T2-6 | 異常 | 読めないファイル（mode 000） | 不一致。エラーで実行を止めない |
| T2-7 | 境界 | 1 MiB 超の `.md` | 不一致。読み出しは 0 回（metadata で判定） |
| T2-8 | 境界 | 空の `.md` | 不一致 |
| T2-9 | 正常 | 同一パスで本文だけ違う 2 ファイル | 満たす方だけ一致 |

### T3: 表示（変更なし）

最終決定により、表示は**一切変えない**（診断は既存の `reason` のみ）。

| # | 分類 | 入力 | 期待 |
|---|---|---|---|
| T3-1 | 正常 | 本文条件が効いた rule hit（text） | `Rule` / `Match` / `Destination` / `Reason` の 4 行だけ。本文は出ない |
| T3-2 | 正常 | 本文条件が無い rule hit（text） | 従来と同じ見た目 |
| T3-3 | 正常 | 本文条件が効いた rule hit（`--format json`） | `rule` のキーは `name` / `match_glob` / `destination` / `reason` の 4 つだけ |
| T3-4 | 正常 | 出力全体 | 本文の文字列がどこにも出ない |

### T4: パスだけで一致する既存 policy の不変

| # | 分類 | 入力 | 期待 |
|---|---|---|---|
| T4-1 | 正常 | 既存の `tests/v111_repo_policy_test.rs` の B1〜B9 | 全件そのまま通る |
| T4-2 | 正常 | `match_contains` だけの rule | 挙動不変 |

## 3. 実装方針

- `src/repo_policy/toml.rs`: `RuleEntry` に `match_text_contains: Option<OneOrMany>` を追加
- `src/repo_policy/mod.rs`:
  - `Rule` に `match_text_contains: Vec<String>` を追加
  - `RuleText` トレイト（`fn read(&self, path: &Path) -> Option<String>`）を導入。
    **フィールドが空の rule たどパス条件通過後に呼ばれない**構造にする（早期 return）
  - 本番実装 `LocalRuleText`（拡張子判定 → metadata で上限 → 読み出し）
  - `matching_rule(&self, file: &Path, relative: &str, text: &dyn RuleText)` に変更
  - `RuleMatch` に `content_matched: bool` を追加（既存の構築箇所とテストを更新）
- `src/presentation/renderers/organize.rs`: `rule_lines` に `Content` 行（`content_matched` のときだけ）、
  `json_report` の `rule` に `match_text`（`content_matched` のときだけ）
- `tests/v125_repo_policy_content_test.rs`: 統合テスト（T2 のうち層をまたぐものと T3）

## 4. 検証手順（QA）

1. `cargo fmt --all -- --check`
2. `cargo clippy --all-targets --all-features -- -D warnings`
3. `cargo test --all-targets`（既存 1197 件 + 新規 19 件）
4. `bash scripts/quality_check.sh`（baseline-gate は owner の `load_jev_preflight` で既に落ちている）
5. `git status` で `src/benchmark/**` に差分が無いことを確認

## 5. 実装記録

| 項目 | 内容 |
|---|---|
| 単体テスト | `src/repo_policy/mod.rs` に 12 本追加（no-I/O の panicking reader、呼び出し回数、大小文字、パス先行、失敗は非マッチ、単一文字列の検証、拡張子判定、メモリ再利用、別ファイルへの非回答、サイズ上限） |
| 統合テスト | `tests/v125_repo_policy_content_test.rs` 7 本（読めないファイル + パスだけの rule、本文一致、本文不一致で次の rule、PDF、1 MiB 超、JSON のキー集合、dry-run の計画） |
| 既存の不変 | `tests/v111_repo_policy_test.rs` 17 本がそのまま緑 |
| red 確認 | 本文比較を一時的に無効化すると、単体 3 本と統合 1 本が失敗することを確認 |
| 残件（今回の範囲外） | メディア（画像 / 動画 / PDF）対応は #42。永続キャッシュ、一致位置の表示、スキーマバージョン印も未対応 |

> 追記（2026-12-01）: 上の「残件」のうち **兄弟ファイル** の扱いは #16 の
> 残り半分として決着した。結論は「対応しない」（パスと、そのファイル自身の本文
> だけを根拠にする）。決定と理由、再検討の条件は
> [`20261201c-repo-policy-sibling-evidence.md`](20261201c-repo-policy-sibling-evidence.md)
> にある。この文書の結論は当時のまま変えない。

## 独立レビューの指摘と修正（2026-11-28）

レビューは 10 項目すべてを実コードで確認し、1 件だけ欠陥を出した（他は合格）。

**D1（修正済み）: 不正な UTF-8 が「置換して読む」になっていた。**
`read_supported_text` は `String::from_utf8_lossy` で読んでいたため、決定 4（UTF-8 のプレーンテキストのみ）と
決定 6（読めないものは不一致）に反し、バイナリ混じりの `.md` が針の文字列を含むと内容一致として扱われ得た。
`String::from_utf8(bytes).ok()?` に変更し、次の 2 本で固定した。

- `the_local_reader_refuses_what_cannot_be_evidence` に `binary.md`（`\xff\xfe needle text \x80`）を追加。
- `v125_a_file_that_is_not_utf8_is_never_content_matched`（統合）: 内容ルールの後ろにパスのみのルールを置き、
  不正 UTF-8 ではパスのみのルールが選ばれることを確認。

あわせて、モジュール文書の「invalid bytes replaced」という記述と、`MATCH_TEXT_MAX_BYTES` の
「metadata で先に判定」という記述を実装に合わせて直した（読み出し側の上限も明記）。

**未対応（意図的）**: レビューの軽微な指摘のうち、`reads_text` の未使用、`validate_contains` の非対称、
opt-in ルールごとの本文 clone（≤1 MiB）は、挙動に影響しないため今回は触っていない。
