# #59 相対パスで organize した移動を undo で戻せるようにする（BDD 計画・2026-12-05）

- 追跡 issue: **#59**「organize: undo cannot restore a file that was organized by a
  relative path」
- 対象リポジトリ: `smapira/kaseifu`（Rust、macOS 向け CLI）、基準 `main` = `fa06fbb`
- 制約: commit / merge / push はしない。作業ツリーに変更を残す。issue へのコメント
  投稿は可（計画・検証結果）。
- この文書は計画と決定の記録。実装はこの文書の決定を写したもので、食い違ったら
  実装ではなくこの文書を直す。

## 1. 現状の把握（コードで確認した事実）

| 確認 | 方法 | 結果 |
|---|---|---|
| ジャーナルへ書く経路 | `grep -rn record_pending` | `src/operations/mover.rs:139`（`organize` / `--select` / ルール）、`src/operations/relocate.rs:532`（`move` / `cluster`）、`src/rename/service.rs:1612`（`label`）、`src/operations/undo.rs:150`（`undo`）の 4 経路。すべて `src/storage/history.rs::record_pending_in_batch`（:193）を通る |
| 記録される値 | `history.rs:193-214` | `pending.source.to_string_lossy()` / `pending.destination.to_string_lossy()` を**そのまま** INSERT する。絶対化も正規化もしない |
| 相対パスがどこから来るか | `organize.rs:244` `build_rule_move_plan(file, ...)`、`plan.rs:106` `source: source.to_path_buf()`、`relocate.rs:285` 同様 | CLI が受け取った**生の綴り**が `plan.source` に入り、そのままジャーナルへ行く。`destination_path` は `repo_policy::evaluate`（`repo_policy/mod.rs:513`）が `normalize_path` で絶対化したディレクトリに `file_name()` を join するため絶対になる。これが実測された非対称の正体 |
| undo がなぜ空パスを出すか | `undo.rs:113-132` | `original_path = PathBuf::from(&entry.source_path)` = `"note.md"`、その `.parent()` は空パス。`is_dir()` が false → `DestinationNotADirectory("")` → 表示が `" is not a usable directory to restore into"`。issue の症状と一致 |
| 相対パスに親がある場合の危険 | `undo.rs:133` | `sub/note.md` のような行は、`undo` を実行した cwd に `sub/` があれば `exists()` 判定を通り、**cwd 基準で復元してしまう**（推測が当たれば成功、外れれば別の場所へ復元）。issue が観測したのは親なしの場合だけ |
| 既存の絶対化ヘルパ | `repo_policy/mod.rs:520` `absolute`、`cluster/mod.rs:89` `absolute`、`benchmark/mod.rs:176` `normalize_path` | 同じ意図の実装が既に 2 つある（`std::path::absolute` + fallback）。3 つ目を足すのではなく、ジャーナル層に 1 つ置いて共有する |
| 絶対化の副作用候補 | `relocate.rs:470-500` `create_missing_directories` | 同一バッチ内の mkdir 行の重複排除を `entry.destination_path`（ジャーナル文字列）と `directory.to_string_lossy()`（計画の文字列）の**文字列一致**で行っている。ジャーナル側だけ絶対化すると、相対 `--to` を使う `cluster` で一致しなくなり重複行が復活する（#50 の修正の後退）。同じヘルパで両辺を揃える |

## 2. 受け入れ条件（issue の写し）

1. 相対パスで `organize --execute` → `undo` で復元できる
2. ジャーナルの `source_path` が絶対パスで記録される（作業ディレクトリ非依存）
3. 相対パス・絶対パス・`~` 展開後のいずれでも同じ結果になる
4. 既存の相対パス行を含むジャーナルでの `undo` の挙動をテストで固定する
5. 回帰テスト追加（`tests/` の既存命名に合わせる）
6. `documents/reference/cli/organize.md` と `documents/demos/README.md` を実態に合わせる

## 3. 振る舞い（BDD シナリオ）

共通データ: サンドボックス `target/v140-relative-path-<pid>/home/demo` に
`.kaseifu.toml`（`match_glob = "*.md"` / `destination = "inbox/"`）、`note.md`、
`inbox/` を置く。`HOME` はサンドボックス配下（隔離ジャーナル）。`/tmp` と
`/var` は never-a-destination 規則で拒否されるため使わない（#59 の再現手順と同じ理由）。

### 正常系

