# パス形状係数の校正手順（再現用）

- 対象: `src/discovery/scoring.rs` の `DEPTH_PENALTY_PER_LEVEL` /
  `WORKTREE_PENALTY` / `KNOWN_DIR_BONUS`（実行時は `ShapeCoefficients` の既定値）
- 追跡 issue: [#23](https://github.com/smapira/kaseifu/issues/23)（規則の正本）
- 計画記録: [`20261201a-issue23-discovery-scope-and-calibration-plan.md`](20261201a-issue23-discovery-scope-and-calibration-plan.md)
- 状態: **計測器は用意済み（`kaseifu-bench calibrate`）。実測は未実施。**
  この文書に数値は書かない。測った人が §5 の表を埋める。

## 1. この手順が答える問い

現在の 3 係数は合成した証拠行に対する順位で決めた暫定値で、実データの分布に
対する根拠が無い。「所属先として正しいフォルダが上位に来るか」を、係数を
変える前後で同じ入力・同じ条件で測る。

変える対象と候補値:

| 順 | 係数（`--shape-coefficients` の名前） | 現在値 | 1 回に動かす範囲（目安） |
|---|---|---|---|
| 1 | `depth-per-level` | 0.015 | 0 / 0.005 / 0.015 / 0.030 |
| 2 | `worktree` | 0.18 | 0 / 0.09 / 0.18 / 0.30 |
| 3 | `known-dir` | 0.10 | 0 / 0.05 / 0.10 / 0.20 |

1 回の実行で動かすのは 1 つだけ。複数を同時に動かすと、どの項が順位を
変えたのかを言えなくなる。

第 1 段階（§2〜§5）は**合成フィクスチャ**で、係数の効き方と向きを測る。
第 2 段階（§6）は実索引で同じ問いを確かめる。第 1 段階だけで定数を変える
判断はしない（合成した入力に対する結果なので、実データの代用にしない）。

## 2. 計測器

製品 CLI（`kaseifu`）に係数のフラグは無い。**上書き口は `kaseifu-bench` の
1 つだけ**:

```sh
kaseifu-bench calibrate --fixture DIR \
  --shape-coefficients depth-per-level=<数値>,worktree=<数値>,known-dir=<数値>
```

- 3 つとも明示する。1 つでも欠けると usage error（欠けた腕を出荷値で
  走らせて、別の腕として記録する事故を防ぐ）。
- 各値は 0〜1 の有限数。範囲外・数値でない・名前が違う・重複は usage error。
- `--shape-coefficients` を省略すると出荷値（0.015 / 0.18 / 0.10）。この
  既定は製品の既定と同じ値で、テストが一致を固定している。
- 実行内容: §3 のフィクスチャを生成し、各入力について Discovery の
  検索・採点・フォルダ集約を回し、正解フォルダの順位を集約する。
  検索は `mdfind -onlyin <フィクスチャ根>` で、返ったパスは根の内側か
  再確認する。TREC のデータも実ホームの配置も読まない・書かない。
- クエリ語は生成したファイル名の語だけ。名前はこちらで作ったものなので
  メタデータを読む必要がなく、機械ごとの種別語を持ち込むと全ファイルが
  同じように当たってしまう。
- 出力（`--format json`）: `ndcg_at_5`、`top1_accuracy`、`in_top5_accuracy`、
  `no_candidate_rate`、`truncated_inputs`、`inputs`、`files`、適用した係数。

## 3. フィクスチャの形

生成されるのは次の木だけ（相対パス）:

```text
inbox/                            整理対象の 4 ファイル（この親は候補にならない）
Documents/                        正解の行き先。標準フォルダの形
Archive/2024/q1/q2/q3/q4/q5/q6/q7/q8/q9/   同じ名前のコピー（11 階層下）
Projects/sample-repo/.git/        作業ツリーの目印
Projects/sample-repo/assets/      同じ名前のコピー（作業ツリー内）
Desktop/  Pictures/               形だけの標準フォルダ（証拠を持たない）
```

- 各入力のファイル名は `alpine meadow <番号> scan.txt`。コピーのうち
  `Documents` のものだけ `... scan draft.txt` と 1 語違いで、ファイル名の
  証拠は正解フォルダがいちばん弱い。**係数だけが正解フォルダを 1 位に
  する**ので、係数を外すと順位が動く。
- 深い入れ子は 11 階層で、深さの上限（8 階層）に達している。作業ツリーの
  コピーだけが `.git` の下にある。
- 中身は全ファイル同一の合成 1 行。ファイル名に現れない語だけなので、
  本文一致が証拠を捏造しない。TREC 本文・qrels・実在のパスや名前は入らない。
- 生成は決定的で、2 回生成しても同じ木になる。既存ファイルは作り直すので
  mtime は新しくなり、年齢補正（1 日未満は無視）は測定に入らない。
- 置き場所は利用者が指定するプライベートなディレクトリ。**リポジトリ内・
  git 作業ツリー内・discovery が候補にしないフォルダ（`/tmp`、`Library` など）
  はコマンドが拒否する**（前者はコミット混入、後者は候補ゼロになるため）。
- 索引済みのボリュームに置く。索引がまだ届いていないと候補ゼロで終わり、
  コマンドは exit 1 と「索引を待て」の案内を出す。

## 4. 1 ラウンドのコマンド

```sh
cargo build --release
BENCH=./target/release/kaseifu-bench
FIXTURE="$HOME/Documents/kaseifu-calibration-fixture"   # 索引済み・リポジトリ外
PRIVATE="$HOME/Documents/kaseifu-calibration-records"   # 控え。コミットしない
mkdir -p "$PRIVATE"

# 1) フィクスチャを生成する。索引が届く前なのでこの回の数値は使わない
#    （候補ゼロなら exit 1。それでも木は作られている）
"$BENCH" calibrate --fixture "$FIXTURE" > "$PRIVATE/generate.log" 2>&1 || true

# 2) 索引待ち。生成ファイルは 16 件。0 件なら mdimport の完了を待つ
mdfind -onlyin "$FIXTURE" 'alpine meadow' | wc -l

# 3) 入力の同一性を控える（集約値と一緒に記録する）
find "$FIXTURE" -type f -print | LC_ALL=C sort | shasum -a 256

# 4) ベースライン（索引が届いてから取る）
"$BENCH" calibrate --fixture "$FIXTURE" --format json > "$PRIVATE/baseline.json"

# 5) 係数を 1 つだけ動かす。他は出荷値を明示して並べる
for v in 0 0.005 0.015 0.030; do
  "$BENCH" calibrate --fixture "$FIXTURE" --format json \
    --shape-coefficients "depth-per-level=$v,worktree=0.18,known-dir=0.10" \
    > "$PRIVATE/depth-$v.json"
done
for v in 0 0.09 0.18 0.30; do
  "$BENCH" calibrate --fixture "$FIXTURE" --format json \
    --shape-coefficients "depth-per-level=0.015,worktree=$v,known-dir=0.10" \
    > "$PRIVATE/worktree-$v.json"
done
for v in 0 0.05 0.10 0.20; do
  "$BENCH" calibrate --fixture "$FIXTURE" --format json \
    --shape-coefficients "depth-per-level=0.015,worktree=0.18,known-dir=$v" \
    > "$PRIVATE/known-dir-$v.json"
done

# 6) §5 の表に写す値を取り出す
for f in "$PRIVATE"/*.json; do
  printf '%s ' "$(basename "$f" .json)"
  python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(d["ndcg_at_5"], d["top1_accuracy"], d["in_top5_accuracy"], d["no_candidate_rate"], d["truncated_inputs"])' "$f"
done
```

- 各ループには出荷値自身（0.015 / 0.18 / 0.10）も入る。その腕は
  `baseline.json` と同じ値になるので、表の baseline 行は 1 つだけ書く。
- 同じラウンドの腕は**同じフィクスチャ根**を使う。コマンドは毎回その木を
  作り直すが、生成は決定的なので入力は同じ（mtime だけ新しくなる）。
- 1 回目の生成で `mdfind` の件数が 0 のあいだは、4) 以降を始めない。
  `no_candidate_rate` が 1.0 の腕は結果ではない（索引が未達）。その腕は
  捨てて、索引が届いてから取り直す。
