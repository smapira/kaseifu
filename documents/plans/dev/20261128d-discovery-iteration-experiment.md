# #47 Kaseifu Discovery オフライン反復実験（計画・2026-11-28）

- 追跡 issue: **#47**「discovery: offline ablation iterations for related-document candidate retrieval signals」
- 関連: #43（条件 A の Discovery 観測を保持）、#44（ベンチマーク完成は #44 の範囲）、#23 / #24（隣接・重複ではない）
- **規則の正本は #47 の本文**。この文書は #47 の規則をこのリポジトリの実装に当てはめた実行計画で、
  食い違ったら #47 が優先する。
- 制約: **guest のみ**（host ではベンチマーク・Spotlight・データ配置をしない）。**qrels は採点だけ**。
  **既存のデータ・結果を変更しない**。commit / push / issue close なし。
  集約値だけを残す。
- **製品既定について（2026-12-02 更新）**: この実験の実行時は製品既定を変えていな
  い。その後 owner の指示で、issue #51 の本文語規則が製品の標準になった
  （`20261201b-discovery-body-term-normalization.md` §0）。以下は当時の記録とし
  て残し、フラグ無しの benchmark 実行は現在は製品経路（本文優先＋フォールバック）
  を使う。
- **外部 API（Jev）は下流の比較対象として使ってよい**（owner が本セッションで許諾条件を確認済み）。
  ただし Discovery の**候補生成はローカルのまま**で、Jev は候補を作らない（§5）。

## 1. この実験の目的

Discovery の候補生成を「1 回に 1 つの信号だけ」変え、同じ凍結入力で baseline と比べ、
**次に調べる価値のある信号はどれか**を決める。変種は実験であって解決策ではない。
既存結果の原因を主張しないし、改善を約束もしない。

## 2. baseline（V0）と、毎回記録する項目

| 項目 | 内容 |
|---|---|
| コマンド | `kaseifu-bench run --systems kaseifu-discovery` |
| 入力 | 凍結マニフェスト。まず**固定の決定的サブセット**、利得を主張するときは既存の 100 入力 |
| 固定条件 | seed 42、候補上限 K=100、コーパス、qrels、guest の索引 |
| 出力先 | **新しい private run root**（既存の条件 A の結果を上書きしない） |

毎回の記録（#47 の要求）: 条件（A〜D のどれか）、サブセットの選び方と件数、マニフェスト sha256、
seed、K、source commit、バイナリの同一性（ビルド識別子）、guest 索引の readiness の証拠、分母。

## 3. 変種（1 回に 1 つだけ）

| ID | 変種 | 何が変わるか | 根拠（コード） |
|---|---|---|---|
| V0 | 現行のまま | — | — |
| **V1** | **opt-in の本文由来語**（実験時だけ有効） | 語の出所がファイル名・メタデータから本文へ | #47 の例。語の出所と抽出規則を記録する |
| V2 | 検索語の決定的順序 | クエリの語順が固定される（信号は変えない） | `extract_terms` は `HashSet` を反復する（`src/discovery/search_terms.rs:12`）ため**呼び出しごとに語順が変わり得る**。クエリは `terms.join(" ")`（`src/discovery/similarity.rs:198`） |
| V3 | 語フィルタを語単位の一致に | 「html5」「pdfs」等を**含む**語が丸ごと落ちなくなる | `normalize_terms` は `lower.contains(f)`（`src/discovery/search_terms.rs:134,165`） |
| V4 | 同一親ディレクトリを先に並べる | 並び順だけ（候補集合は不変） | `rank_documents` はスコア→mtime→path（`src/benchmark/systems.rs:728,785`） |

**V2 の位置づけ**: 信号ではなく**再現性の修復**。#47 は「観測された非決定性は記録し、利得の主張を
ブロックする」と定めているので、baseline が 2 回で一致しなかった場合に限り、V2 を次の前提として扱う。
一致した場合は V2 を後回しにする。

**実装の状態**: V0・V1・`body-sanitized`（#51）は測定済み（§12）。V2・V3・V4 は
**実装済み・未測定**で、フラグと実行コマンドは §13 にある。

