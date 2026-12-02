# TREC Robust04 検証手順とコマンド

- 更新: 2026-11-28（実行環境を guest 限定に訂正）
- データ workspace: `$HOME/Documents/kaseifu-benchmark`（既存 Phase 1 corpus）
- 新規実験 root: `$HOME/Documents/kaseifu-benchmark/pilot-YYYYMMDD-N`（毎回新しい root を使う。既存 condition を上書きしない）
- 研究設計: `documents/plans/user/20261125.md`
- ingest/scatter 実装計画: `documents/plans/dev/20261126-trec-ingest-and-filename-strategy.md`
- G4/G6 評価計画: `documents/plans/dev/20261127-trec-g4-g6-evaluation.md`
- この文書は**実験手順と安全境界**を記録する。コーパス、派生文書、qrels-derived manifest、per-document run output は Git / GitHub に置かない。

## 0. 実行環境（2026-11-28 訂正: guest のみ）

**公式の TREC ベンチマーク実行は、既存の `spotlight-test` Tart guest の中だけで行う。**

- guest は 6 システム（Random / BM25 / TF-IDF / Spotlight / Kaseifu Discovery / Jev）、A〜D の 4 条件、
  コーパス規模のサブセットとその索引・実行の**すべて**を担う。host に逃がす代替はしない。
- host では**ベンチマークを実行しない**。host での Spotlight クエリ、host へのデータ配置（scatter / ingest copy）、
  host を比較環境として使うことも行わない。
- この文書の `$HOME` 前提のコマンドとパスは、**host で過去に取った履歴的な診断**の記録である。
  host の数値は参考としてのみ残し、**受け入れセルの根拠にしない**。host と guest の結果を混ぜて
  1 つの比較として提示しない。
- guest 側の実パス（workspace / scatter / 索引 / run root）は、測定を開始するときに記録する。
  この文書では確定しない（未確認のパスを書かない）。
- VM の容量・ディスク・索引・データの変更は**別途 owner の承認**が要る。この文書の手順で変更しない。

**現時点のブロッカー**: guest の空き容量は測定値で約 10.73 GiB。B〜D の 3 条件分（scatter + 索引）を
見積もると足りず、ヘッドルームも確保できない。解除には (1) 既存条件 A の実使用量の実測、
(2) 3 条件分 + ヘッドルームが入る空きの確保（owner 承認）、(3) guest 内の readiness ゲート通過が必要。
容量の見通しが立つまで A〜D の比較は開始しない。

> 2026-12-02 追記: 上のブロッカー記述は 2026-11-28 時点の記録である。以後の経過は集約レポート
> `20261128-trec-pilot-condition-a-results.md` を正とする。同レポート §3.1 は、B〜D を可能にした
> guest ボリューム拡張が #46 の認可の範囲外であり、認可の有無は未確定（owner の確認待ち）である
> ことを記録している。§9 は未測定のセルと比較を blocked として、失敗したゲートと不足している
> 前提を並べている。

---

## 1. 実行前の前提

1. NIST の研究利用許諾が対象 collection / 処理方法に適用されることを確認する。ファイル名/docno を含む外部 API 送信は、文書のローカル利用とは別に条件を確認し、pilot 前に payload / token / 費用の承認を取る。
2. 作業領域は repo 外の `$HOME/Documents/kaseifu-benchmark`。容量目安は corpus、ingest copy、4 scatter 条件で約12 GB + Spotlight index。raw archives は読み取り専用。
3. `cond-A`〜`cond-D` は各々独立した workspace root。`workspace/scattered` には条件ごとの scatter copy が作られる。既存の scatter を上書きせず、再実験には別名 workspace を使う。
4. **破壊的な cleanup は行わない。** `kaseifu-bench cleanup --execute --yes` は owner が個別に指示した場合のみ。

変数（**以下は host で過去に実行したときの履歴的な診断用**。公式測定は guest 内で、guest 側の
workspace パスを使って同じ手順を実行する。host で再実行しない）:

