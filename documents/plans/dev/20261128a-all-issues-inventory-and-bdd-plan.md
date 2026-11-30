# 全 issue の棚卸しと BDD 実装計画（2026-11-28）

- 対象リポジトリ: `smapira/kaseifu`
- 起点: `main` = `d4f12a4` (v0.16.0) + 作業ツリー上の未コミット TREC/JeV/benchmark 変更
- 役割: Product Manager（棚卸し・タスク分解・計画・検証の調整）
- 制約: push / PR / release / tag / 共有 `main` への直接変更は行わない。コミットも別途許可があるまで行わない

## 0. この計画の位置づけ

owner の依頼は「`smapira/kaseifu` の全 open issue の実装を product-manager ワークフローに載せる」こと。
同時に、owner から **benchmark（`src/benchmark/**`）と TREC 実験操作は別 worker が実行中なので、
重なる変更を親と調整するまで開始しない** という指示を受けている。

したがってこの計画は 2 層になっている。

1. **全 36 open/closed issue の棚卸し・BDD 分解・依存関係**（この文書の 1〜4 章。引き継ぎ用の正本）
2. **今回実装する独立スライス**（5 章。#29 の修正と #27 / #28 の完了検証）

`src/benchmark/**` と `tools/trec/**` に触れる issue（#30〜#40, #23 の計測部分, #24 の計測ハーネス）は
**計画のみ**を書き、コード変更は benchmark worker の報告後に回す。

## 1. issue 在庫（全 36 件、2026-11-28 時点）

`gh issue list --state all` の結果。**open 20 / closed 16**。

- #27 / #28 は owner の承認を得て `completed` として閉じた（実装済みの確認結果は 8.3）。
- #41 は本作業中（2026-11-28T07:38:48Z）に、#16 の選択肢 B を実装 issue として切り出したもの。
- #42（2026-11-28T07:48:31Z）は #41 の続きとして、画像・動画・PDF などのメディアを本文マッチの
  対象に広げる issue。別 worker が作成し、設計判断が必要なので**本作業の対象外**。
- #43（2026-11-28T08:14:24Z）は条件 A の Discovery 観測（Candidate Hit@100 = 0.00）の記録。原因究明は #47。
- #46（2026-11-28T08:44:00Z）は guest の索引準備と B〜D 用の容量確保（読み取り専用の事前確認）。#44 の B〜D を塞いでいる。
- #47（2026-11-28 作成）は Discovery のオフライン反復実験の追跡 issue。**本作業では計画のみ**（8.9）。
- #38 は別 worker が close 済み（closed 16 件に含む）。#29 は修正済みだが **open のまま**（close は owner の操作）。

### 1.1 Open（19 件）