| ID | 入力 | 期待する振る舞い |
|---|---|---|
| B1 | cwd=`demo`、`organize note.md --execute` | `Moved`。ジャーナルの `source_path` は `<demo>/note.md`（絶対）、`destination_path` は `<demo>/inbox/note.md`（絶対） |
| B2 | B1 のあと cwd=`demo` で `undo` | `restored: <demo>/note.md`。ファイルが `demo/` に戻り、`inbox/` は空 |
| B3 | B1 のあと cwd を**別ディレクトリ**に変えて `undo` | 同じく `restored:` で `<demo>/note.md` に戻る（作業ディレクトリ非依存） |
| B4 | 絶対パス `<demo>/note.md`、`$PWD/note.md`、`~` 展開後の 3 通り | 3 つの `source_path` が文字列として一致する |
| B5 | 相対 `organize note.md --to inbox --execute` | `source_path` / `destination_path` とも絶対。`undo` で戻る（`--to` 経路も同じ記録層を通る） |
| B6 | 相対 `move note.md --to inbox --execute`、その後 `undo` | `source_path` / `destination_path` とも絶対。`undo` で戻る（`move` は destination も相対になり得る） |
| B7 | 相対 `cluster <dir> --execute`（mkdir 行あり）→ `undo --batch` | mkdir 行が 1 レベル 1 行のまま（重複しない）。復元後に作成フォルダが消える |

### 異常系・後方互換（既存の相対パス行）

| ID | 入力 | 期待する振る舞い |
|---|---|---|
| B8 | ジャーナルに `source_path = "note.md"`（相対）の success 行を SQL で用意（修正前の行を模す）、`undo` | **拒否**。`undo failed:` の後ろに「相対パスで記録されている」「記録値 `note.md`」「ファイルはいま `<dest>` にある」「戻すには `kaseifu move <dest> --to <元のフォルダ> --execute`」が読み取れる文言。ファイルは動かず、新しいジャーナル行も増えない（`status = failed`、`restored[]` 空） |
| B9 | 同上で `source_path = "sub/note.md"`、cwd に `sub/` が存在 | B8 と同じ拒否（cwd で解決**しない**）。推測で別の場所へ戻さない |
| B10 | 相対行のあとに絶対行がある（相対行が最新でない） | 最新の絶対行は通常どおり戻る（相対行の拒否はその行に到達したときだけ） |

## 4. 設計上の判断

### D1. 絶対化する場所 = ジャーナルへ書く直前（`storage::history`）

**決定**: `record_pending_in_batch` で `source` / `destination` を絶対化して保存する。
ヘルパ `storage::history::journaled_path` を 1 つ置き、`relocate::create_missing_directories`
の重複排除も同じヘルパで揃える。

理由:

- 書き手は 4 経路（`mover` / `relocate` / `rename` / `undo`）あり、計画層で直すと
  `plan_relocate`・`plan_batch`・`plan_item`・`build_move_plan*`・`build_manual_move_plan`・
  `build_rule_move_plan`・`cluster` の destination 決定の**すべて**に同じ処理を足す
  ことになる。1 か所で直すほうが差分が小さく、抜けが出ない。
- 契約として自然: `journal_path()` は既に「作業ディレクトリに依存しない」ことを
  理由つきで固定しており（`history.rs:35-44`）、同じ不変条件を行にも適用する。
- `undo` 自身が書く行（`undo.rs:150`）も同じ経路で絶対になる。

却下した案: 「`plan` 層で `source` を絶対化する」— 経路が多く、今回の症状（`--to`
や `move` の相対 destination）を取りこぼす。「CLI 入口で `file` を絶対化する」—
`move` / `cluster` / `label` の destination 側が残る。

### D2. 既存の相対パス行 = 「理由つきで拒否」（cwd で解決しない）

**決定**: `source_path` または `destination_path` が相対の行に当たった undo は、その行
専用の理由で拒否する。ファイルは動かさず、行も書かない。

**両列を見る理由**（レビューで発見し、実測で確認した）: `undo` は `source_path` だけで
なく `destination_path` も**取得元**として使う。旧ビルドは `move <絶対パス> --to 相対`
や `organize --to 相対` で「source 絶対 / destination 相対」の行を作っており、source 側
だけをガードすると、その行に対して undo は**cwd にある無関係のファイルを拾って**記録
された source へ移動し、`restored:` と表示する（実測で再現）。ルールを片側だけに適用
するのは不十分なので、両列を拒否対象とする。