**V1 を最初の信号変種にする理由（原因の主張ではない）**: 凍結マニフェストのファイル名戦略は
`opaque`（不透明名）か `docno` のどちらかで、マニフェストに記録されている（`src/benchmark/scatter.rs:20-24`）。
不透明名ならファイル名由来の語は意味を持ちにくい。**どちらなのかをまず記録し**、そのうえで
「語の出所を本文に変えたら候補が増えるか」を 1 つの信号として測る。

## 4. 指標（分母なしで指標を報告しない）

- Hit@1、Candidate Hit@K（Recall@K とは呼ばない）
- Coverage、候補 0 件の入力数、エラー数、タイムアウト数
- 入力あたりのクエリ語数
- 遅延（p50 / p95）は**クエリ遅延**として報告し、索引構築・readiness 確認と混ぜない
- **分母**（evaluated 入力数）を必ず併記する

## 5. 下流の比較対象としての Jev（候補生成には使わない）

Discovery の候補生成は**ローカルな信号だけ**で行う。Jev はその下流に置く比較対象であり、
**Discovery の候補を作らないし、候補生成の変種でもない**。既存の live Jev rerank をそのまま使う。

**適用条件（すべて満たすときだけ）**:

| 条件 | 内容 |
|---|---|
| preflight | レビュー済みの preflight が通り、対象条件・入力集合・モデル alias が記録されている |
| 候補 | **既存の Spotlight candidate sidecar**（`--jev-candidates`）。Discovery の候補を Jev の入力にしない |
| payload | 実バイトを保存し sha256 を記録（既存の dry-run の仕組み）。payload は Git に出さない |
| 本文 | 対象文書の `<TEXT>` 本文のみ（候補の本文は送らない） |
| 資格情報 | **env のみ**（`KASEIFU_KEY_SOURCE=env`）。無人実行で Keychain にフォールバックしない |
| 費用 | 入力トークン数と概算費用を記録する（見積りは測定として扱わない） |

満たさない場合は「not applicable」と記録する。**別の資格情報経路や別の候補源で代替しない。**

**報告のしかた**: Discovery（ローカル）と Jev rerank（下流）を別の列として並べ、
「Discovery の候補生成が Jev で改善した」とは書かない。Jev 列は
「同じ入力集合に対して、既存の下流 rerank がどこまで並べ替えるか」の参照値。

## 6. qrels の扱い（漏洩防止）

- 候補集合を**固定した後**に qrels を読む。実行記録に「その順序をどう強制したか」を書く。
- 変種・パラメータの選択や再実行を、judged positive を見て行わない。判断は完了した実行の集約値だけ。
- 語の生成に qrels・topics・judgment・known positive・採点済み候補リストを使わない。
- Jev 比較は**候補集合が凍結され、qrels 採点が終わった後**に実行する。Jev の出力を候補生成や
  変種の選択に戻さない（戻すと qrels 漏洩になる）。

## 7. 実行環境と順序（guest のみ）

1. **benchmark worker の in-flight 作業（同一候補の採点・C / D）が完了してから**始める。
2. guest 内で 1 回に 1 実行。同時に Spotlight / 索引を触る操作をしない。
3. 各実行の前に readiness を確認し、通らなければ **blocked** として失敗したゲートを記録する。host へ逃げない。
   Jev を測る回は、preflight と payload の確認も同じタイミングで行う（§5）。
4. 既存の条件 A の結果は保持し、再解釈しない。
5. 実行の前後で、コーパス・scatter・索引・既存結果が変わっていないことを**読み取り専用の証拠**
   （ハッシュまたはサイズ）で示す。

## 8. BDD 受け入れ基準