```bash
REPO="$HOME/OS/home/Codes/github.com/smapira/kaseifu/.delta/worktrees/heapgyywv6hq/kaseifu"
CANONICAL="$HOME/OS/home/Codes/github.com/smapira/kaseifu"
W="$HOME/Documents/kaseifu-benchmark"
RUN="$W/pilot-20261127-2"   # 既存なら別の番号を使う
B="$REPO/target/debug/kaseifu-bench"
D4="$HOME/Downloads/TREC-Disk-4.nocr.tar.gz"
D5="$HOME/Downloads/TREC-Disk-5.tar.gz"
```

## 2. 事前確認（host の記録。公式測定では guest 内で同じ確認を行う）

### 2.1 Version / workspace / capacity

```bash
"$B" --version
"$B" --help
kaseifu-bench validate --workspace "$W" --format json
df -h "$HOME/Documents" "$HOME/Downloads"
```

`validate` は公開 qrels と corpus の有無・件数を出す。qrels 期待値: 6,543,541 bytes、SHA-256 `f8f2c972d3c710d85daa7ead02daf4ffe2bbe3647c9f3904500182f43ddbf4c3`。値が異なる場合は先へ進まず原因を調べる。

### 2.2 Archive identity（読み取りのみ）

```bash
shasum -a 256 "$D4" "$D5"
```

期待値:

```text
D4 88e6dbc87c820de232644d77f506fa0b036691a1caf57e1a5de4516606a88b40
D5 d1ad2f3234346fd213e1f45f3b18c71b17abb1ca61be0ca1db10150fb8600161
```

ハッシュが合わない場合は ingest を停止する。アーカイブを repo へコピーしない。

### 2.3 Jev credentials（API call なし）

dotenv 解決は作業ディレクトリ依存。本家 checkout の `.env` を worktree にコピーせず、本家 checkout を cwd にして認証状態だけを表示する。`auth status` は秘密値を出さない。

```bash
cd "$CANONICAL"
KASEIFU_KEY_SOURCE=env "$HOME/.cargo/bin/kaseifu" auth status
```

`.env` が無い / `API Key: Not configured` なら Jev を呼ばず、Random/BM25/TF-IDF/Spotlight/kaseifu のうち API 不要な対象だけ続ける。**この確認コマンドは Jev API request を送らない。**

## 3. Phase 1: shard inventory と文書分割（host の記録。guest へは既存データを移さない）

### 3.1 Dry-run（書き込みなし）

新規・空の output root を指定する。dry-run では `--manifest` を指定しない（コマンドが拒否する）。

```bash
umask 077
python3 "$REPO/tools/trec/ingest_trec_shards.py" \
  --archive "$D4" --archive "$D5" \
  --output "$W/corpus" \
  --dry-run \
  --expect-count FT=210158 \
  --expect-count FR94=55630 \
  --expect-count FBIS=130471 \
  --expect-count LATIMES=131896
```

成功条件: 4 collections 合計 528,155 文書、member ごとの byte accounting invariant が成立、qrels positive DOCNO の coverage が 15,940/15,940。件数・構文・許可外 member 等に差異が出たら停止し、期待数を緩めて通さない。

### 3.2 Ingest（NIST 許諾確認後のみ）

Dry-run の全条件が通り、workspace の出力先が空であることを確認した後にだけ実行する。

```bash
umask 077
python3 "$REPO/tools/trec/ingest_trec_shards.py" \
  --archive "$D4" --archive "$D5" \
  --output "$W/corpus" \
  --acknowledge-licensed-data \
  --expect-count FT=210158 \
  --expect-count FR94=55630 \
  --expect-count FBIS=130471 \
  --expect-count LATIMES=131896
```

Default manifest は `$W/manifests/corpus-ingest-manifest.json`（corpus 外）。出力 corpus は 0700、各文書と manifest は 0600。ツールは source archive を変更しない。失敗時は staging と今回作成した manifest だけを rollback する。

