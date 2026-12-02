# #23 探索スコープの拡張とパス形状係数の校正（計画・2026-12-01）

- 追跡 issue: [#23](https://github.com/smapira/kaseifu/issues/23)
- 関連: #19（スコープと係数の導入元、commit `aa3c0ff`）、#24（prior の提示仕様）、
  #47（オフライン反復実験）。**規則の正本は #23 の本文とコメント**で、この文書は
  その規則をこのリポジトリの実装に当てはめた記録。食い違ったら #23 が優先する。
- 状態: **A（スコープ）は完了**。**B（校正）は手順書のみ完了、実測は未実施**。
  実索引のあるマシンが必要で、この作業環境では実行できない（§3.3）。
- 制約: 新規 crate 依存なし、CC 16 以上を作らない、検証は隔離 `HOME` と一時
  ディレクトリのみ、コミットする文書に実パス・文書名を書かない。

## 1. 出発点（作業開始時点の実装）

| 対象 | 開始時の状態 |
|---|---|
| `organize` / `classify` / `discover` / `select` | `--roots DIR` あり。既定はホーム（#19、`tests/v119_spotlight_scope_test.rs` が固定） |
| `watch` | `--path` のみ。探索スコープの入力が無く、探索は常に既定（ホーム）だった |
| `UserConfig` | 探索ルートのキーが無い。外付けボリュームを恒久的に入れる手段は CLI 引数だけ |
| パス形状の係数 | フィクスチャ計測に基づく暫定値。実索引での分布は未計測 |

## 2. A: 探索スコープを `watch` と設定に広げる（完了）

### 2.1 設定の形と、その形を選んだ理由

`UserConfig` に `[discovery]` セクションを 1 つ足し、その中に `roots`（配列）を置く。

```toml
[discovery]
roots = ["/Volumes/Archive", "/Users/shared"]
```

- 既存の `UserConfig` は「セクション + `Option` フィールド」で、未知のキーは
  `deny_unknown_fields` で拒否する。`[discovery]` も同じ形にしたので、タイポは
  これまでどおり読み込み時に落ちる。
- 既定は空配列で、空は「設定なし」を意味する。新しい既定値（定数）は増やさない:
  何も設定しない利用者の振る舞いは 1 ミリも変わらない。
- 値は絶対パスに限る。設定ファイルは永続で、相対パスは「次に実行したときの
  カレントディレクトリ」で意味が変わるため。存在しないディレクトリはエラーに
  しない（外付けボリュームは常にマウントされているとは限らない）。
- `kaseifu config set` は他のキーと同じ「置き換え」意味論にした。
  `discovery.roots` は 1 ディレクトリ、またはカンマ区切りの複数
  （`config set discovery.roots "/Volumes/Archive,/Users/shared"`）で、空値で解除。
  `SUPPORTED_KEYS` に載せたので `config show` の一覧とも一致する。

### 2.2 優先順位

1. `watch --roots DIR`（今回の実行だけ）
2. `[discovery] roots`（設定ファイル）
3. ホームディレクトリ（既定。ホームが解決できないときだけ、これまでどおり
   スコープ無しで `mdfind` を実行する）

解決は 
`discovery::resolve_scope`（`src/discovery/scope.rs`）の 1 箇所だけに置いた。
CLI・設定・既定の 3 段を呼び出し側に散らさないため。

**スコープは「探索する範囲」だけを決める。** `watch --path` が監視する
ディレクトリは変えない。この 2 つは別物なので、開始バナーが両方を出す
（text: `search:` 行、JSON: `watch.search_scope`）。

### 2.3 固定した振る舞い（BDD）

新規 `tests/v135_discovery_scope_config_test.rs`。すべて隔離 `HOME` と一時
ディレクトリで、`mdfind` / `mdls` は `PATH` で差し替える。

| # | 入力 | 期待する振る舞い | テスト |
|---|---|---|---|
| A1 | `--roots` も設定も無い | 探索はホーム（`mdfind -onlyin <home>`） | `v131_watch_searches_the_home_when_nothing_is_named` |
| A2 | `[discovery] roots = [X]` | 探索は X。ホームは探索しない | `v131_watch_searches_the_configured_roots` |
| A3 | `[discovery] roots = [X]` + `--roots Y` | 探索は Y のみ。X も探索しない | `v131_watch_prefers_the_cli_roots_over_the_configuration` |
| A4 | 設定ルート X、監視は `--path W`、X にファイルを作る | X のファイルは処理されない（監視対象は `--path` のまま） | A2 の後半（`decoy.txt` が出力に現れない） |
| A5 | 3 段の解決（純関数） | CLI > 設定 > 既定の順 | `v131_the_scope_precedence_is_cli_then_config_then_home` |
| A6 | 設定が名前を挙げた 1 件だけ | スコープに他のボリュームが混ざらない | `v131_only_the_named_directories_are_searched` |
| A7 | `roots = ["Photos"]`（相対） | 読み込み時に `invalid discovery.roots` で落ちる | `v131_the_discovery_section_is_read_and_validated` |
| A8 | `[discovery] scoep = []`（タイポ） | 未知キーとして読み込み時に落ちる | `v131_an_unknown_key_inside_the_section_is_still_rejected` |
| A9 | キーの無い既存の設定ファイル | そのまま読め、スコープは空（＝ホーム） | `v131_a_configuration_without_the_section_keeps_the_default` |
| A10 | `config set discovery.roots "/A, /B"` → `config show` | 2 件のリストとして書かれ、表示される。相対値は拒否、空値で解除 | `v131_config_set_writes_and_show_reports_the_roots` |

`organize` / `classify` / `select` / `discover` のスコープ挙動は変えていない
（`tests/v119_spotlight_scope_test.rs` がそのまま通る）。設定キーは `watch` に
だけ効く。これは #23 の境界（既存スコープ挙動を変えない）に従った結果で、
「設定したのに `organize` はホームを探す」という非対称は README と SKILL に
明記した。

## 3. B: パス形状の係数の校正

### 3.1 現在の係数が何に基づいているか

`src/discovery/scoring.rs` の 3 つ:

| 定数 | 値 | 現在の根拠 |
|---|---|---|
| `DEPTH_PENALTY_PER_LEVEL` | 0.015 / 階層（3 階層まで無料、8 階層で頭打ち） | #19 のフィクスチャ計測（`tests/v119_spotlight_scope_test.rs`） |
| `WORKTREE_PENALTY` | −0.18 | #19 のフィクスチャ計測（同じテスト） |
| `KNOWN_DIR_BONUS` | +0.10 | #18 の標準フォルダ prior（同じテスト） |

いずれも**合成した証拠行**（`SimilarFile` をテストが組み立てる）に対する順位で
決めた値で、実索引の分布（数千件規模のホームで、深さ・作業ツリー・標準
フォルダがどう分布するか）は測っていない。

### 3.2 実索引の校正で答える問い

1. 実データで、深さのペナルティは「所属先として正しいフォルダ」を押し下げて
   いないか。0.015/階層・8 階層上限という傾きと上限は妥当か。
2. 作業ツリーの −0.18 は、利用者が実際に画像を置いているフォルダを巻き込んで
   いないか（リポジトリ内に置く習慣のある種類はあるか）。
3. 標準フォルダの +0.10 は、prior を候補の先頭に押し上げすぎていないか。
4. 3 つを同時に動かす必要があるか、1 つずつで足りるか。

### 3.3 ブロッカー（何が足りないか）

**実索引を持つマシンでの実行が未実施。** 具体的に足りないもの:

- Spotlight が有効で、対象スコープ（例: ホーム直下の標準フォルダ）が数千件
  規模で索引済みの macOS。この作業環境の一時ディレクトリは索引されないため、
  `mdfind` が候補を返さず、計測そのものが成立しない。
- 正解ラベルを付ける所有者の判断（どのフォルダが正しいか）。自動化できない。
- したがって、**係数の値は変えていない**。測っていない値を書かない。

手順は [`20261201b-path-shape-calibration-procedure.md`](20261201b-path-shape-calibration-procedure.md)
に、集約値だけを残す形で書いた。

### 3.4 計測条件（#23 のコメントの規則）

候補集合は Desktop 整理の前後で変わるため、計測値の見出しには必ず
**「整理前」か「整理後」**を書く。係数の比較は同じ条件同士でのみ行う。
2026-11-08 取得分は「整理前」。以後この計画に数値を足すときも同じ規則に従う。

### 3.5 2026-12-02 の実索引フィージビリティ確認（校正は未実施）

`spotlight-test` guest の実索引で校正できるかを読み取りだけで確認した。

- guest ホームの indexed entry は 769,518 件。うち 769,498 件は
  `~/kaseifu-tart-benchmark` 配下（ベンチマークのコーパス・scatter・索引画像）で、
  実ホームのファイルは 20 件だけだった。
- worktree を示す `/.git/` は 0 件、標準フォルダに該当するパスは 10 件。
  実ホーム側の深さは 5〜8 階層で、数千件規模の利用者ホームではない。
- ベンチマークコーパスは flat または 100 ディレクトリの合成 TREC 配置で、
  「どのフォルダが正しい所属先か」という owner ラベルが無い。

したがって、#23 の 3 つの問い（深さ・作業ツリー・標準フォルダの prior が正しい
所属先を押し下げていないか）に答える実索引とラベルが揃っていない。**係数は
変更せず、校正も未実施のまま blocked とする。** 数値を作って代用しない。

### 3.6 2026-12-02 のホスト索引確認（第 1 段階の実施場所）

第 1 段階（合成フィクスチャ）は `mdfind` がフィクスチャの 16 ファイルを返す
必要がある。計測器（`kaseifu-bench calibrate`）は実装済みなので、実施場所が
あるかだけをホストで読み取り確認した。

| 確認 | 結果 |
|---|---|
| `mdutil -s /` / `mdutil -s /System/Volumes/Data` | どちらも `Indexing enabled.` |
| `mdfind -onlyin "$HOME" 'kMDItemFSName == "*.md"' \| wc -l` | 0 |
| `mdfind -onlyin "$HOME/Documents" 'kMDItemFSName == "*"' \| wc -l` | 0 |
| `mdfind -onlyin /Applications 'kMDItemFSName == "*.app"' \| wc -l` | 1 |
| `mdfind -onlyin /Library 'kMDItemFSName == "*.plist"' \| wc -l` | 0 |

読み取れること: ホストは「索引有効」と報告するが、**実際に引ける索引が
実質空**である（ホームは 0 件、システム側も 1 件）。この状態でフィクスチャを
置いても `calibrate` は全入力で候補ゼロになり、`no_candidate_rate` 1.0 で
exit 1 になる（手順書 §2 の拒否経路）。したがって**ホストは第 1 段階の
実施場所にならない**。これは #46 が記録したホスト索引の 0/100 と同じ観測で、
原因は不明のまま。

第 1 段階の実施場所は、**索引が実際に引ける唯一の場所**である `spotlight-test`
guest の Discovery ボリュームに置く新しい private ディレクトリだけになる。
フィクスチャは 16 ファイル・数 KB なので容量の影響は無視できるが、
(1) 既存の TREC データを上書きしない新しいディレクトリに作る、
(2) guest を直列で使う、(3) 3 GiB ヘッドルームの規則を守る、の 3 点は
ベンチマーク実行と同じく適用する。

**2026-12-02 時点の状態**: 第 1 段階は「計測器あり・実施場所は特定済み・
未実施」。同じ guest を別の作業が直列測定に使っている間は実行しない。
第 2 段階は §3.3 のとおり owner のラベル付けが前提で、未取得。

## 4. 受け入れ条件のチェック（#23）

| 受け入れ条件 | 状態 |
|---|---|
| `watch` と `config` の両方から探索スコープを指定でき、既定（ホームのみ）が変わらないことをテストで固定 | **完了**（A1〜A10） |
| 実索引での計測手順が文書化され、係数の根拠が計画書に残っている | **完了**（手順書 + 本文書 §3.1） |
| 既存の `organize` / `classify` のスコープ挙動が変わらない | **完了**（`v119` がそのまま通る。既存挙動は未変更） |
| 係数の再校正そのもの（変更前後で指標を記録する） | **未完了・ブロック**。第 1 段階（合成フィクスチャ）は計測器と実施場所まで、第 2 段階（実索引 + owner ラベル）は前提未取得（§3.3、§3.6） |

## 5. 触っていないもの

- 係数の値（`DEPTH_PENALTY_PER_LEVEL` / `WORKTREE_PENALTY` / `KNOWN_DIR_BONUS`）。
- ベンチマークの TREC 関連、Jev の live 経路、`cluster` コマンド。
- `organize` / `classify` / `select` / `discover` のスコープ解決（CLI 引数のみ、既定はホーム）。