| 案 | 影響 | 判定 |
|---|---|---|
| A. 実行時 cwd で解決する | 成功する場合がある一方、`sub/note.md` は cwd に `sub/` があるだけで**別のフォルダへ復元**し得る。undo は「戻す」操作なので、誤った場所へ戻すと利用者は気づきにくく、二重に壊す。ジャーナルにも推測値が残る | 却下 |
| B. 理由つきで拒否する（採用） | 復元は利用者の明示操作（`kaseifu move`）1 回に増えるが、状態は壊れず、次に何をすればよいかが出力に書かれる。修正前の行は「どのディレクトリから実行したか」の情報を**持っていない**ので、正しい復元先は原理的に決められない | 採用 |
| C. 古い行を書き換える／移行する | ジャーナルは追記のみ・行は書き換えないという既存原則（`undo.rs:12-13`）に反する。移行しても正解は不明 | 却下 |

現状の挙動との差: 親なしの相対行（`note.md`）は今も失敗する（理由が空パスで
不明）。親ありの相対行（`sub/note.md`）は条件次第で**成功していた**が、その成功は
cwd 依存の推測だった。D2 でこの 2 つは同じ「理由つき拒否」に揃う（挙動の変更点
はここだけ）。

**残る制限（文書化して受け入れる）**: 拒否しても行は消えないので、その行が最新の
未 undo 移動である間は `kaseifu undo` は同じ拒否を返し続ける。案内する `kaseifu move`
でファイルは戻るが、その手動 move が最新の移動になるため、次の `kaseifu undo` はその
手動 move を取り消す。`undo` の意味（直近の移動を戻す）どおりの振る舞いなのでコー
ドは変えず、`documents/reference/cli/undo.md` に明記する。

## 5. タスク（実装順）

| # | タスク | 期待する振る舞い | 主なファイル |
|---|---|---|---|
| T1 | `journaled_path` を追加し、`record_pending_in_batch` が両列を絶対化 | B1・B5・B6 | `src/storage/history.rs` |
| T2 | `create_missing_directories` の重複排除を同じ綴りで比較 | B7（#50 の後退なし） | `src/operations/relocate.rs` |
| T3 | 相対 `source_path` 行の undo を専用の理由で拒否 | B8・B9・B10 | `src/operations/undo.rs` |
| T4 | 回帰テスト（CLI 経路 + ライブラリ経路） | B1–B10 | `tests/v140_relative_path_undo_test.rs` |
| T5 | ドキュメント更新 | 実態一致 | `documents/reference/cli/organize.md`、`documents/demos/README.md`、`documents/reference/cli/undo.md`、`CHANGELOG.md` (Unreleased) |

T2 の補足: `cluster` は `--to` の base を `cluster/mod.rs:89 absolute()` で絶対化するため、
現行の到達経路では T2 が無くても重複行は出ない（実測: `Archive` の mkdir 行は 1 行）。
T2 は「ジャーナル側だけ絶対、比較側は計画の綴り」という不整合を残さないための保険で、
今日の挙動は変えない。作業ディレクトリを変えるテストを書かない限り直接は観測でき
ないため、B7 は「新しい記録でも #50 の 1 レベル 1 行が保たれる」ことを固定する回帰
テストとして置く。

## 6. 検証

- `cargo fmt --all -- --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --test v140_relative_path_undo_test`
- 関連: `cargo test --test v111_repo_policy_test --test v120_move_command_test --test v122_cluster_test --test v104_batch_undo_scope_test --test phase5_execute_test --test v051_journal_pending_test`
- `cargo test --all-targets --all-features`
- 実機再現: issue #59 の再現手順をサンドボックス（`/Users/Shared` 配下ではなく
  `target/` 配下）で実行し、`undo` が `restored:` を返すことを確認

## 7. Plan Architect レビュー（セルフ、観点別）