| # | 種別 | 題名（要約） | 領域 | 今回の扱い |
|---|---|---|---|---|
| 16 | 判断待ち | repo policy の rule がファイル本文も根拠にできるべきか | repo_policy | 判断記録として open のまま（#41 が選択肢 B を切り出し済み） |
| 23 | enhancement | discovery の探索スコープを watch/config へ、係数を実索引で校正 | discovery + benchmark | 保留（計測が `src/benchmark/` に触れる） |
| 24 | enhancement | prior 候補の提示（並び順・reason・Jev ペイロード） | discovery / models / benchmark | 保留（#23 と順序依存、計測ハーネスが benchmark 配下） |
| 27 | enhancement | cluster の生成先を既定で OS 標準ディレクトリに | cluster | **closed**（実装済みを確認して完了） |
| 28 | enhancement | cluster は既定でディレクトリを作らない（`--create-dir` で明示） | cluster | **closed**（実装済みを確認して完了） |
| 29 | bug | cluster の already-placed 判定が親ディレクトリで行われる | cluster | **修正済み・検証済み**（close は owner） |
| 30 | bug | 実行中止時に途中結果と使用量が保存されない | benchmark | **未着手**（次グループの先頭） |
| 31 | bug | 不正な Jev 応答が transport 失敗として数えられる | benchmark | **未着手**（#30 と同時に直す） |
| 32 | bug | payload の候補列と rerank の shortlist が別々に作られる | benchmark | **今回実装**（正準ビルダー） |
| 33 | bug | 有効入力 0 件でも dry-run / live が成功する | benchmark | **未着手**（#30 と同時に直す） |
| 34 | bug | `--format json` の stdout にログが混ざる | benchmark | **今回修正**（成功経路のテストは残件） |
| 35 | bug | live jev が preflight 検証より先に資格情報を解決する | benchmark | **未着手**（資格情報の扱いを含むため特に慎重に） |
| 36 | bug | 文書 ID を含む sidecar / run JSON / CSV が 0600 でない | benchmark | **今回修正**（実行で 0644 を実測） |
| 37 | enhancement | jev フラグの競合と無関係システムでの指定が黙って無視される | benchmark | **今回修正** |
| 38 | bug | gate の Spotlight クエリに docno 由来のファイル名を無検証で埋め込む | benchmark | **closed**（別 worker） |
| 39 | bug | tools/trec のリポジトリ内判定だけ大文字小文字を区別する | tools/trec | **今回修正**（worker の実行完了後） |
| 40 | bug | `<TEXT>` 抽出の保証と Debug の秘匿範囲が記述と一致しない | benchmark | **今回修正** |
| 41 | enhancement | repo policy に任意指定の本文マッチを追加（#16 の選択肢 B） | repo_policy | **今回実装**（単一文字列・text/Markdown のみ） |
| 42 | enhancement | 本文マッチをメディア（画像・動画・PDF）に広げる（#41 の続き） | repo_policy | 対象外（設計判断が必要。別 worker が管理） |
| 43 | 記録 | 条件 A で Kaseifu Discovery の Candidate Hit@100 が 0.00 | benchmark | 対象外（観測記録。反復実験は #47） |
| 44 | 記録 | TREC Robust04 の要求と実測の差分（A〜D マトリクス、同一候補での再順位付け、コーパス規模と遅延） | benchmark | **44-1 実装済み**（同一候補の採点）。測定は guest のみ・容量待ち |
| 47 | enhancement | Discovery のオフライン反復実験（1 回に 1 信号、qrels は採点のみ、guest のみ） | discovery | **計画済み・待機**（benchmark worker の in-flight 完了後。8.6） |

### 1.2 Closed（15 件・再オープンしない）

`#11` `#12` `#13` `#14` `#15` `#17` `#18` `#19` `#20` `#21` `#22` `#25` `#26`
`#27` `#28`（2026-11-28 に owner 承認のもと `completed` で閉じた。実装は v0.16.0 に含まれる）

closed の issue は今回の作業対象外。実装・再オープンのどちらも行わない。

## 2. 既存作業との重なり（重複実装を避けるための確認結果）

### 2.1 未コミットの TREC 作業（owner の進行中変更）

`git status` の時点で次が未コミット。**これらは owner の作業であり、reset / clean / 上書きしない。**

- 変更: `src/benchmark/{cli,gate,mod,run,scatter,systems}.rs`, `src/classifier/jev.rs`, `src/models/decision.rs`,
  `tests/v090_trec_benchmark_test.rs`, `scripts/quality_check.sh`, `README.md`, `AGENTS.md`, `.gitignore`,
  `documents/plans/user/20261014b.md`
- 追加: `tools/`（TREC 取り込み）, `tests/v016_trec_*.rs`（3 本）, `documents/plans/dev/2026112{6,7}-*.md`（4 本）,
  `documents/plans/user/20261125.md`, `assets/trec-pilot-hit1.svg`

`AGENTS.md` / `.gitignore` / `SESSION_RULES.md` は owner の指示により触らない。

### 2.2 issue と既存変更の対応（重複の判定）

| issue | 既存変更の中身 | 判定 |
|---|---|---|
| #30〜#38, #40 | `run.rs` / `cli.rs` / `systems.rs` / `gate.rs` / `mod.rs` / `scatter.rs` が大きく書き換わっている | **同じ関数群**。並行して触ると衝突する。benchmark worker の担当 |
| #39 | `tools/trec/ingest_trec_shards.py` は今回追加された未追跡ファイル | 新規ツール。worker が実行に使う可能性があるため保留 |
| #29 | `src/cluster/mod.rs`（未変更） | **独立**。今回実施 |
| #27 / #28 | v0.16.0 で実装済み（`ClusterOptions::create_dir` / `DestinationBase` / CLI `--create-dir`） | **独立**。今回検証 |
| #24 | `src/models/decision.rs` が未コミットで変更済み | 触ると owner の変更と混ざる。保留 |

### 2.3 既に実装済みの issue（#27 / #28）

