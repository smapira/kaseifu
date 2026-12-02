# 未完了 issue の受け入れ状況（2026-12-02）

- 対象: GitHub の未クローズ issue **#51 → #47 → #46 → #44 → #23**（この順で作業）
- 基準: 各 issue 本文の受け入れ基準と、それが指す決定記録
- **この文書は索引である**。数値はここで作らず、各節が指す記録の値をそのまま引く
- 実行環境の制約: TREC ベンチマークの測定は `spotlight-test` guest のみ。
  2026-12-02 のこのセッションでは同じ guest が別作業の直列測定に使われていたため、
  **新規の guest 測定は行っていない**。重なった実行はレイテンシ・壁時計・メモリの
  値を無効にするので、推測で埋めない
- commit / push / issue comment / issue close はしない。集約値だけを書く

## 1. 一覧

| issue | 状態 | 根拠 | 残る前提 |
|---|---|---|---|
| #51 本文由来語の正規化規則 | **完了・クローズ済み** | §2、`20261128-trec-pilot-condition-a-results.md` §7.4/14.3/14.12/16、`20261201b-discovery-body-term-normalization.md` §0/§3–§8 | なし（製品既定への昇格は別コミット `a5acd00`） |
| #47 Discovery 反復実験 | **完了・クローズ済み**（V2–V4 の測定も終了） | §3、`20261128d` §12.2/§13/§14、`20261128-trec-pilot-condition-a-results.md` §14.4/14.13/15.6 | なし（V2/V3 の他条件と V4 の C は未測定として記録） |
| #46 guest 索引と容量の準備 | **完了・クローズ済み**（2026-12-02 の owner 陳述で認可が確定） | §4、`20261128-trec-pilot-condition-a-results.md` §3.1/§9/§14.2 | なし |
| #44 A–D マトリクスと比較・遅延 | **完了・クローズ済み**（same-candidate・Jev・索引サイズ系列・別 scatter・索引構築時間・既定経路の語数を測定） | §5、`20261128-trec-pilot-condition-a-results.md` §17 | なし（100 分母の subset 系列などは未測定として記録） |
| #23 探索スコープ＋係数校正 | **完了・クローズ済み**（スコープは実装・テスト済み、校正は計測器と第 1 段階の測定済み） | §6、`20261128-trec-pilot-condition-a-results.md` §15.7、`20261201b-path-shape-calibration-procedure.md` | 第 2 段階（実索引の owner ラベル）のみ未実施 |

## 2. #51 — 完了

受け入れ基準 10 項目を 1 項目ずつ証拠に対応させた表を
`20261128-trec-pilot-condition-a-results.md` **§15** に置いた。要点だけ:

- 規則は D1–D6 として決定済み、未決定は理由付きで保留（`20261201b` §3、§4）
- 実装は `--discovery-terms body-sanitized` という**別の変種**。`body`（#47 の
  V1）と `metadata` は不変、製品既定も #51 では変えない
- フィクスチャ（句読点・`<TEXT>` 内タグ・一般語・非 ASCII・混在スクリプト・
  空本文・20 語上限・20 語未満）はテストで固定し、同一入力 2 回で同一の語順を
  確認した
- 比較は 50 入力（条件 A）と 100 入力（A–D）で完了し、分母・集約値だけを記録

**#51 が決めていないこと**: 製品がどちらの本文規則を使うか。比較は
precision/coverage のトレードオフを示しただけで、`body` の coverage 0.73 に対し
`body-sanitized` は 0.27（全条件で真部分集合）。製品既定の変更は別の測定済み
決定であり、その記録は §7.4/14.12 を引用する必要がある。

**引き継ぎ（ファイル予約）**:
`20261201b-discovery-body-term-normalization.md` は製品既定の変更作業が同じ
ファイルを触っているため、本セッションでは**編集していない**。その文書の §1 の
表 1 行目（製品既定語は「変更なし」）、§8 の行 3（製品既定はファイル名・
メタデータ語のまま）と行 10 は、**既定を body 優先に変える変更が入った時点で
古くなる**。着地させる側でこの 3 箇所を、新しい既定（body 優先 + 名前 fallback、
`--discovery-terms metadata` は名前だけの明示変種）と #51 の測定（§7.4、§7.6）
を指す文に直す必要がある。