### 3.3 Post-ingest integrity

```bash
shasum -a 256 "$D4" "$D5"       # pre-ingest と同じ値
find "$W/corpus" -type f -name '*.txt' -print | wc -l  # 528155
"$B" validate --workspace "$W" --format json
stat -f '%Lp %N' "$W/corpus" "$W/manifests/corpus-ingest-manifest.json"
find "$W/corpus" -type f -exec stat -f '%Lp' {} \; | sort | uniq -c
```

Ingest manifest と `phase1-final-qrels-coverage.json` は private local artifacts。標本 `DOCNO` は検証時に見てもよいが、公開レポートには列挙しない。

## 4. Fixed D2D manifest と A-D conditions

共通 qrels-derived manifest は一度だけ作る。すでに存在する `$W/manifests/d2d-seed42-100.json` は使い、存在しない場合だけ次を実行する（既存 manifest を上書きしない）:

```bash
"$B" prepare --workspace "$W" --seed 42 --max-inputs 100
```

`RUN` はまだ存在しない新しい実験 root として作る。既に存在する場合は別名を指定し、上書きしない。各 condition に同じ公開 qrels と frozen D2D manifest をコピーする（candidate IDs を含むため、private local data 扱い）:

```bash
test ! -e "$RUN" || { echo "RUN already exists; choose a new name"; exit 1; }
umask 077
mkdir -m 700 "$RUN"
for C in A B C D; do
  mkdir -m 700 "$RUN/cond-$C"
  mkdir -m 700 "$RUN/cond-$C/datasets"
  mkdir -m 700 "$RUN/cond-$C/datasets/robust04" "$RUN/cond-$C/manifests"
  cp "$W/datasets/robust04/qrels.robust2004.txt" "$RUN/cond-$C/datasets/robust04/"
  cp "$W/manifests/d2d-seed42-100.json" "$RUN/cond-$C/manifests/"
done
```

Condition matrix（A/B は docno filename、C/D は opaque filename。全て `.txt`）:

```bash
"$B" --workspace "$RUN/cond-A" scatter --source "$W/corpus" --strategy flat --seed 42 --filename docno
"$B" --workspace "$RUN/cond-B" scatter --source "$W/corpus" --strategy uniform --seed 42 --directories 100 --filename docno
"$B" --workspace "$RUN/cond-C" scatter --source "$W/corpus" --strategy flat --seed 42 --filename opaque
"$B" --workspace "$RUN/cond-D" scatter --source "$W/corpus" --strategy uniform --seed 42 --directories 100 --filename opaque
```

scatter writes under each `$RUN/cond-*/workspace/scattered` and a private scattering manifest. Existing roots are never overwritten; use a fresh `RUN` root for a rerun, not `cleanup` without owner approval.

## 5. Verification and evaluation sequence

Per condition:

```bash
"$B" --workspace "$RUN/cond-A" verify-scatter
"$B" --workspace "$RUN/cond-A" check-index --samples 5 --timeout-ms 30000
```

`check-index` must report `ready: true` before running `spotlight`, `kaseifu` or `jev`. These systems need Spotlight candidates; Random/BM25/TF-IDF are body-only and do not require the index gate.

Body-only pilot (100 inputs, seed 42):

```bash
for C in A B C D; do
  for S in random bm25 tfidf; do
    mkdir -m 700 -p "$RUN/cond-$C/reports"
    /usr/bin/time -l "$B" --workspace "$RUN/cond-$C" \
      run --system "$S" --seed 42 --candidate-k 100 --format text \
      > "$RUN/cond-$C/reports/$S-summary.txt" \
      2> "$RUN/cond-$C/reports/$S-resource.txt"
  done
done
```

Spotlight systems after the gate:

```bash
"$B" --workspace "$RUN/cond-A" run --system spotlight --seed 42 --candidate-k 100
"$B" --workspace "$RUN/cond-A" run --system kaseifu --seed 42 --candidate-k 100
```