コードと文書の双方を確認した。**未実装の受け入れ条件は見つからなかった。**

- `src/cluster/mod.rs:44` `DestinationBase`（`default_dirs` / `to` / `in_place`）
- `src/cluster/mod.rs:104` `ClusterOptions::create_dir`（既定 `false`）
- `src/cluster/mod.rs:388` `plan_into_existing`（既定: 既存ディレクトリへ入れるだけ）
- `src/cluster/mod.rs:656` `create_base` / `:668` `kind_root` / `:739` `default_dir`（型 → OS 標準ディレクトリ）
- `src/cluster/mod.rs:440` `missing_roots_error`（標準ディレクトリが無いときの明示エラー）
- `src/main.rs` の `Cluster`: `--create-dir`、`--min/--max/--by-type/--name-source` に `requires = "create_dir"`、
  `--in-place` に `conflicts_with = "to"` + `requires = "create_dir"`
- `CHANGELOG.md` 0.16.0 に破壊的変更として記載、`README.md` / `.github/skills/kaseifu/SKILL.md` /
  `src/skill/kaseifu/SKILL.md` / `documents/plans/dev/20261109a-cluster-destination.md` も更新済み

→ 実装は完了している。**issue を閉じるかどうかは owner の操作**なので、本作業では閉じない。

## 3. フェーズ分割と依存関係

```text
Phase A（今回・独立）          Phase B（benchmark worker 完了後）      Phase C（owner 判断）
  #29 cluster 判定修正            #30 中止時の部分保存                   #16 本文マッチの是非
  #27/#28 の完了検証              #31 invalid-response の分類
                                  #33 eligible 0 の拒否
                                  #34 JSON stdout の分離
                                  #35 preflight 先行 + env-only
                                  #36 0600 の徹底
                                  #37 flag の排他
                                  #38 docno のクエリ安全性
                                  #40 本文抽出と Debug の整合
                                  #39 tools/trec の包含判定
                                       ↓
                                  #32 候補ビルダーの一本化
                                       ↓
                                  #23 スコープ + 係数校正
                                       ↓
                                  #24 prior の提示（#23 と版を記録して比較）
```

依存の理由:

- **#30 は他の多くの修正の土台**。中止時に部分結果を残す仕組みが無いと、#31 / #33 の「停止理由を残す」を
  検証する先が無い。まず #30 → 次に #31 / #33。
- **#35 は #33 と独立だが資格情報の順序**に関わるため、#30 の停止理由（auth / api / server / invalid）が
  確定してから触る。
- **#32 は #33 の後**。0 件除外の規則が候補ビルダーに入ると、#32 の正準ビルダーの入出力が固まる。
- **#39 は独立**（Python のみ）。ただし TREC 取り込みを実行中の worker と衝突しないよう Phase B の最後。
- **#23 → #24**。#24 自身が「提示仕様を固める前に校正母数を取ると意味が変わる」と明記している。

## 4. BDD タスク分解

各タスクは「入力 → 期待する振る舞い」の形で書く。`正常` / `異常` / `境界` を区別し、具体データを添える。

### 4.1 Phase A — 今回実施

#### A-1: #29 cluster の already-placed 判定を入り先フォルダで行う

**根拠**: `src/cluster/mod.rs:394`（`plan_into_existing`）と `:542`（`filed_members`）が
どちらも **kind root（`R` = `~/Downloads`）** で `is_inside` を呼んでいる。入り先は `R/<拡張子>`。

| # | 分類 | 入力 | 期待する振る舞い |
|---|---|---|---|
| A-1-1 | 正常 | `~/Downloads/bulk.zip` が 1 件、`~/Downloads/zip/` が存在、既定モード | `~/Downloads/zip/bulk.zip` へ移る（据え置かれない） |
| A-1-2 | 正常 | `~/Downloads/zip/old.zip` | `already_placed` に入り、移動しない |
| A-1-3 | 正常 | `~/Downloads/bulk.zip`、`--create-dir`、`~/Downloads/zip` 未作成 | `~/Downloads/zip/bulk.zip` へ移る |
| A-1-4 | 正常 | `~/Documents/foo.md`、`~/Documents/md/` が存在、既定モード | `~/Documents/md/foo.md` へ移る |
| A-1-5 | 境界 | `~/Documents/foo.zzz`（`~/Documents/zzz/` は無い） | 入り先は `~/Documents` 自身。既にそこにあるので据え置き（従来どおり） |
| A-1-6 | 境界 | 拡張子なしのファイル（`~/Downloads/README`） | `type_folder` が `None` → 入り先は `R`。据え置き（従来どおり） |
| A-1-7 | 正常 | `--in-place --create-dir`、`<dir>/foo.zip` | 全件が移動対象（`R` 自身なので据え置かない。従来どおり） |
| A-1-8 | 異常 | 標準ディレクトリが存在しない（`~/Movies` が無い等） | 従来どおり明示エラー（`--create-dir` を案内）。判定変更で握りつぶさない |