## 3. #47 — 完了条件は満たすが、V2–V4 は未測定

- baseline は 2 回一致、V1 は 100 入力で Hit@1 0.15・coverage 0.73・15 獲得 0 喪失
  （`20261128-trec-pilot-condition-a-results.md` §14.4）。
- 受け入れ規則（1 回に 1 信号、同じマニフェスト・seed・K、per-input 比較、
  qrels は採点のみ、集約値のみ）は §14.13 で確認済み。
- **完了条件**（issue 本文「Completion」）は「反復ログが次の調査対象を記録する
  こと（null を含む）」。V4 を次の対象として記録済み（§12.2、§14.13）。
  したがって issue 自身の言葉ではクローズ可能。
- **ただし** V2（`--discovery-terms metadata-sorted`）、V3（`metadata-word-filter`）、
  V4（`--discovery-rank same-parent-first`）は実装済み・**未測定**で、`20261128d`
  B5（null / 負の結果も「完了した実験」として記録する）は適用できるが、
  指標のない変種を結果として報告しない規則は残る。

測定計画は `20261128d` **§14** に事前登録した（腕・条件・判定規則・記録項目）。
V4 は条件 A では V0 と一致する（候補が 1 ディレクトリ）ので **B と D** で測る。

## 4. #46 — owner の陳述が必須

2026-11-28 の preflight からの差分と現在の状態:

| 受け入れ項目 | 状態 |
|---|---|
| 実空き容量の測定（コマンド・範囲・時刻） | **済**（guest Data/Discovery 10.73 GiB → 2026-12-02 は 11 GiB） |
| コーパス・scatter・索引の allocated/apparent サイズ | **一部**。コーパス 528,155 ファイル / 1,996,177,038 B、A scatter 2.95 GiB allocated / 1.86 GiB apparent、A 索引 1.53 GiB allocated。B–D の allocated と索引の apparent は未記録 |
| 安全ヘッドルーム（3 GiB）の定義と適用 | **済** |
| guest 内の非破壊な workspace の選択肢 | **済（実績ベース。ただし下の拡張の認可が前提）**。2026-12-02 は `measure-20261202/`、`measure-20261202b/`、`measure-20261202c/` という新しい private run root を既存データと別に作り、実行前後とも 10〜11 GiB を保った（同レポート §14.2、§14.14） |
| guest の Spotlight readiness の読み取り診断 | **済**（A–D で 100/100 名前、100/100 本文、0 reasons） |
| ゲート結果の記録 | **済**（ただし容量は「fail」から「成立」に変わった。その原因が下記） |
| #44 の B–D 前提に使える証拠 | **済**（B–D は測定済み） |

**解決（2026-12-02、owner の陳述）**: owner は、2026-11-30 の guest ボリューム拡張が**事前に認可されていた**と述べた。したがって #46 の「この issue の作成はいずれも認可しない」という一文は、その 1 操作については失効している。B–D の来歴は問われず、記録済みの値は guest 測定としてそのまま引用できる。この陳述はリポジトリ内の成果物では代替できないので、日付付きで集約レポート §3.1 に記録した。

残っていた確認のうち、(2) `diskutil` と manifest の更新時刻、(3) 保存済み run JSON の `started_at`・バイナリ SHA-256・`manifest.sha256` の一致は、来歴を問う必要がなくなったため必須ではなくなった。数値の裏づけとしては引き続き §2 と §14 の記録を使う。

**guest 側の残り**: 現在の Data と `TartTrecIndex` の状態の読み取り再確認（`df`、`diskutil`、各ボリュームの `mdutil -s`、`hdiutil attach -readonly`）。最後の記録は 2026-12-02 の 11 GiB / `TartTrecIndex` 12.7 GB virtual・3.4 GB used・8.6 GiB free・索引無効で、その後の再確認はしていない。**この 2 ボリュームは有効化しない**（決定と理由は §4 の表と集約レポート §14.2）。