- 各腕は独立に走る。1 つの腕の出力が次の腕に影響しない。

## 5. 集約表（この表を埋める）

判定は「出荷値の行と比べて nDCG@5 が上回ったか」だけ。同点は上回りと
みなさない。

| 腕 | `depth-per-level` | `worktree` | `known-dir` | nDCG@5 | 1 位正解率 | 上位5正解率 | 候補ゼロ率 | 打ち切り | 出荷値との比較 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| baseline（出荷値） | 0.015 | 0.18 | 0.10 | | | | | | — |
| depth | 0 | 0.18 | 0.10 | | | | | | |
| depth | 0.005 | 0.18 | 0.10 | | | | | | |
| depth | 0.030 | 0.18 | 0.10 | | | | | | |
| worktree | 0.015 | 0 | 0.10 | | | | | | |
| worktree | 0.015 | 0.09 | 0.10 | | | | | | |
| worktree | 0.015 | 0.30 | 0.10 | | | | | | |
| known-dir | 0.015 | 0.18 | 0 | | | | | | |
| known-dir | 0.015 | 0.18 | 0.05 | | | | | | |
| known-dir | 0.015 | 0.18 | 0.20 | | | | | | |

一緒に記録するもの（表の外）:

- 日時・macOS の版・kaseifu の commit（`git rev-parse HEAD` と dirty の有無）
- フィクスチャの根（**種類の名前まで**。利用者名を含む実パスは書かない）
- 入力の同一性（§4 の `shasum`）
- 索引 readiness の証拠（§4 の `mdfind` 件数）
- 候補ゼロが出た腕と、取り直したかどうか