テスト: 既存の `src/cluster/mod.rs` 単体テストに「標準フォルダ自身を整理する」ケースを追加し、
`tests/v124_cluster_placed_test.rs` で統合（サンドボックスの HOME を使い、実在の `~/Downloads` は触らない）。

#### A-2: #27 / #28 の完了検証

| # | 分類 | 入力 | 期待する振る舞い |
|---|---|---|---|
| A-2-1 | 正常 | `cluster <dir>`（フラグなし） | ディレクトリを 1 つも作らない（`creates_directory=false`） |
| A-2-2 | 正常 | `--create-dir` なしで `--min` / `--max` / `--by-type` / `--name-source` / `--in-place` | clap が usage error で拒否 |
| A-2-3 | 正常 | `--to` と `--in-place` の同時指定 | usage error |
| A-2-4 | 正常 | `--create-dir` で `R/<拡張子>/<name>/` を作る | #26 の命名規則どおり |
| A-2-5 | 正常 | `--format json` | `destination_mode` と `create_directories` を出し、既存キーの意味を変えない |

手段: 既存テスト（`tests/v122_cluster_test.rs`, `tests/v123_cluster_destination_test.rs`, 単体テスト）
と `--help` の実表示で確認する。**新規の実装は行わない**（不足が見つかった場合のみ追加）。

### 4.2 Phase B — benchmark worker の報告後

以下は**計画のみ**。行番号は現行 `main` + 未コミット変更時点のもの。

#### B-1: #30 中止時に部分結果と使用量を保存

- 該当: `src/benchmark/run.rs` `evaluate_jev_live`、`src/benchmark/cli.rs` の `jev_live_command`
- 正常: 3 入力のうち 1 件目で fatal → 完了済み 1 行 + `JevLiveStats`（requests 1 / tokens / spend）を
  run JSON・CSV・候補 sidecar として保存。終了コードは非 0。
- 異常: 1 行も完了せず中止 → **成功扱いのレポートを書かない**。中止理由だけを出す。
- 境界: 3 連続 transport 失敗で停止 → 停止理由が `3 consecutive transport failures` としてレポートに残る。
- 期待する新フィールド: 停止理由の列挙（`auth` / `api` / `server` / `invalid-response` / `transport-3`）。
  `JevLiveStats` への追加は serde の後方互換（追加のみ）にする。

#### B-2: #31 invalid-response を transport と分ける

- 該当: `rank_live_answer`（検証エラーを捨てている）、`rank_live_jev_answer` の `failed`、
  `evaluate_jev_live` の `consecutive_failures`
- 正常: `choice: "C21"`（offered が C01..C20）→ invalid-response として理由 `unoffered-choice` を記録し、
  transport 連続カウンタを増やさない。
- 異常: invalid 応答 3 連続 → `transport failures` のメッセージを**出さない**。
- 境界: `NONE` は decision（failed でも invalid でもない）。
- 集計: `JevLiveStats` に invalid 件数を別フィールドで持つ。応答本文・文書本文は残さない。

#### B-3: #33 eligible 0 件の拒否

- 正常: dry-run で eligible 0 → 非 0 で終了し、理由（候補集合なし／本文なし）を出す。
- 異常: live の preflight が `requests=0` → 送信せずに失敗（`0 == 0` を通さない）。
- 境界: 一部だけ候補集合あり → その分だけ評価し、0 件入力は行として数えない。

#### B-4: #34 `--format json` の stdout を 1 文書にする

- 正常: `--format json` → stdout がちょうど 1 つの JSON。`| jq .` が通る。
- 正常: 診断行（gate / auth / model / payload / preflight / 各 call / 集計）は stderr。
- 境界: テキストモードの見た目は変えない。
- 対象経路: Jev dry-run / Jev live / body-only システム。