Jev file-choice reranking is implemented behind `run --system jev`; it requires a real Spotlight candidate sidecar. First do the no-network payload preflight after Spotlight is ready:

```bash
cd "$CANONICAL"   # dotenv is resolved from the current working directory
KASEIFU_KEY_SOURCE=env "$B" --workspace "$RUN/cond-A" run \
  --system jev \
  --jev-candidates "$RUN/cond-A/runs/candidates-spotlight-<tag>.json" \
  --jev-dry-run
```

Add `--jev-include-body` to send the target document's `<TEXT>` body as well (owner-approved); without it the request is metadata-only. Only the target body is added (invalid UTF-8 bytes become U+FFFD): candidate bodies, full paths, qrels and topic text are never sent. The flag must be the same for the dry-run and the live run; the live run refuses a mismatch.

This writes a new private `runs/jev-payloads-<tag>[-N]/` directory each time (dir `0700`, files `0600`; with `--jev-include-body` they contain corpus text, so keep them out of Git) and makes **no API call**. The text output prints the `preflight:` path of its `payloads-manifest.json`; that file records the model, payload mode, D2D manifest hash, sidecar hash, and every payload's size/sha256. `--format json` prints only one aggregate JSON object (no source doc ids, paths, or body text). There is no request/token/spend cap: the run prints the request count, payload bytes, token upper bound and projected cost, and the live run adds the API-reported tokens and reported cost.

A plan with no eligible input (no candidate set for any manifest input, or no manifest input with a corpus file) is refused before that directory is created: the command prints `FAIL jev: nothing to evaluate: ...` with the counts, exits non-zero, and writes no preflight. A manifest input without a candidate set is never an evaluated row either: the live run skips it, sends nothing for it and reports it as a skipped input, while the eligible inputs still run.

Once the Spotlight gate is ready and the dry-run numbers are reviewed, the live pilot reuses that reviewed plan instead of rebuilding it:
```bash
cd "$CANONICAL"
KASEIFU_KEY_SOURCE=env "$B" --workspace "$RUN/cond-A" run \
  --system jev \
  --jev-candidates "$RUN/cond-A/runs/candidates-spotlight-<tag>.json" \
  --jev-preflight "$RUN/cond-A/runs/jev-payloads-<tag>/payloads-manifest.json" \
  --jev-live
```