| 観点 | 確認 | 結果 |
|---|---|---|
| 既存ユーティリティの再利用 | `std::path::absolute` は既に 2 か所で使われている（`repo_policy` / `cluster`）。新しい crate は足さない | OK |
| レイヤー分離 | ジャーナルは「作業ディレクトリ非依存」の持ち主で、書き手 4 経路を 1 か所で守れる。`plan` は「宛先の妥当性」、`mover` は「検証→記録→実行」のまま | OK |
| 重複実装 | ヘルパは 1 つ。呼び出しは 2 か所（記録・重複排除） | OK |
| 編集範囲 | `src/storage/history.rs`、`src/operations/{relocate,undo}.rs`、テスト 1 本、ドキュメント 4 件 | 妥当 |
| テスト計画 | CLI 実バイナリ経路（相対 cwd + 隔離 HOME）とライブラリ経路の両方。既存の `target/` サンドボックス慣例に合わせる | OK |
| 後退リスク | #50 の mkdir 重複排除（T2）、`phase5_execute_test` の絶対パス前提（値は変わらない） | T2 で対処 |
| セキュリティ | パスを新たに外部へ出さない。`undo` は推測しない（D2） | OK |

指摘（自分で出して反映した）:

- 🟡 初版では D1 だけを書いていたが、`relocate` の重複排除が文字列比較であることに
  気づき T2 を追加（#50 の後退を防ぐ）。
- 🟡 `undo --last N` は最初の拒否で止まる仕様なので、相対行が最新のときは後続の
  絶対行に進まない。これは既存仕様どおりで、B10 は「相対行が最新でない」場合に限る。

## 8. やらないこと

- 古い行の書き換え・移行・削除（D2）。
- `remember` / `doctor` の pending 表示の変更（相対行の `source_exists` は cwd
  基準のまま。既存挙動で、今回の症状に影響しない）。
- 出力の見た目（`Destination ./inbox/note.md` のような cwd 相対表示）の変更。
  表示は `relative_display` の仕様どおりで、記録値は絶対になる。
- `doctor` の pending 行の `source_exists` / `destination_exists` が、旧相対行では
  doctor の cwd 基準のままになる点（既存挙動。今回の症状に関係しない）。
- 絶対化ヘルパの一本化（`repo_policy::absolute` / `cluster::absolute` / 新しい
  `history::journaled_path` は同じ実装）。今回の差分を広げないため、フォローアップ
  候補として残す。

## 9. 実装・レビュー・QA の記録

### 実装

| ファイル | 変更 |
|---|---|
| `src/storage/history.rs` | `journaled_path` を追加。`record_pending_in_batch` が両列を絶対化。`record_directory_creation` も同じ綴りで親を記録（相対の最上位レベルで空文字になっていたのを解消）。`canonicalize` しない（シンボリックリンク維持、`..` は書いたまま）と明記 |
| `src/operations/relocate.rs` | mkdir 行の重複排除を `journaled_path` で比較（同じバッチで相対の level を共有したときに重複行を出さない） |
| `src/operations/undo.rs` | `UndoError::RecordedPathRelative { path, recorded, other }` + `RecordedPath` 列挙。`source` と `destination` の両方を拒否。文言は「ジャーナルが記録している値」を述べ、実在を断言せず、行が残ること・`kaseifu move` は次の undo で戻されることを伝える |
| `tests/v140_relative_path_undo_test.rs` | 12 テスト（下記） |
| ドキュメント | `organize.md`、`undo.md`、`demos/README.md`、`CHANGELOG.md` |

テスト一覧（`tests/v140_relative_path_undo_test.rs`。断りのないものは CLI 実バイナリ + 隔離 HOME）:

1. 相対 `organize --execute` の記録が絶対で、`undo` が戻す（B1・B2）
2. 別ディレクトリからの `undo` でも戻る（B3）
3. 相対 / 絶対 / `~` 展開後の 3 綴りが同じ source を記録する（B4）
4. `organize --to inbox`（相対 destination）も絶対で記録され戻る（B5）
5. `move note.md --to inbox`（両方相対）も絶対で記録され戻る（B6）
6. `cluster --to Archive --create-dir --min 1` は 1 レベル 1 mkdir 行で、`undo --batch` が戻す（B7）
7. ライブラリ経路: 相対 destination を共有する 2 つのバッチが同じ batch id で 1 行だけ mkdir を記録する（T2 の回帰テスト。修正前は 2 行）
8. 旧相対 source 行は理由つき拒否、ファイルも行も変わらない（B8）
9. 親ありの旧相対 source 行も cwd で解決しない（B9）
10. 旧相対行があっても新しい絶対行は戻る（B10）
11. 旧相対 **destination** 行は cwd の無関係ファイルを動かさない（B11。レビュー指摘のシナリオ）
12. `../a.md` のような親参照の綴りでも記録は絶対で、`undo` が戻る（B12）