#### B-5: #35 preflight を資格情報より先に

- 正常: preflight 不一致 → 資格情報に触れずに失敗（`auth:` 行が出ない）。
- 異常: `KASEIFU_KEY_SOURCE` が `env` 以外（Keychain 由来）→ live を拒否。秘密は表示しない。
- 異常: `--jev-include-body` なしの live → 拒否。
- 境界: 明示フラグで緩める場合も、既定は厳格側。

#### B-6: #36 doc id を含む成果物を 0600 に

- 正常: `umask 022` でも candidate sidecar / run JSON / CSV の実モードが `0600`、`runs/` が `0700`。
- 境界: 既に緩いモードのファイルは書く前に締める。
- 異常: 権限変更に失敗 → 黙って続行しない。

#### B-7: #37 jev フラグの排他

- 異常: `--jev-dry-run --jev-live` → usage error。
- 異常: `--jev-preflight` + `--jev-dry-run` → usage error。
- 異常: `--system bm25` + `--jev-candidates` → usage error（`--jev-*` は `--system jev` のみ）。
- 正常: `--system jev --jev-candidates X --jev-dry-run` → 通る。

#### B-8: #38 docno を Spotlight クエリに埋め込む際の安全性

- 正常: `docno = ab"cd` → 拒否、またはクエリでエスケープされ構文が壊れない。
- 異常: `docno` に `"` / `\\` → scatter の名前検証と gate のクエリ生成で許可集合が一致する。
- 境界: 既存の正常 docno（`FT934-1` 等）は従来どおり通る。

#### B-9: #40 `<TEXT>` 抽出と Debug の整合

- 正常: `<DOC><DOCNO>X</DOCNO><TEXT>a</TEXT></DOC>` → `a`。
- 境界: `<TEXT><HEADLINE>h</HEADLINE>body</TEXT>` → 現実装は `h` を含む。**コメントを実装に合わせる**か、
  除外を実装するかを決める（テストで固定）。
- 境界: `<TEXT>a<TEXT>b</TEXT>c</TEXT>` → 内側の終了タグで切れる。この形をテストで固定。
- 異常: `JevLiveInput` の `Debug` に `source_doc_id` を出すか伏せるかを方針として決め、テストで固定。

#### B-10: #39 tools/trec の包含判定の統一

- 正常: `output` をリポジトリ配下の大文字小文字違いパスで指定 → 拒否。
- 境界: case-insensitive なボリュームが無い環境でも成立する（`casefold` 比較の単体テスト）。
- 正常: 既存の正常パスは従来どおり通る。

### 4.3 Phase C — owner 判断

#### C-1: #16 rule の本文マッチ

- 選択肢: (a) 現状維持（パスのみ）＋企画ごとの pinned-site rule、(b) `match_text_contains` を opt-in で追加。
- (a) の影響: 企画が増えると rule も増える。書き忘れは無音で classifier に落ちる。
- (b) の影響: rule hit のたびに本文抽出（PDF decode / 画像 OCR）が走り、「ゼロ I/O・決定的」が失われる。
- 推奨: (a)。issue 本文の推奨と同じで、既存 policy を壊さない。

#### C-2: #23 / #24 の順序

- #24 は #23 の校正母数より先に提示仕様を固める必要がある（#24 本文の「順序についての注意」）。
- owner に決めてほしいこと: 先に #24（提示仕様）を固めるか、#23 の校正を先に回すか。

## 5. 今回の実施範囲（サマリ）

| 項目 | 内容 |
|---|---|
| 実装 | #29（`src/cluster/mod.rs` の 2 箇所 + テスト） |
| 検証のみ | #27 / #28（既存テストと CLI 実表示、文書） |
| 計画のみ | #30〜#40, #23, #24 |
| 実装しない | #16（owner 判断待ち） |
| 触らない | `src/benchmark/**`, `tools/trec/**`, `tests/v016_trec_*`, `AGENTS.md`, `.gitignore`, `SESSION_RULES.md` |

## 6. 検証手順（QA）

1. `cargo fmt --all -- --check`
2. `cargo clippy --all-targets --all-features -- -D warnings`
3. `cargo test --all-targets`（対象: `cluster` の単体・統合テストを含む全件）
4. `bash scripts/quality_check.sh`（complexity の baseline gate を含む）
5. `git diff` を目視し、owner の未コミット変更を巻き込んでいないこと、`src/benchmark/**` に差分が無いことを確認