| # | 前提 | 操作 | 期待する振る舞い |
|---|---|---|---|
| B1 | 凍結マニフェスト、guest 索引 ready、固定サブセット | V0 を 2 回（同じ seed・K・source commit） | 入力集合とハッシュ、変種設定、集約指標が一致する。**一致しなければ記録し、利得の主張をしない** |
| B2 | 任意の実行 | 記録を確認 | 条件・サブセット規則と件数・マニフェスト hash・seed・K・source commit・バイナリ同一性・readiness 証拠・分母が揃っている |
| B3 | 変種 V1 | 実行 | baseline と**1 つだけ**違う。語の出所と抽出規則が記録されている |
| B4 | サブセットで利得 | 比較 | 同じ入力 ID 同士で per-input 比較されている（別サブセット・別設定と比べない）。利得を主張する前に 100 入力で再実行し、両方を報告する |
| B5 | 結果が null / 負 | 記録 | 完了した実験として反復ログに残す（失敗ではない） |
| B6 | 既定経路 | 変種フラグなしで `run` | 製品既定が変わらない（既存テストがそのまま通る）。当時の基準。2026-12-02 以降はフラグ無しが製品経路（冒頭の注記） |
| B7 | どの実行でも | — | host を使わない。既存データを書き換えない。出力は集約値のみ |
| B8 | Jev 比較を使う | preflight・sidecar・payload・資格情報を確認 | レビュー済み preflight、既存の Spotlight sidecar、実バイトの sha256、env のみの資格情報、`<TEXT>` 本文のみ、が揃っている。1 つでも欠けたら **not applicable** として記録し、代替経路を使わない |
| B9 | Jev 比較の結果 | 報告 | Discovery（ローカル）と Jev（下流）が別の列で報告され、Jev が候補を作ったとは書かない。トークン数と概算費用が併記される |

## 9. 最初の統制された 1 回（提案）

**サブセットで V0 を 2 回 →（非決定性が出たら V2、出なければ V1 を 1 回）**。

1. 凍結マニフェストから**固定の決定的サブセット**を作る（例: マニフェスト順の先頭 N 件。乱数を使わない）。
   N と選び方、サブセット manifest の sha256 を記録する。
2. V0 を 2 回実行し、B1 を確認する（ここで入力数・分母・skip 内訳・指標が一致するか）。
3. baseline が一致した場合: **V1（opt-in 本文由来語）を 1 回**実行し、同じ入力 ID で per-input 比較する。
4. baseline が一致しなかった場合: その事実を**独立した発見**として記録し、V2 で語順を固定してから V1 に進む。
5. 利得が出た場合だけ、既存の 100 入力マニフェストで再実行する（B4）。
6. 同じ入力集合について、**下流の Jev rerank を 1 回**測る（B8 の条件がすべて揃うときだけ）。
   Discovery の列とは別に報告し、トークン数と概算費用を添える。条件が揃わなければ not applicable。

**順序**: ローカルの反復（V0 → V2 / V1）が終わってから Jev を 1 回だけ測る。Jev を先に測らない
（費用がかかるうえ、候補生成の差と下流の差が混ざる）。C / D のベンチマーク実行と重ならない時刻に行う。

**この段階で主張できること**: サブセットにおける V0 の再現性の有無、V1 の差分、
下流 Jev rerank の参照値（条件が揃った場合）。
**主張できないこと**: Discovery の改善、条件 B〜D の値、原因の特定、Jev が Discovery の候補を作るという主張。

## 10. やらないこと（#47 の Out of scope に一致）

- Discovery の既定・意味・閾値・係数・並びの変更、製品 UI / CLI の変更。
- qrels による rerank、topics / judgment / known positive を使った候補生成やファイル選択。
- host での実行。
- **Jev を候補生成に使うこと**（下流の比較対象としてのみ使う）。Jev 以外の外部 API。
- cleanup・削除・データ移動・再 scatter・再インデックス・索引リセット・VM 変更。
- #44 の B〜D を解除・完成させること（#44 の範囲）。

## 11. 実装メモ（変種の入れ方）

- 変種は `kaseifu-bench` 側の opt-in として持ち、製品経路は現行のまま（`None`）。
- 語の出所（V1）は「ファイル名・メタデータ」か「本文」かを**実行記録に明示**する。
- 1 変種につき「既定では呼ばれない」ことをテストで固定する（B6）。
- 変種名をレポートに残す（結果の出所が後から分かるように）。

## 12. 最初の統制された 1 回の結果（2026-11-30）

固定サブセット（マニフェスト順の先頭 50 件、乱数なし）、条件 A、seed 42、`K = 100`、guest のみ。
実行したバイナリは `kaseifu-bench` 0.16.0、SHA-256 `238546d6…`（host と guest で同一）。
分母 50、skip 0、エラー 0、timeout 0。各実行の前に索引ゲートが 5/5（名前・本文）で通った。