## 6. 第 2 段階: 実索引での確認

合成フィクスチャは係数の向きを測るが、実データの分布は代用できない。
第 1 段階で向きが確認できた係数だけ、実索引で同じ問いを確かめる。

- スコープは**ホーム直下の標準フォルダ 1 つ**（例: `~/Desktop`）。`--roots`
  で明示する（設定ファイルは使わない。計測条件を引数に固定するため）。
- 記録するのは**フォルダの種類名**まで（「Desktop」）。フルパス・利用者名・
  ファイル名はコミットする文書に書かない。
- 索引の準備を先に確かめる:
  `mdfind -onlyin <SCOPE> 'kMDItemFSName == "*.txt"' | wc -l` が 0 でないこと、
  直近に作ったファイルが `mdfind` で見つかること。`mdimport` の実行中は測らない。

### 6.1 入力の決定的サンプリング

```sh
SCOPE="$HOME/Desktop"            # 上のスコープ
find "$SCOPE" -type f -print | LC_ALL=C sort > "$PRIVATE/sample.all"
N=$(wc -l < "$PRIVATE/sample.all")
K=$(( N / 40 )); [ "$K" -lt 1 ] && K=1
awk -v k="$K" 'NR % k == 1' "$PRIVATE/sample.all" > "$PRIVATE/sample.txt"
M=$(wc -l < "$PRIVATE/sample.txt")
```

- 規則は「パスを `LC_ALL=C` でソートし、先頭から `k = max(1, N/40)` 件おきに
  採る」。`find` の出力順に依存しない。
- 記録するのは `N`、`K`、`M`、ソート済み一覧の sha256 だけ。一覧は `$PRIVATE`
  に置き、コミットしない。
- 索引のファイルが増減するとサンプルも変わる。**比較する 2 回は同じ
  `$PRIVATE/sample.txt` を使い回す**（サンプリングを取り直さない）。

### 6.2 指標

各対象ファイルについて、候補フォルダの順位を取る:

```sh
kaseifu discover "$FILE" --roots "$SCOPE" --all --format json
```

ラベル: 先頭 5 候補について、所有者が「このフォルダが正しい（1 つだけ）」
または「無し」を付ける。ラベル表も `$PRIVATE` に置き、コミットしない。

| 指標 | 定義 |
|---|---|
| **nDCG@5** | 正解が順位 r（1 始まり、r ≤ 5）なら `1 / log2(r + 1)`、それ以外 0。IDCG@5 = 1。サンプル平均 |
| 1 位正解率 | 正解が 1 位のファイルの割合 |
| 候補内正解率 | 正解が上位 5 件に入ったファイルの割合 |
| 候補ゼロ率 | `discover` が候補を返さなかったファイルの割合 |
| 打ち切り件数 | 候補上限で切られたファイル数 |
| 母数 | `N`、`K`、`M` |

この段では係数の変更ごとに、§7 の規則どおり定数を書き換えてビルドし直し、
同じ `sample.txt` とラベルで測る。第 1 段階の `calibrate` の出力は別の入力・
別の製品経路なので、実索引の値の代用にしない。

