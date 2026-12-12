# 本文クエリの語数上限（#67）— 案ごとの実測比較

Last updated: 2026-12-12. Status: **実装済み（C）**。利用者の判断（2026-12-12）で
C を採用。測定は未実施（下の §8.3）。

## 0. 何を比べたのか

本文クエリの語数（非 CJK の上限 `BODY_QUERY_TERM_LIMIT` = 20）が厳しすぎる、
という指摘に対して、4 案を同じ合成コーパス・同じ計測スクリプトで測った。

| 案 | 変更 |
|---|---|
| 基準 | 現行 `main`（上限 20 語、0 件でも問い直さない）|
| A | `BODY_QUERY_TERM_LIMIT` = 3 |
| B | `BODY_QUERY_TERM_LIMIT` = 5 |
| C | 0 件のときだけ 3 語で 1 回だけ再問い合わせ（上限 20 はそのまま）|

C は新しい経路が要る。実装は `src/discovery/similarity.rs` の
`scan_similar_files_with` を「1 回だけ走査する `scan_similar_files_once`」と
「最初の走査が 0 件で、本文由来で、語が再問い合わせの上限より多いときだけ
2 回目を送る」に分けた（`retry_applies`）。`find_similar_files_with` もこの
経路を通るので、製品と bench が同じ規則になる。

## 1. 手順（#66 の手順をそのまま使う）

```bash
# 各案で cargo build --bin kaseifu --bin kaseifu-bench してから
bash scripts/quality_baseline.sh --split dev
bash scripts/quality_baseline.sh --split test
```

- コーパス・ラベル・スクリプトは変更していない。案件は先に決め、dev を 4 案分
  測ってから test を 1 回ずつ測った。test を見てから案を直していない。
- `--keep` でボリュームを残し、bench が書く CSV
  （`<volume>/bench/runs/kaseifu-<tag>.csv`、列は
  `source_doc_id,predicted_doc_id,hit,latency_ms,candidate_count`）を回収して
  レイテンシと落ちた入力を出した。ボリュームは各回のあと detach して削除した。
- ポリシー一致（`tests/v144_quality_policy_recall_test` の `policy recall:`）と
  形式話題（4 話題）はスクリプトが毎回出力するので、そのまま比較に使った。

## 2. 結果（2026-12-12、8 回の実行）

### 2.1 精度（dev: 評価入力 10、test: 6）

| 案 | dev hit@1 | dev recall@5 | dev 候補 0 件 | test hit@1 | test recall@5 | test 候補 0 件 |
|---|---|---|---|---|---|---|
| 基準 | 8 / 10 | 8 / 10 | 2 / 10 | 2 / 6 | 2 / 6 | 4 / 6 |
| A（3 語）| **10 / 10** | **10 / 10** | **0 / 10** | **4 / 6** | **4 / 6** | **2 / 6** |
| B（5 語）| **10 / 10** | **10 / 10** | **0 / 10** | 2 / 6 | 2 / 6 | 4 / 6 |
| C（再問い合わせ）| **10 / 10** | **10 / 10** | **0 / 10** | **4 / 6** | **4 / 6** | **2 / 6** |

基準の数値は #66 の記録（`20261212e-issue66-quality-measurement.md` §6.1）と
同じで、測定系が再現していることの確認になった。

### 2.2 落ちた入力（CSV の `source_doc_id`）

| 案 | dev で落ちた入力 | test で落ちた入力 |
|---|---|---|
| 基準 | `t1-sibling`, `t2-sibling` | `t6-sibling`, `t6-target`, `t7-sibling`, `t8-sibling` |
| A | なし | `t6-sibling`, `t6-target` |
| B | なし | `t6-sibling`, `t6-target`, `t7-sibling`, `t8-sibling` |
| C | なし | `t6-sibling`, `t6-target` |

- 5 語（B）では test の 3 件が動かない。**語数が効く境目は 3 と 5 の間**にある。
- `t6` はタイ語の話題で、本文が語を出さない（#62 R6 の降格）。したがって
  語数上限をいくつにしても変わらない。4 案すべてで 0 / 2。タイ語は別の判断。

### 2.3 レイテンシ（CSV の `latency_ms`、n = 10 / n = 6）

| 案 | dev 平均 | dev p95 | test 平均 | test p95 |
|---|---|---|---|---|
| 基準 | 147.1 ms | 226 ms | 182.3 ms | 212 ms |
| A | 152.6 ms | 184 ms | 186.2 ms | 201 ms |
| B | 216.7 ms | 284 ms | 169.0 ms | 180 ms |
| C | 203.1 ms | 418 ms | 216.2 ms | 303 ms |

**この平均は案の比較に使えない。** n = 10 / 6 で、しかも各回の最初の数件が
索引の温まりを拾う。B は語を絞っているのに平均が A より大きい（dev の最初の
4 件が 254〜284 ms、後半は 159〜199 ms）ことで、差が案ではなく実行順に
由来することが分かる。**案の差が出ているのは、再問い合わせが走る入力だけ**:

| 入力 | 基準 | A | C |
|---|---|---|---|
| `t1-sibling`（dev）| 226 ms | 172 ms | 418 ms |
| `t2-sibling`（dev）| 154 ms | 178 ms | 345 ms |
| `t7-sibling`（test）| 177 ms | 176 ms | 277 ms |
| `t8-sibling`（test）| 178 ms | 193 ms | 303 ms |

再問い合わせは `mdfind` をもう 1 回呼ぶので **+100〜190 ms**。それ以外の入力は
基準と同じ 1 回だけ。

### 2.4 変わっていないこと（測定系の異常検知）

8 回すべてで、ポリシー一致は **10 / 10**、形式話題は **4 / 4**
（PDF・DOCX・HTML・Shift_JIS で兄弟ディレクトリを候補に挙げた）。基準と同じで、
ここが動かなかったので「規則の差」として読める。

## 3. 副作用 — 無関係な兄弟を引くか

bench のコーパスは 1 話題 1 無関係文書なので、**精度の低下は測れない**
（4 案すべて、当たった入力の `candidate_count` は 1 のまま）。代わりに
「AND の語を減らすと何が増えるか」を機構として測る隔離ボリュームを作った。

```bash
hdiutil create -size 120m -fs APFS -volname KQSPILL -type SPARSE <img>
# 対象の本文（12 語 + 前置き）
#   wide/topic/sibling.txt   は対象と同一本文（20 語の AND でも当たる）
#   narrow/topic/sibling.txt は対象の語のうち 2 語を欠く
#   u1..u4/note*.txt         は 3 語（alpha bravo charlie）だけを共有する無関係文書
kaseifu discover /Volumes/KQSPILL/<root>/inbox/target*.txt --roots /Volumes/KQSPILL/<root> --format json
```

候補ディレクトリ数（/6 のうち兄弟 1 + 無関係 4 + 対象の親 1 は除外）:

| 案 | wide（20 語で当たっていた入力）| narrow（20 語で 0 件だった入力）|
|---|---|---|
| 基準 | 1（兄弟のみ）| 0 |
| A | **5（兄弟 + 無関係 4）** | 5（兄弟 + 無関係 4）|
| B | 1（兄弟のみ）| 0 |
| C | **1（兄弟のみ。再問い合わせなし）** | 5（兄弟 + 無関係 4）|

読み方: **A は、いま正しく動いている入力まで広げる。** C は 0 件だった入力でだけ
広げるので、広げた先の候補の質は A と同じだが、動いていた入力を壊さない。
この corpus は「機構の測定」で、実データでの誤爆率ではない（無関係文書を
3 語を共有するように作為的に作っている）。

## 4. 実装した場合のコスト（C だけコードが要る）

- 新規の関数は 3 つ（`scan_similar_files_with` の分割、`retry_applies`、
  `scan_similar_files_once`）。最大 CC は 15 で、CC >= 16 は 0。
- **既存テスト 2 件の更新が要る。** 「1 入力につき検索は 1 回」を前提にしている:
  - `src/discovery/query_terms.rs` の `query_for`（`exactly one search`）
  - `tests/v090_trec_benchmark_test.rs` の
    `v090_the_discovery_search_path_is_the_product_search_path`（product 経路と
    bench 経路で 2 回）
  どちらも「本文なら 1 回だけ再検索しうる」に変えれば通る。更新後は
  `cargo-test` 1454 passed / 0 failed。

## 5. 推奨

**C（0 件のときだけ 3 語で 1 回）を推す。** 根拠:

1. 精度は A と同じ（dev 10 / 10、test 4 / 6、候補 0 件は 0 / 10・2 / 6）。
2. 副作用が A より小さい（§3: 動いていた入力で無関係 4 件を引くのは A だけ）。
3. B は test で基準と同じ 2 / 6。語数を 5 にする理由が無い。
4. コストは 0 件だった入力の +100〜190 ms だけで、そこは今 0 件（候補なし）
   なので、待ち時間が増える代わりに候補が出る。

A を採るなら「全入力で 3 語」を製品の規則として受け入れる判断が要る（§3 の
wide 行）。**A は実装が最小**（定数 1 つ）で、既存テストの更新も要らない。
速さと単純さを取るなら A、精度の後退を避けるなら C。

## 6. この測定で言えないこと

- 実データでの誤爆率。合成コーパスは 8 話題 24 文書で、無関係文書は 1 話題 1 件。
- レイテンシの案間の差（§2.3）。n が小さく、実行順の影響が案の差より大きい。
- タイ語（`t6`）の改善。4 案とも 0 / 2 で、語数上限の外側の話。
- TREC Robust04 での再現。本文も qrels も公開できないので、この比較には使わない。

## 7. 再測定（検証、2026-12-12）

計測スクリプトの索引待ちが抜き取り検査で、1 回目の評価が古い索引を読むことがあると
分かった（`20261212e` §6 に追記した「2 回続けて一致したときだけ採る」規則）。
その形に直したうえで、採用検討に要る 3 案を測り直した。