## 7. 残件と owner への確認事項

1. ~~#27 / #28 を閉じてよいか~~ → 2026-11-28 に owner 承認（`ok close`）を受け、`completed` として閉じた。
2. ~~#41（#16 の選択肢 B）の設計点 9 項目~~ → owner が全 9 点を確定し、本作業で #41 を実装した
   （記録: `documents/plans/dev/20261128b-repo-policy-content-matching.md`）。
3. #42（メディア対応）は設計判断が必要で、別 worker が管理している。本作業では触らない。
4. #23 / #24 の着手順。
5. Phase B（#30〜#40）は benchmark worker の報告後に着手する。
6. **benchmark の差分は #43 / #44 で追跡されている。** #43 は条件 A の Discovery の
   Candidate Hit@100 が 0.00 という観測、#44 は要求された A〜D マトリクス・同一候補での
   再順位付け・コーパス規模と遅延の要求と実測の差分。どちらも benchmark worker の担当で、
   本作業では実装しない（テストとコードの修正だけを追う）。

## 8. 実施記録

### 8.1 変更したファイル（本作業のもの）

| ファイル | 種別 | 内容 |
|---|---|---|
| `src/cluster/mod.rs` | 変更 | #29 の already-filed 判定 2 箇所 + `filed_destination` ヘルパ + 単体テスト 4 本 + 古くなった doc コメントの修正 |
| `tests/v124_cluster_placed_test.rs` | 新規 | #29 の統合テスト 5 本（受け入れ条件 4 項をカバー） |
| `README.md` | 変更（1 ハンクのみ） | 「標準フォルダの下にあるファイルは据え置き」という記述が事実と違うくなったので修正（:284 付近） |
| `.github/skills/kaseifu/SKILL.md` / `src/skill/kaseifu/SKILL.md` | 変更（同文） | 同上（:147 付近）。2 ファイルは一致を保っている |
| `CHANGELOG.md` | 変更 | `[Unreleased]` → `### Fixed` に #29 を記録 |
| `documents/plans/dev/20261128a-all-issues-inventory-and-bdd-plan.md` | 新規 | この計画書 |

`README.md` は owner も未コミットで変更しているが、owner のハンクは TREC の節（1005 行付近）で、
本作業のハンク（284 行付近）とは重ならない。他の owner 変更ファイル（`src/benchmark/**`,
`src/classifier/jev.rs`, `src/models/decision.rs`, `tests/v090_*`, `tools/`, `AGENTS.md`,
`.gitignore`, `scripts/quality_check.sh`, `documents/plans/user/*`）は、本作業開始時に取ったスナップショットと
バイト単位で一致することを確認した（触っていない）。

### 8.2 #29 の red / green

修正前のコードで新規テストを実行し、意図どおり失敗することを確認した。

```text
修正前: 5 本中 4 本 FAILED（v124_without_the_type_folder_... のみ ok ＝ 従来挙動の固定）
修正後: 5 本すべて ok
```

### 8.3 #27 / #28 の検証結果

| # | 期待 | 実際 |
|---|---|---|
| A-2-1 | フラグなしで何も作らない | `--format json` で `creates_directory=false`、`~/Downloads` / `~/Pictures` 直下が行き先 |
| A-2-2 | `--min/--max/--by-type/--name-source/--in-place` は `--create-dir` 必須 | 5 通りとも exit 2（clap usage error） |
| A-2-3 | `--to` と `--in-place` は排他 | exit 2 |
| A-2-4 | `--create-dir` で `<kind root>/<extension>` を作る | `~/Pictures/png`, `~/Downloads/zip` を `create_directories` に列挙 |
| A-2-5 | JSON は追加のみ | `destination_mode` / `creates_directory` が既存キーを壊さずに出る |

未実装の受け入れ条件は無かった。

### 8.4 独立レビューの結果

別エージェント（scout）に差分を見せずに依頼ではなく、issue の受け入れ条件だけを与えて独立に検証させた。
結論は **コード変更は承認**。受け入れ条件 4 項すべて成立、`--in-place` / `--to` / `--recursive` /
`--include-folders` / 型フォルダ無し / `undo --batch` / `--min` 再適用の各経路で挙動の矛盾なし。