## 5. #44 — guest 測定が未了

四つの必須節のうち、**節 2（same-candidate）は測定済み**、**節 4（指標と妥当性）
は語数の集計を除いて測定済み**、**節 1（マトリクス）は全セルに値があるが完了と
は言えない**（下記）。集約値は
`20261128-trec-pilot-condition-a-results.md` §4–§8、§14.5–§14.7 にある。

**節 1 のマトリクス**: 六システム × A–D の全セルに値がある
（B–D の Spotlight・Kaseifu Discovery・Jev は 2026-11-28/30 の測定、A と C/D の
一部は 2026-12-02 の現行ビルド）。B–D の scatter を作った 2026-11-30 の
ボリューム拡張は **owner が事前認可を認めた**（§4）ので、来歴を理由に値を
保留する必要はなくなった。

残る測定上の穴（すべて 2026-12-02 の第 2・第 3 ラウンドで測定済み）:

1. ~~節 3 の別 scatter 容量系列~~: **測定済み**。ソート済み `doc_id` の先頭 66,019 件を新しい private root に scatter し、専用の Spotlight 索引を張って 4 システムを測った（集約レポート §15.4–§15.5）。100 入力のうちこのサブセットに存在するのは 18 件で、分母は 18 と明記している。
2. ~~節 3 の Spotlight 索引構築時間~~: **測定済み**（4,366 秒。競合実行と外部からの切断が重なった**上限値**、§15.4）。索引サイズとストアの増分も記録した。
3. ~~節 4 の既定経路の語数~~: **測定済み**。`diagnostics.discovery_terms` を Kaseifu Discovery の全実行で記録するようにし、A–D の既定経路（フラグなし）100 入力を測った（集約レポート §17）。全条件で 100/100 が `body`、語数は全入力 20、Hit@1 は 0.14/0.12/0.13/0.13、coverage 0.25。

**このセッションでコード側を 2 つ埋めた**: 索引構築時間を差分ではなく**直接のタイマ**で測り索引サイズも記録するようにしたこと（`diagnostics.body_index`、``BodyIndexStats``）と、既定経路でも語数ブロックを記録するようにしたこと（`Prediction::term_source`）。§14.8 の「derived index build s」列は、腕を取り直していないので記録当時の値のまま残している。

未測定として残るものは、100 分母のサブセット系列、競合のない索引構築時間、実索引での #23 校正、条件 A の完全索引（owner の判断で未修復、§15.9）である。

残りはすべて guest を直列で使う測定で、設定は既存のままでよい（§7 のコマンド
列、§14.11）。

## 6. #23 — 一部完了・ブロック

| 受け入れ条件 | 状態 |
|---|---|
| `watch` と `config` の両方から探索スコープを指定でき、既定（ホームのみ）が変わらないことをテストで固定 | **完了**（`resolve_scope`、`[discovery] roots`、`watch --roots`、`tests/v135_...` の A1–A10） |
| 実索引での計測手順が文書化され、係数の根拠が計画書に残っている | **完了**（`20261201b-path-shape-calibration-procedure.md`、`20261201a` §3.1） |
| 既存の `organize` / `classify` のスコープ挙動が変わらない | **完了**（`tests/v119_spotlight_scope_test.rs` がそのまま通る） |
| 係数の再校正（変更前後で nDCG 等を記録） | **第 1 段階は完了**（計測器 `kaseifu-bench calibrate` と合成フィクスチャの 12 アーム、集約レポート §15.7）。**第 2 段階（実索引）は owner のラベル付けが前提で未実施** |

**このセッションで追加した事実**: ホストは `mdutil` が「索引有効」と報告するのに
`mdfind` がホームで 0 件・`/Applications` で 1 件しか返さず、**実質空の索引**で
ある（`20261201a` §3.6）。したがって第 1 段階はホストでは成立せず、索引が実際に
引ける `spotlight-test` guest の Discovery ボリューム上の**新しい private
ディレクトリ**が唯一の実施場所になる。16 ファイル・数 KB で、既存 TREC データを
上書きしない。