| 実行 | Hit@1 | Candidate Hit@5 / @10 / @20 / @100 | Coverage | 候補なし | 検索語 平均 / 中央値 / p95 / 最大 | レイテンシ 平均 / p95 |
|---|---:|---|---:|---:|---|---|
| V0 既定 | .00 | .00 / .00 / .00 / .00 | .24 | 38 | 4.08 / 4 / 5 / 5 | 259.2 / 310 ms |
| V0 メタデータ明示 | .00 | .00 / .00 / .00 / .00 | .24 | 38 | 4.08 / 4 / 5 / 5 | 258.8 / 327 ms |
| V1 本文語 | **.20** | .32 / .40 / .46 / .56 | **.74** | 13 | 19.96 / 20 / 20 / 20 | 659.2 / 1,477 ms |

- **再現性**: V0 を 2 回実行し、指標が一致した（B1）。V0 の候補 sidecar は
  `140a4473…` で、明示メタデータ実行とも 1 バイト違わない。既定経路は
  `diagnostics.discovery_terms` を持たず、レポートの形も従来のまま（B6）。
- **入力ごとの比較（B5）**: V1 が新たに当たったのは 10 件、落としたのは 0 件、両方とも外したのは 40 件。
  Coverage の内訳は、V1 のみ 26 件、V0 のみ 1 件、両方 11 件、どちらもなし 12 件。
- **語の出所の記録（B3）**: `reproducibility.information_source` は本文版で
  「document body terms」を名乗り、制約文も本文版用に差し替わる。
  `diagnostics.discovery_terms.source` は `metadata` / `body` を記録する。
- **V1 の候補数は Spotlight の 9,999 件ウィンドウに達する**。Candidate Hit@100 は
  その先頭 100 件で計算しており、9,999 件全体ではない。
- V1 の sidecar は `abe146e4…` で、実装を作り直す前の実行とも一致した。

**この結果から言えること**: この条件・このサブセットでは、既定の語（ファイル名・メタデータ）では
候補が見つからず、本文由来の語に替えると Candidate Hit@100 が 0 から 0.56 に上がった。
**この 2026-11-30 の結果だけから言えないこと**: 100 入力全体・条件 B〜D での値、統計的有意性、
V1 を製品にすると決めたこと（100 入力 A は §12.1、B〜D の本文語は #51 計画 §7.6 で追加測定）。
V1 は検索語だけを替える変種で、文書の順位付けは依然としてファイル名と拡張子に基づく。

**`body-sanitized`（#51）は 2026-12-02 に測定済み**：語規則は
`20261201b-discovery-body-term-normalization.md` で決定・実装され、フィクスチャで固定されて
いる。50 入力・条件 A の比較結果は同文書 §7.4 と集約レポート §14.3 にあり、Hit@1 は
`body` .20 / `body-sanitized` .22 / TF-IDF .52、coverage は .74 / .34 / 1.00。
上の V1（`body`）の値は `body-sanitized` の結果ではないので、代用しない。

### 12.1 100 入力での追試（2026-12-02、現行ビルド）

固定 100 入力マニフェスト、条件 A、seed 42、`K = 100`、guest のみ。バイナリは commit
`a674f2e` の `kaseifu-bench` 0.16.0、SHA-256 `b472369f…`。分母 100、skip 0、error 0、
timeout 0。

| 実行 | Hit@1 | Candidate Hit@5 / @10 / @20 / @50 / @100 | Coverage | 候補なし | 遅延 平均 / p50 / p95 ms |
|---|---:|---|---:|---:|---|
| V0 既定 | .00 | .00 / .00 / .00 / .00 / .00 | .24 | 76 | 250.78 / 207 / 378 |
| V1 本文語 | .15 | .27 / .38 / .42 / .47 / .50 | .73 | 27 | 576.13 / 305 / 1,514 |

入力ごとの比較（同じ 100 入力）: V1 が新たに当たったのは 15 件、落としたのは 0 件、
どちらも外したのは 85 件。coverage は両方 19 件、V0 のみ 5 件、V1 のみ 54 件、
どちらもなし 22 件。