テスト内のパス比較は親ディレクトリを `canonicalize` してから比べる（チェックアウトが
シンボリックリンク経由でも、正しい記録が誤りに見えないように）。

ネガティブコントロール: 修正 3 ファイルを `git stash` で戻すと 12 テスト全部が失敗
する。`relocate.rs` だけを戻すとテスト 7 だけが失敗する（2 行 vs 1 行）。

### レビュー指摘と対応（独立レビュー: `scout` サブスレッド、read-only）

| 優先度 | 指摘 | 対応 |
|---|---|---|
| 🔴 | `source` だけをガードしており、「source 絶対 / destination 相対」の旧行では undo が cwd の無関係ファイルを移動して `restored:` を出す（実測再現） | D2 を両列に拡張し、テスト 11 を追加 |
| 🟡 | 拒否文言が「ファイルは <dest> にある」と、dest が存在しない場合も断言していた（相対チェックが存在チェックより先なので、より有用な `SourceMissing` も隠れる） | 文言を「ジャーナルが記録している値」に変更（実在を断言しない） |
| 🟡 | 案内する `kaseifu move` による復元は、次の `undo` で取り消される（旧行は消えないので `undo` は同じ拒否を返し続ける） | コードは変えず（`undo` の意味どおり）、メッセージと `undo.md` に明記。その行を引退させる仕組み（skip して報告する等）はフォローアップ |
| 🟡 | ドキュメントの「`.` と `..` は解決される」が誤り。実測（rustc 1.98.1 = CI ピン、1.99.1 = ローカル）では `.` は除去、`..` は保持。`organize.md` の「どの綴りでも同じ source を記録」も `../` では成り立たない | `history.rs` の doc、`CHANGELOG.md`、`organize.md` の文言を実測に合わせ、「同じファイルを指す／記録は絶対」に修正 |
| 🟢 | `relocate.rs` の重複排除変更に、修正しないと落ちるテストが無い | ライブラリ経路のテスト 7 を追加（修正前は 2 行）。コメントも実態に合わせた |
| 🟢 | テストのパス比較が `CARGO_MANIFEST_DIR` と子プロセスの `getcwd` の生文字列比較で、シンボリックリンク経由のチェックアウトでは正しい実装でも落ちる | 親ディレクトリを `canonicalize` して比較するようにした |
| 🟢 | `record_directory_creation` が相対の最上位レベルで `source_path` を空文字で記録し、モジュール doc の「すべての行は絶対」と矛盾する | 親も `journaled_path` 経由で解決（絶対パス入力では結果不変。実測: `mkdir|<cwd>|<abs>/newdir`） |
| 🟢 | `UndoError::RecordedPathRelative` の `other` の doc が「読者がファイルを見つけるため」と片側だけを説明 | 「移動のもう一方の端」に修正 |
| 🟢 | B4 の「`~` 展開後」はシェル展開済みの絶対パスなので、バイナリ固有の経路を試していない | 仕様（シェルが展開する）どおりなのでテストは残し、`../` の実経路をテスト 12 で補った |
| 🟢 | `undo.md` が `--last` だけに触れ、`--batch` も止まることを書いていない | `--last` と `--batch` に修正 |
| 🟢 | 絶対化ヘルパが 3 つ目の写しになる | 今回は広げず、§8 にフォローアップとして記録 |

### 検証

| コマンド | 結果 |
|---|---|
| `cargo fmt --all -- --check` | 0（差分なし） |
| `cargo clippy --all-targets --all-features -- -D warnings` | 警告 0 |
| `cargo test --test v140_relative_path_undo_test` | 12 passed / 0 failed |
| 関連スイート（v111 / v120 / v121 / v122 / v104 / v099 / phase5_execute / v051_journal_pending） | すべて pass |
| `cargo test --all-targets --all-features` | 1393 passed / 0 failed / 5 ignored |
| `bash scripts/quality_check.sh` | OVERALL PASS（rustfmt / clippy / cargo-test / complexity / baseline-gate / report-tests / trec-ingest が PASS。coverage は report-only で、llvm-cov のプロファイル版不一致によりこの環境で失敗） |
| 手動再現（issue #59 の手順を `target/` 配下で） | 修正前: `undo failed:  is not a usable directory...` → 修正後: `restored: ...` |