指摘された欠陥は文書のみで、すべて修正した。

1. `README.md` と 2 つの `SKILL.md` の「標準フォルダの下なら据え置き」という記述（修正済み）
2. `src/cluster/mod.rs` の `already_placed` フィールド doc と周辺 2 箇所の文言（修正済み）

レビューが指摘した挙動のうち、記録しておくべきもの:

- `--recursive` で標準フォルダを走査すると、**直下の任意のサブディレクトリのファイルも型フォルダへ集められる**
  ようになる（例: `~/Downloads/projects/a.zip` → `~/Downloads/zip`）。これは #29 の修正そのものであり、
  `--recursive` の説明（「サブディレクトリからも集める。フォルダは残す」）と一致する。
- `--create-dir` で標準フォルダを走査したとき、型フォルダに既にあるファイルと直下のファイルが混在すると、
  直下のファイルが `--min` 未満になって `ungrouped` になる場合がある。レポートは実態をそのまま出す。

### 8.5 QA の結果（`bash scripts/quality_check.sh`）

| ステップ | 結果 |
|---|---|
| rustfmt | PASS |
| clippy（`-D warnings`） | PASS（0 warnings） |
| cargo test | PASS（1197 passed / 0 failed、79 バイナリ） |
| complexity | PASS（CC<=10 が 98.3%） |
| report-tests | PASS |
| trec-ingest-tests | PASS（71 件） |
| baseline-gate | **FAIL（本作業とは無関係）** |
| coverage | FAIL（環境要因・report-only） |

`baseline-gate` の唯一のブロックは `src/benchmark/run.rs:1154 load_jev_preflight (CC 20)`。
この関数は HEAD に存在せず（`git show HEAD:src/benchmark/run.rs` で 0 件）、**owner の未コミット
benchmark 作業**が追加したもの。本作業はこのファイルに触っていない。

なお `reports/quality/baseline.json` は 2026-10-13（commit `c9278a0`）のままで v0.16.0 より古い。
そのため基準ゲートは現在ノイズが多い（警告 42 件の多くが「新しい関数」扱い）。ベースラインの更新は
レビュー済みの例外ファイルを書き換えることになるため、本作業では行っていない。

`coverage` は Xcode の `llvm-profdata` と rustc のプロファイル形式（11 対 10）の不一致で失敗する。
ゲート対象外（report-only）。

### 8.6 追加実装: #41（repo policy の本文マッチ）

| 項目 | 内容 |
|---|---|
| 変更 | `src/repo_policy/mod.rs`, `src/repo_policy/toml.rs`, `README.md`, 2 つの `SKILL.md`, `CHANGELOG.md` |
| 新規 | `tests/v125_repo_policy_content_test.rs`（7 本）、計画書 `20261128b-repo-policy-content-matching.md` |
| 範囲 | `match_text_contains`（単一文字列）、パス条件と AND、大小文字を区別するリテラル子串、UTF-8 の text/Markdown のみ、失敗は非マッチ、opt-in ルールだけ読む（1 評価 1 回）、診断は既存 `reason` のみ |
| 対象外 | メディア（画像・動画・PDF）→ #42。永続キャッシュ、一致位置の表示 |
| 表示面 | 変更なし（text / JSON のキー集合とも従来どおり） |

**この文書の「今回の実施範囲」は #29 時点のもの**。その後 owner の指示で #41 も実装した。
#42 は本作業の対象外（別 worker が管理）。

### 8.7 issue の状態変更（本作業で行った唯一の外部操作）

| issue | 操作 | 根拠 |
|---|---|---|
| #27 | `completed` で閉じた（2026-11-28T07:38:51Z） | owner の `ok close`。受け入れ条件の実装確認は 8.3 |
| #28 | `completed` で閉じた（2026-11-28T07:38:59Z） | 同上 |

その他の issue は閉じても編集してもいない。この 2 件の閉じる理由は各 issue にコメントとして残した。

#41 / #42 は別 worker が issue を管理しているため、本作業では issue を作成・編集・クローズしていない。


### 8.8 benchmark グループ（#34 / #36 / #37 / #38 / #39 / #40）

benchmark worker の報告を受けて着手した。重なる変更はなく、同一の作業ツリー上で直した。