この 100 入力の値は、2026-12-01 の確認実行（V1 .15 / .73 / 27、V0 .00 / .24 / 76）と
一致する。ただしその確認実行のバイナリは source commit を特定できなかったため、
上の表を現行ビルドの記録とする。同じ V1 本文語は #51 の 100 入力拡張で条件 B〜D でも
測っており、Hit@1 は B .16 / C .17 / D .17、coverage はすべて .73 だった（#51 計画 §7.6）。
これは追加の測定であり、条件間の差の原因や統計的有意性は主張しない。

**未実施の変種**: V2（検索語の決定的順序）、V3（語単位フィルタ）、V4（同一親
ディレクトリ優先）は **実装済み・未測定**。実装と実行コマンドは §13 にある。
V2 は baseline が 2 回で一致しなかった場合の前提であり（§3）、V0 の 2 回が一致
したため後回しにした。

### 12.2 #47 受け入れ確認と次の調査対象（2026-12-02）

#47 の受け入れ基準に対する状態:

| 基準 | 状態 |
|---|---|
| baseline の再現性 | **満たす**。以前の統制実行で V0 を 2 回、sidecar `140a4473…` と集約値が一致。今回の V0 も .00 / .24 / 76 を再現 |
| 記録項目（条件・サブセット規則と件数・manifest hash・seed・K・source commit・binary 同一性・readiness・分母） | **満たす**。§12.1 とレポート §14.4 |
| 変種は 1 信号だけ変える | **満たす**。V1 は語の出所だけを本文に変え、`diagnostics.discovery_terms.source=body` を記録 |
| 同じ入力 ID での per-input 比較 | **満たす**。15 件 gain、0 件 loss、85 件 both miss |
| サブセットで利得が出たら 100 入力で再実行 | **満たす**。50 入力の V1 後、100 入力で .15 / .73 / 27 を測定 |
| 指標・分母・遅延スコープ・エラー/タイムアウト | **満たす**。§12.1 と §7.4 |
| qrels は候補凍結後の採点だけ | **満たす**。語の選択・調整に使っていない |
| 製品既定を変えない | **満たす**（実験の実行時）。その後 2026-12-02 の owner 指示で本文語が製品標準になった（冒頭の注記） |
| 既存データ・scatter・索引・結果を変更しない | **満たす**。`verify-scatter` と専用 run root |

**次の調査対象は V4（同一親ディレクトリ優先）** とする。V1 は 100 入力 A で 73 入力を
被覆したが Hit@1 は 15 件で、候補集合内の順位付けに改善余地がある。V4 はその順位付けだけを
変える。

## 13. V2 / V3 / V4 の実装（未測定）

3 変種を `kaseifu-bench` の opt-in として実装した。**測定はしていない**。
当時、製品既定（フラグなし）は語・クエリ・順位・JSON のすべてで従来のままで、
それを固定する回帰テストを追加した（§13.4）。2026-12-02 以降はフラグ無しが製品経路
（本文優先＋フォールバック）になり、`--discovery-terms metadata` を明示したときだけ
当時の既定（ファイル名・メタデータ語）になる。§13.4 の該当テストもその形に更新した。

### 13.1 フラグと実行コマンド

`$B` はゲストの `kaseifu-bench`、`$R` は新しい private run root（§7.2 と同じ
マニフェスト・seed・K）。

| 変種 | フラグ | 何を選ぶか |
|---|---|---|
| V2 | `--discovery-terms metadata-sorted` | ファイル名・メタデータ語を**決まった順序**で検索する |
| V3 | `--discovery-terms metadata-word-filter` | 同じ語を**語単位の一致**でフィルタする |
| V4 | `--discovery-rank same-parent-first` | 候補の**並び順だけ**を入力と同じディレクトリ優先にする |

```bash
# 比較の基準（当時の既定。現在のフラグ無しは製品経路＝本文優先＋フォールバック）
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 --format json

# V2: 検索語の決定的順序
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-terms metadata-sorted --format json

# V3: 語単位の語フィルタ
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-terms metadata-word-filter --format json

# V4: 同一親ディレクトリを先に並べる
$B --workspace $R run --system kaseifu --seed 42 --candidate-k 100 \
  --discovery-rank same-parent-first --format json
```