## 7. 係数を変えるときの規則

- 測っていない値に変えない。根拠のない変更はこの手順の目的に反する。
- 3 つを同時に変えない（§1）。
- **第 1 段階だけで定数を変えない。** 第 2 段階で同じ向きが確認できたものだけ
  を変える。
- 変更は 1 コミット 1 係数とし、コミットメッセージにこの文書の記録節を指す。
- 変えたら `tests/v119_spotlight_scope_test.rs` の合成証拠の期待値と、
  `tests/v138_path_shape_coefficients_test.rs` の既定値の固定を確かめる。
- **「整理前」と「整理後」をまたいで比較しない**。候補集合が変わるため。
  #23 のコメントの規則をそのまま適用する。
  - 整理前: 2026-11-08 取得済み
  - 整理後: 未取得（Desktop 配下のディレクトリを移動した後）
- 提示仕様（#24: 並び順・reason・Jev ペイロード）が変わると順位と ID が
  動く。母数を取る前に仕様を固めるか、仕様の版を併記する。

## 8. プライバシー規則

- コミットする文書・issue に書いてよいのは**集約値だけ**（率、平均、件数、
  ハッシュ、フォルダの種類名）。
- 書いてはいけないもの: 実パス（利用者名を含む）、ファイル名、文書名、
  ディレクトリ名の一覧、ラベル表、`discover` の生の JSON 出力。
- ラベル表とサンプル一覧はリポジトリ外の `$PRIVATE` に置き、`.gitignore`
  に頼らず最初から追跡対象外の場所で扱う。
- 合成フィクスチャのパスとファイル名は合成なので記録してよいが、置き場所の
  実パスは書かない（種類の名前まで）。

## 9. 記録テンプレート

```text
## 計測: <第1段階: 合成フィクスチャ | 第2段階: 整理前 / 整理後> / <係数名> = <変更前> → <変更後>
- 日時・macOS の版・kaseifu の commit（dirty の有無）:
- 入力: 第1段階 = フィクスチャの種類とファイル数・一覧 sha256 /
  第2段階 = スコープの種類名、N=, K=, M=, 一覧 sha256=
- 索引 readiness の証拠:
- 指標: nDCG@5=, 1位正解率=, 候補内正解率=, 候補ゼロ率=, 打ち切り件数=
- 採用/不採用と理由:
```

## 10. まだ測っていないこと

この手順は計測器までで、**実行していない**。したがって:

- 3 係数の値は #19 のフィクスチャ計測のまま（`0.015` / `0.18` / `0.10`）。
- 合成フィクスチャでの nDCG@5 と、実索引での nDCG@5・分布・候補ゼロ率は
  すべて未計測。
- 実測に必要なもの: 索引済みのボリューム上のプライベートなディレクトリ
  （第 1 段階）、実索引を持つ macOS と所有者のラベル付け（第 2 段階）。

### 10.1 実施場所の確認（2026-12-02）

第 1 段階に必要なのは、`mdfind` がフィクスチャの 16 ファイルを返す索引である。
確認した結果:

- ホストは `mdutil` が「索引有効」と報告するが、`mdfind` はホームで 0 件、
  `/Applications` で 1 件しか返さない（実質空の索引）。したがってホストは
  第 1 段階の実施場所にならない（`20261201a` §3.6）。
- guest ホームの索引は 769,518 件のうち 769,498 件がベンチマーク workspace 配下
  で、実ホームは 20 件（`20261128-trec-pilot-condition-a-results.md` 14.9）。
  数千件規模の実ホームの代用にはならない。
- 索引が実際に引ける唯一の場所は `spotlight-test` guest の Discovery ボリューム
  である。そこに**新しい private ディレクトリ**を作れば第 1 段階は実行できる。
  フィクスチャは 16 ファイル・数 KB なので容量影響は無視できる。既存の TREC
  データを上書きしないこと、guest を直列で使うこと、3 GiB ヘッドルームを守る
  ことはベンチマーク実行と同じく適用する。

この確認で分かったのは実施場所だけである。**nDCG@5 などの数値は依然ゼロ件で、
任意の閾値で表を埋めない。** 第 2 段階は owner のラベル付けが前提のままで、
それは自動化できない。