**owner のみが供給できるもの（第 2 段階）**: 実在のホーム索引と、「このフォルダが
正しい所属先」というラベル表（サンプル 1 件につき 1 つ、なければ「無し」）。
これは自動化できず、リポジトリ外の private 領域に置く。

## 7. guest が空いたときに直列で流す順序

新しい private run root（`$R`）を 1 つ作り、次の順で**重ねずに**流す。
各段の前に readiness を確認し、失敗したらその段だけを blocked として記録する。

1. `check-index --samples 100`（A–D）と `df` / `mdutil -s`。3 GiB ヘッドルームを確認
2. #46 のボリューム状態再確認（`diskutil list` / `diskutil apfs list` /
   `hdiutil attach -readonly`）。読み取りのみ、容量系の測定と重ねない
3. #47: baseline（A）→ V2（A）→ V3（A）→ baseline（B）→ V4（B）→
   baseline（D）→ V4（D）。各腕の後で sidecar hash を控える
4. #44: **別 scatter の容量系列**。新しい subset コーパスと、それにだけ向けた
   Spotlight 索引を作る。subset の決め方は次のとおり（測定前にこの規則を固定
   し、実行時に変えない）:
   - コーパスを `LC_ALL=C sort` して、先頭から `k = floor(全件数 / 目標件数)` 件
     おきに採る（`find` の出力順に依存しない）
   - **凍結 100 入力マニフェストの source docno は必ず含める**（含めないと
     skip が増えて分母が変わる）
   - 目標件数は全コーパスの約 1/4 と 1/2 の 2 点。それぞれ独立した新しい
     scatter と索引にする
   - 記録するのは「全件数、`k`、subset 件数、ソート済み一覧の sha256、
     マニフェスト hash、フル 528,155 件との関係」だけ（一覧は private）
   - 索引構築時間は新しい root を一から索引した時間として**ツールの外**で
     `time` を取り、`run` の `diagnostics.body_index.build_ms`（索引構造の
     構築時間）と**区別して**記録する
   - 既存の scatter・索引・run を上書きしない。`verify-scatter` で既存 A–D が
     不変なことを確認する
5. #44: 索引サイズ系列の再実行（`--bm25-max-docs 66019` と全件）で
   `diagnostics.body_index` を取る
6. #44: A–D の既定経路 `--system kaseifu`（フラグ無し）で語数を取る。
   製品既定の変更が入った後なら、その既定（body 優先 + 名前 fallback）で取る
7. #23 第 1 段階: `calibrate` を新しい private ディレクトリで 1 ラウンド
   （`--shape-coefficients` の 3 系統 × 4 値）

各段の完了後、既存の scatter と索引が変わっていないことを `verify-scatter` で
確かめる。

## 8. この文書が主張しないこと

- 測定していない値（レイテンシ、nDCG、索引構築時間、容量系列）。
- B–D の既存値の来歴（§3.1 の未解決項）。
- 製品既定がどちらの本文規則を使うべきか。
- 統計的有意性、100 入力を超える一般化、製品の宛先精度（#44 の範囲外）。

## 9. このセッションで確かめたこと（コード変更の検証）

```bash
cargo fmt --all -- --check                 # clean
cargo clippy --all-targets -- -D warnings   # clean
cargo test --lib benchmark                   # 132 passed
cargo test                                   # all suites passed (0 failed)
```

変更したファイル:

| ファイル | 変更 |
|---|---|
| `src/benchmark/systems.rs` | `Bm25Index`/`TfIdfIndex` に `postings()` と `index_bytes()`、索引サイズのテスト |
| `src/benchmark/run.rs` | `BodyIndexStats`、`Diagnostics.body_index`、索引構築の直接タイマ、レポート形状のテスト |
| `src/benchmark/cli.rs` | 本文索引の 1 行表示（`body_index_line`）とそのテスト |