`--discovery-terms` と `--discovery-rank` はどちらも `--system kaseifu` 以外
では使用エラーになる（`validate_discovery_terms` / `validate_discovery_rank`、
`src/benchmark/cli.rs`）。値は大文字小文字を区別しない。

### 13.2 各変種が変えるもの・変えないもの

| 変種 | 変える | 変えない |
|---|---|---|
| V2 | クエリ文字列の語順（コードポイント順） | 語の集合、検索、スコア、並び、候補集合 |
| V3 | 語フィルタの一致規則（部分一致 → 語単位の一致） | 語の抽出、語順、検索、スコア、並び、候補集合 |
| V4 | 候補の並び順（同一親ディレクトリの群を先に、群の中は従来順） | 候補集合、クエリ、スコア、語の規則 |

- **V2** は信号ではなく再現性の修復（§3）。`extract_terms` の `HashSet` 反復順を
  置き換えるのではなく、`extract_terms_sorted`（`src/discovery/search_terms.rs`）
  を別に用意し、benchmark 側だけがそれを選ぶ。
- **V3** はフィルタの一致規則だけを変える。`downloads` 自身のような
  **フィルタ語そのもの**は従来どおり落ち、2 語の `open with` も 1 つの語の連なり
  として落ちる。落ちなくなるのは「フィルタ語を**含むだけ**の語」（`html5`、
  `pdfs`、`relatedness` など）。
- **V4** は `rank_documents_with_order`（`src/benchmark/systems.rs`）で
  同一親ディレクトリの群を先に並べる。**候補集合は変えない**（フィルタしない）。

**測定上の注意（実装中に分かったこと）**:

- **V4 は条件 A（`--strategy flat`）では V0 と同じ結果になる。** 全候補が同じ
  1 ディレクトリにあるため「同一親ディレクトリ優先」が並べ替える対象を持たない。
  V4 の効果を見るには複数ディレクトリの条件（B〜D のレイアウト）が要る。
  1 ディレクトリのフィクスチャで V0 と一致することをテストで固定してある。
- **V2 が直すのは「プロセス間」だけではない。** `std` の `HashSet` は集合ごとに
  種を変えるため、同じプロセス内の 2 回の `extract_terms` でも語順が変わり得る
  （実装中にテストで観測した）。つまり V0 のクエリ文字列は呼び出しごとに変わり
  得るが、`mdfind` は語の並びを連言として読むので候補集合は影響を受けない。
  これは §12 の再現性（sidecar がバイト一致）と矛盾しない。
- **組み合わせない**: §3 の規則どおり 1 回に 1 変種。`--discovery-terms` の値は
  排他で、V2 と V3 を同時に選ぶ値は用意していない。`--discovery-rank` は語源と
  独立だが、測定は V4 単独（既定の語源）で行う。

### 13.3 レポートに残る項目

既存の形を変えず、値だけを増やした。

| 変種 | `diagnostics.discovery_terms.source` | `reproducibility.information_source` | 制約行 |
|---|---|---|---|
| V0 / `metadata` | `metadata`（フラグ明示時のみ） | 従来のまま | 従来の 5 行 |
| V2 | `metadata-sorted` | `KASEIFU_METADATA_SORTED_INFORMATION_SOURCE` | 従来の 5 行（語源は同じなので制約文は偽にならない） |
| V3 | `metadata-word-filter` | `KASEIFU_METADATA_WORD_FILTER_INFORMATION_SOURCE` | 従来の 5 行 |
| V4 | 語の統計なので触らない | 従来の文面 + `KASEIFU_SAME_PARENT_FIRST_ORDER_NOTE` | 従来の 5 行（行は増やさない） |

- `DiscoveryTermStats` のフィールド（`source` / `terms` /
  `inputs_with_empty_terms`）と JSON キーは変えていない。
- V4 は語の統計ではないので `diagnostics.discovery_terms` を出さない。順序の
  変種は `information_source` にだけ記録される。

### 13.4 実装とテスト

