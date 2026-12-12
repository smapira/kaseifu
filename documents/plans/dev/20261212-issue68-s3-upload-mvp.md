# `kaseifu upload`: S3 へ送る最小の 1 経路（#68）

Last updated: 2026-12-12. Status: **実装済み**。決定は issue #68 の「決定
（2026-12-12、owner）」をそのまま採り、ここには実装で決めたことと、依存追加の
実測だけを足す。

## 0. 何を作ったのか

`kaseifu upload <PATH>... --to s3://<bucket>[/<prefix>]`。通常ファイルとフォルダ
を Amazon S3 へコピーし、ローカルの元はその場所に残す。既定はドライランで、
`--execute` のときだけ 1 バイトでも送る。機械の外へファイルの中身が出るのは、こ
のコマンドの `--execute` が初めてである。

## 1. owner の決定（再検討しない）

| 決定 | 採った形 |
|---|---|
| 署名 | `aws-sdk-s3` + `aws-config`。自前 SigV4 も `hmac` も足さない。理由は owner の「車輪の再発明は不要」。 |
| 上書きの既定 | 条件付き PUT（`If-None-Match: *`）。既にある object はその 1 件が失敗し、`--overwrite` のときだけ置き換える。 |
| 作業単位 | 通常ファイル **と** フォルダ。フォルダは再帰し、キーは `<prefix>/<渡したパスからの相対パス>`。フォルダ名は保つ（`upload ~/Pictures/2024 --to s3://bkt/backup` → `backup/2024/a.png`、`backup/2024/sub/b.png`）。シンボリックリンクは辿らず `skipped`、空フォルダは `empty`、走査はソートして決定的、同一実行内のキー重複は転送前に検出して 0 件で中断。 |
| `--execute` の確認 | 確認プロンプトなし。ドライランが確認の代わり（`move --execute` と同じ）。 |

## 2. 依存追加の実測

測り方は 3 回とも同じで、**`cargo clean` してから `cargo build --release --bin
kaseifu` を 1 回**、`date +%s` の差を wall time、`stat -f %z
target/release/kaseifu` をバイナリサイズとした。同じ機械（macOS arm64、rustc
1.99.1 / cargo 1.99.1、`[profile.release]` は未設定＝既定のまま、LTO も strip も
なし）。

| 段階 | 何を測ったか | wall time | バイナリ |
|---|---|---|---|
| before | HEAD `e78b6be` のまま（`target/` は空） | **93 秒**（cargo 表示 1m32s） | **10,660,192 バイト**（10.2 MiB） |
| 途中 | `Cargo.toml` に 2 クレートを足しただけ（自前コードなし） | 140 秒（2m22s） | 10,641,744 バイト |
| after | 本実装込み。SDK が実際にリンクされた最終形 | **141 秒 / 188 秒**（同じ機械で 2 回。cargo 表示 2m20s / 3m08s） | **26,228,992 バイト**（25.0 MiB。188 秒の回は 26,249,056） |

- 同じ内容の clean build でも 141〜188 秒ぶれる（テストやゲートを走らせた直後の
  回が遅い）。だから幅で書き、比は幅の両端で示す。
- 途中の段階でバイナリが増えないのは、未使用の SDK をリンカが丸ごと落とすため。
  したがって費用として意味があるのは before と after の比較で、**+48〜95 秒
  （1.5〜2.0 倍）、+15,568,800 バイト（約 2.46 倍）**。
- `Cargo.lock` のパッケージ数は 246 → 334（+88）。
- 採用フィーチャは両方 **既定のまま**（`aws-sdk-s3`: `default-https-client`、
  `http-1x`、`rt-tokio`、`sigv4a`。`aws-config`: `credentials-process`、`sso`、
  `default-https-client`、`rt-tokio`）。issue は「HTTPS クライアントを既存
  `reqwest` と同じ native-tls 系に揃える」としていたが、
  `aws-smithy-http-client` は native-tls を提供せず、選択肢は rustls 系
  （`default-client` = rustls + aws-lc）か `s3n-tls` だけである。揃えられないので
  **既定の rustls 系をそのまま**採り、ここに記録する。フィーチャを削って差を詰め
  る測定はしていない（`sigv4a` を落とす案は未測定なので採らない）。