| 案 | dev hit@1 | test hit@1 | 候補 0 件（dev / test）|
|---|---|---|---|
| 基準（20 語）| 8 / 10 | 2 / 6 | 2 / 10・4 / 6 |
| A（3 語）| 10 / 10 | 4 / 6 | 0 / 10・2 / 6 |
| B（5 語）| 10 / 10 | 2 / 6 | 0 / 10・4 / 6 |

§2.1 の値と同じで、案の差は索引の遅れではなかった。索引が遅れた回は、基準の test で
1 回目 0 / 6、A の test で 1 回目 3 / 6 と出ており、いずれも 2 回目以降に §2.1 の
値へ収束している。

C だけは実装しないと測れない。A の結果から、0 件だった入力でだけ 3 語の
再問い合わせが走るので、**精度は A と同値**（dev 10 / 10、test 4 / 6）と推定できる。
この推定は C を実装した時点で確かめること。

## 8. 実装（C、2026-12-12）

### 8.1 何を変えたか

| ファイル | 変更 |
|---|---|
| `src/discovery/query_terms.rs` | 定数 `BODY_QUERY_RETRY_TERM_LIMIT = 3` を追加。なぜ 3 か（5 語では test が 2 / 6 のまま、3 語で 4 / 6）を doc コメントに書き、本書 §2.1 を参照させた |
| `src/discovery/similarity.rs` | `scan_similar_files_with` を「1 回だけ走査する `scan_similar_files_once`」と「再問い合わせを判断する `retry_applies`」に分けた。`find_similar_files_with` も同じ経路を通るので、製品と bench で規則が 1 つ |
| `src/discovery/mod.rs` | 新しい定数を再公開（既存の `BODY_QUERY_TERM_LIMIT` と同じ並び）|
| `CHANGELOG.md` | `[Unreleased] / Added` に 1 項（既存の書き方に合わせ、条件・実測値・テスト先を書いた）|
| `documents/reference/discovery.md` | 検索式の節に再問い合わせの条件を、Limits 表に「1 入力につき 1 回まで」の行を追加 |

再問い合わせが走る条件（`retry_applies`）は 3 つの論理積: **最初の走査が 0 件**、
**語が本文由来**（`QueryTermSource::Body`）、**語数が `BODY_QUERY_RETRY_TERM_LIMIT`
より多い**。走るのは 1 入力につき最大 1 回で、2 回目の結果をそのまま返す
（語をさらに減らすループは無い）。`target_indexed` だけは 1 回目の答えを残す
—「索引が対象を知っているか」はクエリではなく対象の事実なので、再問い合わせの
当たりで `true` に変わってはいけない。

### 8.2 テスト

追加（`src/discovery/similarity.rs`、検索関数を差し替える既存の作りに合わせ、
実物の Spotlight に依存しない）:

| テスト | 確かめていること |
|---|---|
| `a_body_query_that_matched_nothing_is_asked_once_more_with_three_terms` | 0 件 + 本文 + 5 語 → 2 回検索し、2 回目は先頭 3 語。その結果が候補になる |
| `a_body_query_that_matched_a_file_is_never_widened` | 初回が 1 件以上 → 1 回で終わる（広げない）|
| `name_and_metadata_terms_are_never_retried` | 名前・メタデータ由来は 0 件でも 1 回で終わる |
| `a_body_query_at_the_retry_limit_is_not_retried` | 語が上限（3 語）以下なら 1 回で終わる |
| `the_retry_result_becomes_the_candidates_without_moving_the_index_fact` | 再問い合わせの結果が候補になり、対象自身は候補から外れ、`target_indexed` は 1 回目のまま |

更新（「1 入力につき検索は 1 回」を前提にしていた 2 件）:

- `src/discovery/query_terms.rs` の `query_for`: 「本文なら 1 回だけ再検索しうる」に変更。
- `tests/v090_trec_benchmark_test.rs` の
  `v090_the_discovery_search_path_is_the_product_search_path`: 製品経路と bench 経路で
  4 回（各 2 回）になり、**両経路が同じ並びを送る**ことを確かめる形にした。

### 8.3 §7 の推定を確かめた（2026-12-12、親の検証）

C を実装した状態で、`scripts/quality_baseline.sh`（`9736efc` の「2 回続けて一致
したときだけ採る」版）を dev と test の両方で回した。

| 指標 | dev | test |
|---|---|---|
| 評価入力 | 10 | 6 |
| hit@1 / recall@5 | **10 / 10** | **4 / 6** |
| 候補 0 件の入力 | 0 / 10 | 2 / 6 |
| ポリシー一致 | 10 / 10 | （同じ行列）|
| 形式上題 | 4 / 4 | ― |

推定どおり A と同じ精度で、基準（dev 8 / 10・test 2 / 6）を上回る。残る 2 件は
タイ語（`t6`）で、語数上限の外側。形式上題とポリシー一致は基準から動いていない。
「動いていた入力を広げない」ことは、初回が 1 件以上なら再走査しない
`a_body_query_that_matched_a_file_is_never_widened` で固定してある。