| 場所 | 内容 |
|---|---|
| `src/discovery/search_terms.rs` | `signal_terms`（共通の抽出）、`extract_terms_sorted`（V2）、`normalize_terms_whole_words` と `words` / `contains_word_run`（V3）。`extract_terms` と `normalize_terms` の挙動は不変 |
| `src/discovery/mod.rs` | 2 つの新しい関数の re-export |
| `src/benchmark/systems.rs` | `DiscoveryTermSource::{MetadataSorted, MetadataWordFilter}`、`DiscoveryRankOrder`（`score-mtime-path` / `same-parent-first`）、`rank_documents_with_order`、`predict_kaseifu_with_source` の引数追加、情報源の定数 |
| `src/benchmark/run.rs` | `RunRequest.discovery_rank`、`information_source_for` の変種文面、`DiscoveryTermStats.source` の値を記録 |
| `src/benchmark/cli.rs` | `--discovery-terms` のヘルプに 2 値、`--discovery-rank` の追加、`validate_discovery_rank` |

テスト（すべて**合成テキスト**のフィクスチャ。TREC 本文・qrels・実ユーザー
パスを使わない）:

| 何を固定するか | テスト |
|---|---|
| V2 が同じ語集合を 1 つの順序で返す | `discovery::search_terms::tests::test_extract_terms_sorted_searches_the_same_terms_in_one_order` |
| V3 がフィルタ語を含むだけの語を残す | `...::test_normalize_terms_whole_words_keeps_words_that_contain_a_filter` |
| V3 がフィルタ語自体・大文字小文字・2 語の句を従来どおり落とす | `...::test_normalize_terms_whole_words_still_drops_the_filter_words` |
| V4 が群の順だけを変え、集合を変えない | `benchmark::systems::tests::same_parent_first_orders_one_group_first_without_changing_the_set` |
| **既定経路**（フラグ無し＝製品経路。2026-12-02 に owner 指示で本文優先へ変わった） | `...::the_sorted_metadata_variant_changes_only_the_query_order`、`...::the_benchmark_default_is_the_product_query_path` |
| V3 のクエリ差分とメタデータ規則のクエリ | `...::the_word_filter_variant_keeps_a_term_that_contains_a_filter_word` |
| 値の解析と Kaseifu 限定の検証 | `...::discovery_term_sources_parse_and_name_themselves`、`...::discovery_rank_orders_parse_and_name_themselves`、`benchmark::cli::tests::the_metadata_variants_and_the_order_variant_are_kaseifu_options` |
| レポート文面（情報源と制約行） | `benchmark::run::tests::the_metadata_variants_record_their_own_information_source`、`...::the_order_variant_is_recorded_next_to_the_term_source` |

**この節で主張できること**: 3 変種が実装され、フラグで選べ、当時は既定経路が変
わっていなかったこと。**主張できないこと**: どの変種も指標を改善すること（未測定）、
100 入力全体・条件 B〜D の値（V2/V3 は未測定、V4 は B/D が未測定）、
統計的有意性。

## 14. V2 / V3 / V4 の測定計画（事前登録。実行は未了）

この節は**実行前の登録**である。数値は書かない。測定は §14.3 の理由で未実施
なので、ここに書くのは「何を、どの条件で、何回、どの判定規則で見るか」だけで
ある。実行した人は結果をこの節の表に足し、判定を書く。

### 14.1 なぜ未実施か（2026-12-02 時点のブロッカー）

測定は §7 のとおり `spotlight-test` guest の中だけで行う。2026-12-02 のこの
セッションでは、同じ guest を別の作業が直列の測定に使っており、重なった実行は
レイテンシ・壁時計・メモリの値を無効にする。したがって 3 変種の `run` は行って
いない。**この節に数値を足して「測った」ことにしない。**

ブロッカーは「guest が空くこと」だけで、他に前提は無い（変種は実装済み、
テスト済み、マニフェスト・索引・seed・K は §7.2 のまま使える）。

### 14.2 測定する腕（1 回に 1 変種）

| 変種 | 条件 | 腕 | なぜこの条件か |
|---|---|---|---|
| V2 | A | baseline（フラグ無し）と `--discovery-terms metadata-sorted` | 語集合を変えないので、差が出るとしたら検索語の順序だけ |
| V3 | A | baseline と `--discovery-terms metadata-word-filter` | 語フィルタの一致規則だけを変える |
| V4 | **B と D** | baseline と `--discovery-rank same-parent-first` | 条件 A は全候補が 1 ディレクトリなので V4 は V0 と一致する（§13.2）。並べ替えの対象を持つのは複数ディレクトリの条件だけ |