- 追加クレートは `tokio`（既存・`full`）、`serde_json`（既存）と衝突しない。

## 3. 実装の形

```
src/upload/mod.rs            宛先 URL の解析、エラー型、CREDENTIALS_HINT / REGION_HINT
src/upload/plan.rs           走査・キー・サイズ・content-type・重複検出（ネットワークなし）
src/upload/s3.rs             クライアント生成、既定チェーンの資格情報、条件付き PUT、失敗の文言
src/presentation/renderers/upload.rs  テキスト行と JSON 文書
src/main.rs                  Upload サブコマンド、handle_upload、--format 一覧の一文
```

- 計画（`plan.rs`）はネットワークも資格情報も触らない。だからドライランは計画そ
  のものであり、クライアントを作る経路がない。
- 転送（`s3.rs`）は 1 ファイル 1 PUT。`ByteStream::from_path` でストリームし、実
  バイトをメモリに載せない。`--overwrite` のときだけ `If-None-Match` を付けない。
- 資格情報は `aws_config::defaults(BehaviorVersion::latest())` の既定チェーン。
  転送前に 1 回だけ `provide_credentials()` を呼び、見つからなければ 1 行の案内を
  添えて終わる（ファイルごとに同じ失敗を並べない）。鍵はフラグで受けない・表示し
  ない・ファイルに書かない。
- 領域は kaseifu が読める範囲（`--region` → `AWS_REGION` → `AWS_DEFAULT_REGION`）
  だけを自分で決め、それ以外は `aws_config` に決めさせる。当初は `~/.aws/config`
  の最初の `region` 行を読んで SDK に渡していたが、`AWS_PROFILE` を無視して別
  プロファイルの領域を渡し得る（その場合 S3 は 301 PermanentRedirect を返す）。
  自前の INI 解釈は SDK の規則の再発明でもあるので削除し、転送時に SDK が解
  決した領域をレポートに出す（ドライランは旗か環境変数があるときだけ表示）。
  領域が無ければ転送前にエラー。
- `--endpoint-url` のときだけ `force_path_style(true)`（ローカルの代役と S3 互換
  サービスはホスト名にバケットを置けない）。実 AWS は既定の virtual-host 形式の
  まま。
- 失敗は 1 件ずつ。412 は「既にある。`--overwrite` で置き換える」、400/501 は
  「この endpoint は条件付き PUT を受け付けない。`--overwrite` で無条件に送る」と
  案内を添える。`NoSuchBucket` はそのまま見せ、バケットの作り方は案内しない。
- 5 GiB 超は**計画の時点で** `failed`（転送しない）。ドライランでも同じ表示で、
  終了コードは 1。理由に上限と「multipart 未対応」を書く。
- ジャーナルには 1 行も書かない。`undo` は遠隔の object を消さない。この事実は
  help、`documents/reference/cli/upload.md`、`SKILL.md` に書いた。
- 出力は 1 ファイル 1 行 + 結果行。JSON の item キーは `path`、`bucket`、`key`、
  `bytes`、`content_type`、`etag`、`status`、`error` の 8 つで、常に全部出す
  （値が無いところは `null`）。
- `exit` は item に `failed` が 1 つでもあれば 1、それ以外は 0。計画段階の拒否
  （重複キー、存在しないパス、`s3` 以外の scheme）と、走り出せない理由（領域・資
  格情報）も 1。`--execute` と `--dry-run` の同時指定は 2。

### 3.1 issue の文面と 1 か所だけ読み替えたところ

規則 8 はドライランで「推定 content-type」を出すことを求め、規則 9 のファイル行
は `upload: <path> -> s3://<bucket>/<key> (<bytes> bytes)` と例を示している。両
立させるため、行は