| issue | 変更 | テスト |
|---|---|---|
| #36 | `src/benchmark/mod.rs` に `write_private_file` / `create_private_file` / `ensure_private_dir` を追加し、`write_json` と CSV 出力をそこへ寄せた。`src/benchmark/run.rs` の payload 専用ヘルパは共通実装に委譲 | 単体 1 本（新規ファイル 0600・既存 0644 の締め上げ・`runs/` 0700・`create_new` の拒否） |
| #37 | `src/benchmark/cli.rs` に clap の `conflicts_with` を追加し、`reject_jev_flags_for_other_systems` を新設（exit 2） | 単体 2 本 |
| #38 | `src/benchmark/gate.rs` に `query_literal` を追加して名前/内容プローブの両方に適用。`src/benchmark/scatter.rs` の `validate_docno` が `"` も拒否 | 単体 2 本（gate 1・scatter 1 拡張） |
| #40 | `src/benchmark/systems.rs` の `trec_text_body` の doc を実際の保証に合わせ、入れ子 `<TEXT>` と内側マークアップを固定。`JevLiveInput` の `Debug` を id / context 非表示に | 単体 2 本 |
| #39 | `tools/trec/ingest_trec_shards.py` に `_fold_path` を追加し `_is_within` を一本化、呼び出し側の二重 casefold を削除 | Python 2 本（うち 1 本は red 確認済み：旧実装で 3 件失敗） |
| #34 | `src/benchmark/cli.rs` に `Diag`（json → stderr、text → stdout）を追加し、run 経路の診断と `print_run` を全て通した | 統合 3 本（`tests/v126_bench_json_stdout_test.rs`） |

ついでに直したもの（issue 外）: `src/benchmark/systems.rs` の単体テスト 2 本が
`kaseifu-bench-lossy-<pid>` を共有していて、並列実行で互いのフィクスチャを消していた。
検証中に間欠的に落ちたため、片方のディレクトリ名を変えた（3 回連続で全件緑を確認）。

**#34 の残件**: `run --format json` が成功する経路（D2D マニフェスト + scatter + qrels が揃う）
で stdout を JSON としてパースするテストは、あの重いフィクスチャを統合テストへ持ち出す必要が
あり未実施。コード上は run 経路の診断が全て `Diag` を通るので、残るのはテストだけ。

**このグループは独立レビュー未実施**（#41 のレビューは依頼済み・未返答）。

### 8.9 Discovery 反復実験（#47）の計画 — 待機中

追跡 issue **#47**（2026-11-28 作成、別 worker）を受けて、実行計画を
`documents/plans/dev/20261128d-discovery-iteration-experiment.md` に置いた。規則の正本は #47 の本文で、
計画書はそれをこのリポジトリの実装に当てはめたもの。

**状態: 着手しない。** benchmark worker の in-flight 作業（同一候補の採点・C / D）が完了するまで、
Spotlight / 索引に触れる操作をしない（owner の指示）。コード変更もまだ行っていない。

**環境**: guest のみ。host ではベンチマーク・Spotlight・データ配置をしない。qrels は採点のみ。
既存データ・結果は保持し、新しい private run root に書く。

**Jev の扱い（owner 判断: 2026-11-28）**: 外部 API は利用可。ただし **下流の比較対象としてのみ**使い、
Discovery の候補生成はローカルのまま。適用条件は、レビュー済み preflight・既存の Spotlight candidate
sidecar・payload 実バイトの sha256・env のみの資格情報・`<TEXT>` 本文のみ・トークン数と概算費用の記録。
1 つでも欠けたら not applicable とし、代替経路を使わない。Jev が Discovery の候補を作ったとは書かない。

**最初の統制された 1 回（提案）**: 固定の決定的サブセットで V0（現行）を 2 回 → 一致しなければ
その事実を記録して語順固定（V2）を前提化 → 一致したら V1（opt-in の本文由来語）を 1 回。
利得が出たときだけ 100 入力で再実行する。最後に下流の Jev rerank を 1 回だけ測り、別列で報告する。
C / D の実行と重ならない時刻に行う。

**BDD 受け入れ基準**: 計画書 §8 の B1〜B9（再現性、記録項目、1 変種 1 差分、per-input 比較、
null 結果も記録、既定経路の不変、host 不使用、Jev は下流比較のみ）。

**実装より先に決めること**: なし（#47 が規則を定めている）。着手時に必要になるのは、サブセットの N、
対象条件（A〜D のどれか）、および benchmark worker の完了確認だけ。