- 各条件の baseline は**その条件で取り直す**。他条件の baseline と比べない
  （§8 と同じ規則）。
- 1 回に 1 変種。`--discovery-terms` と `--discovery-rank` を組み合わせない。
- V2/V3 を B〜D で追加するのは、A の結果が出た後の任意の追加であり、
  #47 の受け入れ条件ではない。

### 14.3 固定する設定（§7.2 から変えない）

| 項目 | 値 |
|---|---|
| 実行環境 | `spotlight-test` guest のみ |
| マニフェスト | 凍結 100 入力（internal hash `802e5031…`） |
| seed / K | 42 / `--candidate-k 100` |
| コーパス・索引 | 既存。新しい scatter・索引を作らない |
| 実行順 | gate を 1 回、そのあと baseline → 変種を直列。重ねない |
| 出力 | 新しい private run root（既存を上書きしない） |
| qrels | 候補を凍結した後の採点だけ |

実行コマンドは §13.1 の 4 本。baseline と変種で `--workspace` の下だけを分け、
マニフェスト・seed・K は同じ値を使う。

### 14.4 記録する項目（各腕）

§2 の共通項目に加えて:

- 条件、マニフェスト hash、seed、K、source commit、バイナリ SHA-256
- readiness 証拠（`check-index` の結果と scoped 被覆。サンプル数も書く）
- Hit@1、Candidate Hit@5/10/20/100（**Recall@K ではない**）、coverage、
  候補 0 件数、error / timeout 件数、**分母**
- 入力あたりの語数分布（`diagnostics.discovery_terms`）
- クエリ遅延の p50 / p95 と、その計測範囲（索引構築を含まないこと）
- sidecar（候補リスト）の SHA-256。baseline と変種で**集合が同じか違うか**を
  言えるようにする

### 14.5 判定規則（実行前に固定する）

「利得」と呼ぶのは、次の**すべて**を満たす場合だけ:

1. 同じ条件・同じ入力集合で、Hit@1 が baseline より高い。
2. coverage と Candidate Hit@100 が baseline より低くない。
3. 低下した入力が 0 件（入力ごとの対応で確認する）。

1 つでも欠ければ**null または negative** として記録し、それで 1 回の実験は
完了である（§8）。「惜しい」「傾向がある」は判定に使わない。

- V2 は語集合を変えないので、候補集合（sidecar）が baseline と一致することを
  期待する。**一致しなければ、それは語順以外の差が入った証拠**なので、測定を
  やり直す（変種の実装を疑う）。
- V3 は語集合を変えるので sidecar が変わってよい。変わった入力を集計する。
- V4 は候補集合を変えず並びだけを変えるので、sidecar は一致し、Hit@1 と
  Candidate Hit@5 だけが動くはずである。sidecar が変わったら実装を疑う。

### 14.6 結果（未測定）

| 変種 | 条件 | Hit@1 | CandHit@5/10/20/100 | coverage | 候補 0 | 判定 |
|---|---|---:|---|---:|---:|---|
| V2 | A | — | — | — | — | 未測定 |
| V3 | A | — | — | — | — | 未測定 |
| V4 | B | — | — | — | — | 未測定 |
| V4 | D | — | — | — | — | 未測定 |

### 14.7 この測定が #47 に対して意味すること

#47 の完了条件は「反復ログが次の調査対象を記録していること（null を含む）」で
あり、§12.2 と `20261128-trec-pilot-condition-a-results.md` 14.13 が V4 を次の
対象として記録している。つまり**この測定は #47 の完了条件そのものではない**。
一方で、実装済みの 3 変種を未測定のまま「結果」として扱わない、という §8 の
B5（null / 負の結果も「完了した実験」として記録する）と B3（変種は baseline と
1 つだけ違う）の規則は残る。したがって §14.6 が埋まるか、owner がこの系列を
止めるまで、3 変種は「実装済み・未測定」のままにする。