```
upload: <path> -> s3://<bucket>/<key> (<bytes> bytes, <content_type>)
```

とし、括弧の中に content-type を足した。バイト数の直後まで元の形を保ち、機械可読
の値は JSON の `content_type` が持つ。`--execute` で送れた行だけ ` etag: <value>`
を後ろに足す（受け入れの「出力に etag が載る」を満たすため）。

## 4. 受け入れ（BDD）との対応

| issue のシナリオ | 実装 | テスト |
|---|---|---|
| 通常ファイル + `--to s3://bkt/pre` でドライラン → バケット・キー・バイト数を表示、`AWS_*` 未設定でも成功、HTTP リクエスト 0 | `plan.rs` + renderer。クライアントを作らない | `the_dry_run_states_the_plan_and_sends_nothing`（資格情報もエンドポイントも渡さず、記録された request が 0 件） |
| `--execute` + モック 200 → PUT は `/bkt/pre/a.png`、`Authorization` は SigV4、本文はファイルと同一バイト、出力に `etag` | `s3.rs::put_one` | `execute_sends_the_file_with_a_conditional_put`（`if-none-match: *`、`content-type`、`AWS4-HMAC-SHA256`、復号した本文一致、`etag: deadbeef`） |
| 既存 object で 412 → その 1 件が `failed`、他は続行、exit 1。`--overwrite` で 200 | 条件付き PUT | `an_existing_object_fails_alone_and_the_others_still_go`、`overwrite_replaces_an_existing_object`（上書き時は `if-none-match` を送らない） |
| 同じ実行に同名 2 つ → 計画段階でエラー、転送 0 件 | `reject_duplicate_keys` | `two_paths_on_one_key_stop_the_run_before_any_transfer` |
| フォルダ内の 1 つが 5 GiB 超 → その 1 件だけ `failed`、他は送る、exit 1 | `MAX_SINGLE_PUT` を計画で判定 | `a_file_over_the_single_put_limit_fails_and_the_rest_is_sent`（sparse file で 5 GiB+1 を用意） |
| 資格情報がどこにも無い → 見つけられない旨 + 設定方法 1 行、秘密は出さない（JSON では `error`） | `UploadError::Credentials` + `CREDENTIALS_HINT` | `no_credentials_is_one_error_with_one_line_of_guidance` |
| `~/Pictures/2024`（`a.png`、`sub/b.png`、`link.png` はリンク）で `--execute` → キーは `backup/2024/a.png` と `backup/2024/sub/b.png`、`link.png` は `skipped`、exit 0 | `plan_folder` | `a_symlink_is_skipped_and_an_empty_folder_is_empty` + `a_folder_keeps_its_own_name_in_the_key`（unit） |
| 空フォルダ → 0 件で `empty`、失敗にしない | `plan_folder` の `Empty` | 同上 |
| 同じフォルダを 2 回 → 計画段階でエラー、0 件 | `reject_duplicate_keys` | `the_same_folder_twice_is_a_duplicate_key`（unit）、`two_paths_on_one_key_stop_the_run_before_any_transfer` |
| `--to gs://bkt` → 未実装 scheme としてエラー | `parse_destination` | `a_scheme_that_is_not_s3_is_not_implemented`、`another_scheme_is_not_implemented`（unit） |
| 退行しない: help は ASCII のみ・禁止語なし、`--format json` の一覧に `upload`、completion は自動、既存テストが通る | `src/main.rs` | `tests/v070_zero_config_p1_help_test.rs`（一覧の一文を更新）、`tests/completion_test.rs`、`the_help_states_the_rules_of_the_command` |
| ジャーナルに書かない / `undo` は遠隔を消さない | `handle_upload` は `OperationHistory` を開かない | `an_upload_leaves_the_journal_and_undo_alone` |