The live run refuses unless the model, payload mode, D2D manifest, candidate sidecar, request set and every payload hash match, then sends exactly the reviewed bytes. Keep it serial, allow exactly one attempt per eligible input with no retries, and stop on the first authentication/API/server error, on an invalid-response or configuration error, or after 3 consecutive transport failures. A stop still saves what completed: the run JSON, CSV and candidate sidecar are written at the usual paths for the completed rows only, with `diagnostics.jev_live.stop_reason` recording why (issue #30), so record that partial usage before rerunning instead of sending the same inputs twice. No Jev request has been made yet. Details: `documents/plans/dev/20261127-jev-pilot-preflight.md`.

## 6. Spotlight troubleshooting (owner operation only)

The benchmark corpus is on the APFS Data volume: `df` maps `$HOME/Documents/...` to `/System/Volumes/Data` (`/dev/disk3s1`), while `/` is the separate system volume (`/dev/disk3s3s1`). The owner's earlier `sudo mdutil -E /` targeted `/`; it did not explicitly target the volume containing the corpus. To rebuild the corpus volume's index, the owner must run this in macOS Terminal; the agent does not run `sudo`:

```bash
sudo mdutil -E /System/Volumes/Data
mdutil -s /System/Volumes/Data
```

`Indexing enabled` means indexing is enabled, **not that indexing is complete**. After the Data-volume import has caught up, rerun the condition's `check-index`; do not repeat the rebuild while waiting. Also, the gate's earlier broad body query was capped to the first 20 `mdfind` results, causing false negatives for common tokens. It now constrains each body token query by the sample filename; the gate passed 5/5 once, then a subsequent check saw no indexed entries in the corpus. Latest observed state (2026-11-27 14:56Z): `mdfind` found 0/5 corpus names and 0/5 body probes, while system application queries still returned results. `mdls` returned no indexed FSName/content-type/text attributes for the sample files; `mdimport -t -d1` recognized them as `public.plain-text` using RichText importer. No `.metadata_never_index` or `.noindex` marker was found in the path ancestors.

## 7. Results, privacy and publication

- Compare aggregate Hit@1 / Recall@K / Coverage / no-result / latency / candidate counts / index build time and peak RSS only.
- Per-document candidate sidecars, qrels-derived manifests, docno lists, archive members, document bodies and all `.env` content stay outside Git.
- Jev calls remain zero until the Spotlight gate passes and a real Spotlight top-20 sidecar exists. The owner approved the payload (metadata-only by default, target body with `--jev-include-body`) and withdrew the request/token/spend caps; use `auth status` to confirm configuration but never log the credential.
- GitHub publication is a feature branch/PR with code, methods/limitations and aggregate-only report. Do not push to `main`, merge, tag/release, update Homebrew or attach corpus/data without separate authorization.

## 8. Current results (local, not published)

> 2026-12-02 追記: この節は 2026-11-28 時点の記録である。以後の測定（条件 B〜D、Jev の live 2 回、
> 同一候補比較、`--discovery-terms body`）はここに反映していない。現在の集約値は
> `20261128-trec-pilot-condition-a-results.md`、Discovery の反復は
> `20261128d-discovery-iteration-experiment.md` を正とする。未測定・未確定の項目は
> 集約レポート §9（blocked）と §3.1（来歴未確定）にある。

- Phase 1: 528,155 docs; qrels positive coverage 15,940/15,940; archive SHA unchanged; corpus 0700 and files/manifest 0600.
- Condition A–D scatters verified. Body-only pilot: Random, TF-IDF and BM25 complete on A–D; all use 100 inputs / seed 42 / K=100.
- Aggregate results (same qrels-derived 100-input manifest): Random Hit@1 0.00; BM25 Hit@1 0.44, Recall@5/10/100 0.65/0.72/0.93; TF-IDF Hit@1 0.40, Recall@5/10/100 0.60/0.68/0.84. These are pilot results, not a claim of full-population performance.
- Invariance: Random, TF-IDF and BM25 per-document candidate sidecars are byte-identical across A–D. This confirms these body-only/no-content baselines did not change their choices due only to filenames or directory placement.
- BM25-D local measurement: 1,827.57 s wall, max RSS 1,145,438,208 B, peak memory footprint 3,212,814,336 B. Its private run JSON/CSV/candidate sidecar remain under `$HOME/Documents/kaseifu-benchmark/cond-D/runs/`; do not copy these per-document artifacts into Git.
- Spotlight: the check-index false negatives from truncating broad content-query results are fixed in `src/benchmark/gate.rs`; the direct probe was constrained to filename + body token. However, the Data-volume index is currently absent for the corpus: latest `check-index` (2026-11-27 14:56Z) found names 0/5 and body 0/5. The body-only Spotlight pilot run at 14:53Z returned zero candidates for all 100 inputs while the index was unstable; treat that run and its private output files as invalid, not as evaluation results.
- Jev: no API call. The live path is implemented, and the owner approved both payload modes (metadata-only default, target body under `--jev-include-body`); the Spotlight gate and real candidate sidecar are still not ready. A live run also requires the matching `--jev-preflight` manifest and refuses on any model/mode/manifest/sidecar/payload mismatch. Do not run Jev until the Data-volume index is rebuilt and `check-index` passes. Canonical checkout `.env` is configured; Delta worktree has no `.env`.
- No body-only run is currently executing. Do not rerun BM25-D; its completed output and timing are already recorded under `cond-D/reports/` and `cond-D/runs/`.