受け入れの外側で足したテスト: `no_region_is_named_before_anything_is_sent`、
`execute_and_dry_run_are_mutually_exclusive`、`the_walk_is_sorted_so_the_plan_is_deterministic`、
`the_content_type_comes_from_the_extension`、`a_missing_path_is_named`、
`failure_message` 系（412 / 400 / 501 の案内）、`--region` の明示値が環境より勝つこと。

## 5. 実バケットのスモーク（手順だけ。CI では走らせない）

資格情報が要るので、手順として残し、実行は owner が行う。**この計画の時点で未測
定**（1 ファイルあたりのバイト数と秒数は下の手順で記録する）。

```bash
# 1. 送る中身を用意する（小さな木 + 1 MiB のファイル）
mkdir -p ~/tmp/kaseifu-smoke/2024 && printf 'x' > ~/tmp/kaseifu-smoke/2024/a.txt
dd if=/dev/urandom of=~/tmp/kaseifu-smoke/big.bin bs=1m count=1

# 2. 資格情報は既定チェーンに任せる（環境変数か AWS_PROFILE）
export AWS_PROFILE=<profile> AWS_REGION=<region>

# 3. ドライラン（何も送らない・鍵を読まない）
time kaseifu upload ~/tmp/kaseifu-smoke --to s3://<bucket>/smoke

# 4. 実行（1 ファイルあたりのバイト数と秒数を記録する）
time kaseifu upload ~/tmp/kaseifu-smoke --to s3://<bucket>/smoke --execute

# 5. 2 回目は 412 で 1 件ずつ失敗すること、--overwrite で通ることを確かめる
kaseifu upload ~/tmp/kaseifu-smoke --to s3://<bucket>/smoke --execute
kaseifu upload ~/tmp/kaseifu-smoke --to s3://<bucket>/smoke --execute --overwrite

# 6. 後始末は手で行う（undo は遠隔を消さない）
aws s3 rm --recursive s3://<bucket>/smoke
```

実測したら、この節に日時・バケットの領域・ファイル数・バイト数・秒数を追記する。

## 6. 今回扱わないこと

S3 以外のプロバイダー（`--to` の `gs://` などは「未実装」で止まる）、格納規則
（日付・ハッシュ・内容）、マルチパート、中断した転送の再開、ローカルの削除・移
動、`undo` の遠隔対応、`watch` との連携、バケットの作成、タグ・ストレージクラ
ス・`--content-type` の上書き、Keychain への保存（`kaseifu auth` の拡張）、空
フォルダを S3 上に表すこと。`config` のキーは増やしていない（`SUPPORTED_KEYS`
不変、`[storage]` も `[upload]` も作っていない）。

## 7. 検証

- `cargo fmt --all -- --check`、`cargo clippy --all-targets --all-features -- -D
  warnings`、`cargo test --all-targets --all-features`、`bash
  scripts/quality_check.sh`。結果は issue ではなく owner への報告に書く（複雑度
  ゲートの最大 CC を含む）。
- モックは `tests/phase4_mock_jev_contract_test.rs` と同じ形（ローカル TCP +
  ダミー資格情報 + `--endpoint-url`）。SDK は平文 HTTP の payload を chunk ごと
  に署名する（`aws-chunked` + CRC32 trailer）ので、テスト側で復号してからファイ
  ルのバイト列と比べる。実資格情報は一切使わない。
- doc の更新: `README.md`、`documents/reference/cli.md`、
  `documents/reference/cli/upload.md`（新規）、`documents/guides/usage.md`、
  `documents/reference/development.md`、`documents/reference/safety.md`、
  `src/skill/kaseifu/SKILL.md`（＋ `.github/skills/kaseifu/SKILL.md` を
  `kaseifu skill install --to . --write --force` で再配置）、`CHANGELOG.md`。
  `documents/reference/README.md` はコマンド単位のページを列挙していない索引な
  ので、追記はしていない（`cli.md` が 1 コマンド 1 ページの索引を持つ）。
