# #51 本文由来 Discovery クエリの正規化・サニタイズ規則（決定記録・2026-12-01）

- 追跡 issue: **#51**「discovery: define term normalization and sanitization for
  body-derived Discovery queries (V1/V2 prerequisite)」
- 関連: #47（V1 本文由来語の実験。本 issue はその語規則を決める）、#40（`<TEXT>` 抽
  出と Debug 秘匿。抽出は変えない）、#44（ベンチマーク完成）、#43（条件 A の観測）
- **この文書が規則の正本**。実装はこの文書の決定を写したもので、食い違ったら実装
  ではなくこの文書を直す。
- 2026-12-02 の owner 指示により、この規則は **benchmark-only ではなく製品の
  Discovery の標準**になった（§0）。ランキング・閾値・係数・文書スコアは変えない。
- 制約: フィクスチャは**合成テキストのみ**（TREC 本文・qrels・実ユーザーパスを置
  かない）。集約値だけを残す。commit / push / issue comment / issue close はしな
  い。
- 比較実行は **guest（`spotlight-test`）のみ**で行う。このワークスペースには
  guest も Spotlight 索引も無いため、比較は **blocked** として記録する（§7）。

## 改訂（2026-12-10）: 分割と語数上限

D3 の分割と D5 の上限は、非アスキー本文のために
[`20261205c-non-ascii-proposal.md`](20261205c-non-ascii-proposal.md) の R1〜R4 で
置き換えた。**正本はこの改訂と 20261205c §4** であり、下の D3・D5 はその範囲で
過去の決定として読む。

- **分割（R1・D3 の 4 を置き換え）**: 本文を文字種（Han / Hiragana / Katakana /
  その他英数字）の連続に切る。NFKC・小文字化は D3 のまま。英数字は 1 クラスなので
  ASCII 本文の語は変わらない。`ー` と `々` は前の run を延ばす。
- **run はそのまま 1 語（R2）**: 文字バイグラムにしない。実測で Spotlight は語の
  先頭からの接頭辞しか一致せず（`東京都` に対する `京都`、`コーヒー` に対する
  `ーヒ` は不一致）、バイグラム案は撤回した。
- **Hiragana だけの run は落とす（R3）**: 助詞・助動詞・送り仮名が集まるため。
  代償として、かなだけの内容語（`かんたん`）は語にならない。
- **上限（R4・D5 を置き換え）**: Han または Katakana の run を含む本文は **3 語**、
  含まない本文は従来どおり **20 語**。並び順は D4 のまま（回数降順 → コードポイント
  順）。`mdfind` が語を AND するため、厳しさを決めるのは分割ではなく語数である
  （実測: 4 文書のコーパスで 2 語 → 2 件、3 語 → 1 件、バイグラム 7 語 → 0 件）。
- 実装は `src/discovery/query_terms.rs` の `body_runs` と `CJK_BODY_QUERY_TERM_LIMIT`。
  `top_terms` は上限を引数で受け取る（旧来の未サニタイズ規則は 20 語のまま）。
- **受け入れ基準の 1 行**: 20261205c §5 は本文
  `東京都に住んでいます。東京の会社に通っています。` の語を `会社`, `東京`,
  `東京都` と書いていたが、R1〜R3 では `住` と `通` も語になる（各 1 回の Han 1 文字
  で、`飲みます` の `飲`・`駅` と同じ形）。2026-12-10 の決定で規則の出力
  `会社`, `住`, `東京` を正とし、20261205c §5 をその内容に直した。理由と代替案は
  20261205c §9。

## 0. 決定記録（2026-12-02、owner 指示）: 本文語規則は製品標準

- issue #51 が決めた本文語規則（§3）は、**製品の Discovery の標準**とする。owner
  の指示は 2 回出ており、製品はこの規則を使う。
- **規則**: 対象文書の本文が語を返すときは**本文の語**で Spotlight を検索し、本文が
  語を返さないときは**ファイル名とメタデータの語**（`extract_terms` →
  `normalize_terms`）にフォールバックする。1 回の実行で使う語源は 1 つだけ。
- **本文の読み取り**: `crate::repo_policy::extract_text` を変更せずに再利用する。対
  象は **UTF-8 の `txt` / `md` / `markdown`、1 MiB 以下**のみ。PDF・画像・音声・
  動画などは読まない（#42 の決定のまま）。`TextRefusal`（未対応形式・ファイルでな
  い・大きすぎる・読めない・UTF-8 でない・空）はエラーではなく「本文の語なし」で
  あり、フォールバックする。
- **実装は 1 つ**: 規則本体は `src/discovery/query_terms.rs` に置き、benchmark はそ
  れを import する（2 つ持たない）。
- **新しい設定項目・製品 CLI フラグは作らない**。フラグ無しの benchmark 実行も製
  品経路（本文優先＋フォールバック）を使う。
- **測定値は追加しない**。§7 の測定は「各規則を単独に固定した比較」のまま有効で、
  フォールバック込みの製品既定そのものの測定ではない（§8）。

## 1. 変えないもの（先に固定する）

| 項目 | 状態 |
|---|---|
| 製品の Discovery クエリ語 | **2026-12-02 の owner 指示で本文優先に変更**（§0）。ファイル名・メタデータ語（`extract_terms` / `normalize_terms`）はフォールバックとして不変 |
| 製品のランキング・閾値・係数・並び | 変更なし |
| 製品の文書スコア（ファイル名・拡張子） | 変更なし |
| 既存の `--discovery-terms metadata` | 値と規則は**変更なし**（ファイル名・メタデータ語のみ）。レポートの `information_source` と制約行は「本文を読まない」と述べるようになった |
| 既存の `--discovery-terms body`（#47 の V1） | **規則も語順も変更なし**。情報源・制約の文面だけ「本文のみ、フォールバックなし」と明示 |
| レポート形状（`DiscoveryTermStats`、制約 5 行、`information_source`） | 形は同じ（フィールド・JSON キー・行数とも）。文面だけ新しい語源を述べる |

新しい規則は `--discovery-terms body-sanitized` という**別の値**として入れる。
`body` を書き換えないので、2 つの本文規則を同じ入力集合で比べられる。2026-12-02 以
降、この値は製品と同じ規則を単独で（フォールバック無しで）走らせる変種でもある。

## 2. 現行 `body` の規則（記録。変更しない）

`src/benchmark/systems.rs` の `spotlight_query` / `tokenize`。

- `<TEXT>` 本文を読み、**ASCII 英数字以外のすべての文字**で分割し、ASCII 小文字化
  する。
- 頻度降順、同数は語の昇順で 20 語まで。
- 句読点は区切りだけ。**`<TEXT>` 内の SGML タグ名と一般語が語として残る**。
- **非 ASCII 文字は区切り**なので、非 ASCII スクリプトの本文は語をほとんど作れな
  い（`café` → `caf`、`Ōsaka` → `saka`）。

この規則は決定済みの製品規則ではない。だから #51 で規則を決め、別変種として実装す
る。

## 3. 決定

各問いについて「決定 / 理由 / 却下した案」を書く。規則本体の実装は
`src/discovery/query_terms.rs`（`sanitized_body_terms`、`strip_markup`、
`normalize_and_tokenize`、`ENGLISH_STOPWORDS`、`top_terms`）。benchmark はこれを
import する（`src/benchmark/systems.rs` の `discovery_body_sanitized_terms`）。

### D1. `<TEXT>` 内の SGML マークアップ

**決定**: トークン化の前に、マークアップ形の span を**除去**し、除去した span を
**1 個の空白**に置き換える。

- タグ形 = `<` + 任意の `/`・`!`・`?` + ASCII 英字 + `<` と `>` を含まない任意長 + `>`。
- コメント `<!--` … `-->` はそれ自身で 1 span（`<!--` は上の形に当たらないため別
  扱い）。
- 実体参照形 = `&` + 2〜10 文字の ASCII 英数字または `#` + `;`。
- **入れ子**は特別扱いしない。左から右へ走査して span を落とすだけなので、
  `<HEADLINE><TITLE>` のような入れ子も両方落ちる。
- **タグに見えるがタグでないテキスト**は残す。`a < b` や `< 5` は閉じる形が無いの
  で `<` はそのまま残り、後段で区切りとして働く。

**理由**: タグ名（`headline`、`p`、`title`）は本文の語ではなく、それを検索語にす
ると「マークアップに一致する文書」を探すことになる。除去した span を空白にするの
は、`tide</TITLE><P>harbour` を `tideharbour` に**連結しない**ため。

**却下した案**:

- *タグ語を残す*: 残す理由が無い。V1 で残っていたのは規則を決めていなかったから。
- *SGML パーサで解析する*: 依存追加なしの制約に反する。`<TEXT>` 抽出は既にタグ走
  査で本文を切り出しており（`trec_text_body`、#40）、同じ走査を 1 回足すだけで足
  りる。
- *タグを消すだけで空白を入れない*: 語が連結して新しい語ができる（上記）。
- *実体参照を語として残す*: `&amp;` が `amp` という語になる。これは本文の語では
  ないので同じ理由で落とす。

**コスト（記録）**: 属性値に `>` を含むタグは最初の `>` で切れ、残りがテキストと
して残る。TREC の `<TEXT>` 内にはその形が無いので、走査を 1 回で済ませる方を選ん
だ。

### D2. ストップワード／一般語フィルタ

**決定**: **英語の固定リスト**（ソース内の 129 語、`ENGLISH_STOPWORDS`、昇順・小
文字 ASCII）に載る語を落とす。適用は**上限 20 語を取る前**。したがって**フィルタ
後のクエリは 20 語未満になり得る**（0 語もあり得る）。

**理由**:

- 英語リストにするのは、対象コーパスと製品のテキストが英語主体で、レビュー済みの
  多言語リストが無いため。リストの無い言語を「よく出る語」という推測で落とすのは
  恣意的になる。
- **上限の前**に適用するのは、上限を「適格な語の上位 20」と定義するため。フィルタ
  後に 20 語へ埋めるには落とした一般語を戻すことになり、#51 が避けたいものそのも
  のになる。
- リストはソース内の定数にする（外部ファイル・生成物を持たない）。`binary_search`
  を使うので**昇順をテストで固定**する（並びが崩れると黙って一致しなくなるため）。

**却下した案**:

- *フィルタしない*: V1 のまま。`the` が最大頻度語になる。
- *コーパス統計（IDF 下位を落とす）でストップワードを決める*: 語がコーパス依存に
  なり、「1 文書 → 1 クエリ」の決定性と隔離（§7 の qrels/コーパス非依存）が崩れ
  る。
- *言語判定して多言語リストを当てる*: 言語判定器もリストも無い。依存追加なしの制
  約に反する。
- *タグ名をストップワードに足す*: D1 でマークアップを先に落とすので不要。二重の
  規則は片方だけ直されて食い違う。

**コスト（記録）**: 機能語と内容語を兼ねる語（`will`、`can`、`may` など）も落ちる。
英語以外の機能語は落ちない。

### D3. Unicode のトークン化と正規化

> **2026-12-10 改訂**: 下の決定のうち 4（区切りでの分割）は、文字種の境界で切る
> 規則に置き換えた。冒頭の「改訂（2026-12-10）」と 20261205c §4 R1〜R3 を読む。

**決定**: 次の順で処理する。

1. マークアップ除去（D1）
2. **NFKC**（`unicode-normalization`。全角・互換形・合字を畳む）
3. **小文字化**（`str::to_lowercase`、full lowercase mapping）
4. **`char::is_alphanumeric()` が偽の文字を区切り**として分割

- **非 ASCII の語は残す**（`café`、`東京`、`ōsaka` はそのまま語）。
- **アクセントは落とさない**（NFKC は合成済みのアクセントを保つ）。NFD + 結合文字
  除去はしない。
- **最小・最大長の規則は置かない**。1 文字の CJK は語であり、英語の 1 文字機能語
  （`a`、`i`）は D2 のリストが落とす。

**理由**: NFKC は「同じ語の別表記」（`Ｆｕｌｌ`/`Full`、`ﬁle`/`file`）を 1 語に
まとめ、クエリの再現性を上げる。アクセントを落とさないのは、Spotlight 側の照合が
アクセント差を吸収するため、落とすと別語（`cote`/`côte`）が混ざるだけで利得が無
いから。

**却下した案**:

- *NFC のみ*: 全角・合字が別語のまま残る。
- *NFD + 結合文字除去（アクセント除去）*: 別語が混ざる。利得の根拠が無い。
- *ASCII のみ残す（現行 `body`）*: 非 ASCII スクリプトの本文が語を作れない。

**コスト（記録。依存追加なしの制約から来る）**:

- **単語分割器が無い**。空白で区切られないスクリプト（日本語・中国語・タイ語）は
  **連続した 1 トークン**になる（`東京都庁` は 1 語）。辞書分割・形態素解析はしな
  い。
- **case folding 表が無い**。`to_lowercase` は full lowercase であって case folding
  ではないので、`ß`/`ss`、`ς`/`σ` は別語のまま。
- **合成できない結合文字は区切りになる**。NFKC で合成されない結合文字（一部の
  スクリプト、`İ` の小文字化が生む U+0307 など）は区切りとして働き、語を分割し得
  る。

### D4. 語の重み付けと選択

**決定**: **生の頻度**（その本文内の出現数）の降順。同数は**語の昇順**（`str` の
順序 = UTF-8 バイト順 = 有効な UTF-8 ではコードポイント順）。TF-IDF は**比較対象
のみ**で、語の選択には使わない。

**理由**:

- 1 文書から 1 クエリを作る規則なので、コーパス統計（IDF・文書頻度）を混ぜると
  「同じ文書でもコーパスが変わればクエリが変わる」ことになり、決定性の主張が崩れ
  る。
- 同数の決め方をコードポイント順に固定すると、スクリプトをまたいでも順序が一意に
  決まる（`ōsaka` < `東京`）。`BTreeMap` の反復順に頼らず、明示的に並べ替える。
- TF-IDF は既に `--system tfidf` として独立した比較対象がある。語選択の重みに流用
  すると「変種」と「比較対象」の区別が消える。

**却下した案**:

- *TF-IDF/BM25 重みで語を選ぶ*: コーパス依存（上記）。比較対象の役割と重複する。
- *文書長で正規化した頻度*: 順序が変わるが、変える根拠が無い。
- *頻度同数を本文での初出順にする*: 本文の前後関係に依存し、`<TEXT>` の切り出し方
  が変わると順序が変わる。語の順序で決める方が安定する。

### D5. 20 語の上限とクエリの順序

> **2026-12-10 改訂**: 上限は本文が Han または Katakana の run を含むとき **3 語**に
> なる。下の 20 語はそれを含まない本文（と旧来の未サニタイズ規則）の上限として
> 読む。並び順の決定は変わらない。

**決定**: 上限は **20 語**（製品側の `BODY_QUERY_TERM_LIMIT`。実装移行前は
benchmark の `SPOTLIGHT_QUERY_TERMS` で、値は同じ）。クエリの語順
は**選択順そのもの**（頻度降順 → 語の昇順）で、1 個の空白で連結する。

**理由**: 上限を変えると #47 の V1 との比較が「語規則の差」でなく「語数の差」に
なる。順序を選択順に固定すると、同じ入力に対して常に同じクエリ文字列になる（決
定性の受け入れ基準）。

**却下した案**: 上限を増やす／減らす（比較条件が変わる）、クエリ内をアルファベッ
ト順に並べ替える（頻度情報が落ちるだけで利得が無い）。

### D6. 適格な語が 20 語未満・0 語のとき

**決定**: **短いクエリ**（例: 3 語）をそのまま使う。**0 語なら空クエリ**とし、
`Prediction::default()`（`terms` 0、候補なし）を返して**検索を呼ばない**。**ファイ
ル名・メタデータ語へのフォールバックはしない**。

**理由**: フォールバックすると 1 回の実行の中で 2 つの語規則が混ざり、「本文由来
語の結果」として読めなくなる。これは既存 `body` と同じ規則で、両変種で共通のコー
ド（`DiscoveryTermSource::uses_body`）に寄せてある。レポートでは
`diagnostics.inputs_with_empty_terms` に数える。

## 4. 保留（deferred）と再検討条件

| 保留した項目 | 理由 | 再検討する条件 |
|---|---|---|
| 英語以外のストップワード（言語別リスト） | レビュー済みのリストが無く、言語判定も無い | 測定対象コーパスに非英語文書が有意な割合であり、かつレビュー済みリストを用意できるとき |
| 単語分割（CJK・タイ語の辞書分割） | 分割 crate を追加できない | 依存追加が承認され、かつ測定で非空白区切りスクリプトのクエリが効いていないと分かったとき |
| case folding 表（`ß`/`ss`、`ς`/`σ` の統一） | 表を持てない | 同上、または表を同梱できると決まったとき |
| アクセント除去（NFD + 結合文字除去） | 別語が混ざる。利得の根拠が無い | 測定でアクセント付きクエリの取りこぼしが観測されたとき |
| コーパス依存の語重み（IDF など） | 1 文書 → 1 クエリの決定性が崩れる | 本文語の変種が採用候補になり、コーパス依存を許す別の決定がされるとき |
| 数字だけの語の除去、最小長・最大長 | 根拠が無い（`1996` は正しい検索語になり得る） | 測定で数字語・短語がクエリを悪化させたと分かったとき |
| 製品既定への昇格 | #51 の範囲外（比較とレビューが前提） | **2026-12-02 に owner 指示で実施**（§0）。この行は保留の記録として残す |

## 5. 実装

| 場所 | 内容 |
|---|---|
| `src/discovery/query_terms.rs` | **規則の本体と製品の語源選択**（2026-12-02 以降）。`sanitized_body_terms`（#51 の規則）、`strip_markup`、`body_runs`（2026-12-10 改訂: 文字種の境界で分割し、run と文字種を返す）、`ENGLISH_STOPWORDS`、`top_terms`（`body` と共通の選択・順序。上限は引数）、`body_query_terms`（`extract_text` の拒否は `None`）、`query_terms`（本文優先＋ファイル名・メタデータのフォールバック、`QueryTermSource`）|
| `src/discovery/mod.rs` | `discover_with_outcome_and_shape` が `query_terms` を使う。ログは語源と語数だけで、語は出さない（本文経路のため）|
| `src/discovery/similarity.rs` | mdfind クエリのログを語数に変更（本文語を出さない）|
| `src/benchmark/systems.rs` | `DiscoveryTermSource::{Metadata, MetadataSorted, MetadataWordFilter, Body, BodySanitized}`（フラグ無しは製品経路）、`KASEIFU_*_INFORMATION_SOURCE` / `KASEIFU_*_CONSTRAINT`、`discovery_body_sanitized_terms`（製品の `sanitized_body_terms` を import）、`spotlight_query`（`body` 用。選択と上限は製品の `top_terms`）|
| `src/benchmark/run.rs` | `constraints_for` と `information_source_for` が各語源の文面を返す。制約行は 5 行のまま、フィールドも同じ |
| `src/benchmark/cli.rs` | `--discovery-terms` のヘルプ。値の検証は既存のまま（`--system kaseifu` のみ、フラグ無しが製品経路）|
| `src/benchmark/calibration.rs` | フィクスチャの本文をそのファイル名の語にする（本文優先の既定でも名前クエリと同じ語で測るため）|
| `examples/discovery_body_query.rs` | 索引不要の手動確認: 同じ合成本文について 2 つの本文規則の語と順序を並べて出す |
| `documents/plans/dev/20261201b-discovery-body-term-normalization.md` | この文書 |

レポート互換: `DiscoveryTermStats` の形（`source` / `terms` /
`inputs_with_empty_terms`）は変えない。新しい変種のときだけ `source` が
`body-sanitized` などになる。`serde` の既定値・`skip_serializing_if` も既存の
まま。フラグ無しの実行は従来どおり `diagnostics.discovery_terms` を持たず、語源は
`reproducibility.information_source` と制約行が述べる（本文優先）。

## 6. フィクスチャ（期待する語と順序）

すべて**合成テキスト**。テストは `src/discovery/query_terms.rs` の `mod tests`
（規則とフィクスチャ）、`src/benchmark/systems.rs` の `mod tests`（経路と 2 規則の
一致）。

### 6.1 マークアップ・句読点・一般語

| # | 本文（合成） | 期待する語（この順） | 何を固定するか |
|---|---|---|---|
| 1 | `Harbour, lantern; tide! Harbour (lantern) tide? harbour -- lantern.` | `harbour lantern tide` | 句読点は区切りだけ |
| 2 | `<HEADLINE>Lantern tide</HEADLINE><P>harbour lantern</P>` | `lantern harbour tide` | `<TEXT>` 内の入れ子タグを除去 |
| 3 | `if x < y then y > x` | `x y` | タグに見えるがタグでないテキストは残る。`if`/`then` は落ちる |
| 4 | `lantern</TITLE><P>tide` | `lantern tide` | タグ除去が語を連結しない |
| 5 | `harbour &amp; tide &amp; harbour` | `harbour tide` | 実体参照は語ではない（`amp` を作らない） |
| 6 | `harbour <!-- lantern tide --> lantern` | `harbour lantern` | コメントはマークアップ |
| 7 | `the lantern of the harbour and the tide` | `harbour lantern tide` | 一般語は上限前に落ちる |
| 8 | `tide tide harbour harbour lantern` | `harbour tide lantern` | 頻度降順 → 同数は語の昇順 |

### 6.2 Unicode と混在スクリプト

| # | 本文（合成） | 期待する語（この順） | 何を固定するか |
|---|---|---|---|
| 9 | `café café naïve` | `café naïve` | アクセントを落とさない。非 ASCII 語を残す |
| 10 | `Ｆｕｌｌ ﬁle ﬁle Ｆｕｌｌ` | `file full` | NFKC が全角と合字を畳む |
| 11 | `東京 東京 Ōsaka ōsaka` | `ōsaka 東京` | 小文字化。同数はコードポイント順（`ō` < `東`） |
| 12 | `東京都庁 東京都庁 東京` | `東京都庁 東京` | Han の run はそのまま 1 語（文字バイグラムにしない。2026-12-10 改訂）|

### 6.3 適格な語が無い本文

`""`、`"   \n\t  "`、`"<P> </P><!-- nothing -->"`、`"the and of to"`、
`"&amp; &quot; &#160;"`、`"!?.,;:--()"` はすべて**空クエリ**。

### 6.4 上限と短いクエリ

| 本文（合成） | 期待する語 | 何を固定するか |
|---|---|---|
| `lantern lantern tide harbour` | `lantern harbour tide`（3 語） | 20 語未満はそのまま。埋めない |
| 24 語を 1 回ずつ（`alpha beta … omega`） | 昇順の先頭 20 語（`alpha beta chi delta epsilon eta gamma iota kappa lambda mu nu omega omicron phi pi psi rho sigma tau`） | 20 語で打ち切る。同数は語順 |

### 6.5 非アスキー本文の分割（2026-12-10 追加）

受け入れ基準とフィクスチャは
[`20261205c-non-ascii-proposal.md`](20261205c-non-ascii-proposal.md) §5。テストは
`src/discovery/query_terms.rs` の `the_body_splits_at_script_boundaries`（分割器）、
`the_worked_examples_of_the_non_ascii_rule`（受け入れ基準）、`a_cjk_body_caps_at_three_terms`
（3 語の上限）と `an_ascii_body_keeps_its_terms_and_order`（ASCII が変わらないこと）。

### 6.6 ファイル経由（`<TEXT>` 抽出との結合）

`<DOC>\n<DOCNO>DOCNO-9</DOCNO>\n<TEXT>\n<HEADLINE>lantern tide</HEADLINE>\n<P>the harbour lantern the</P>\n</TEXT>\n</DOC>\n`
→ `lantern harbour tide`。`docno` / `headline` / `the` / ファイル名の語は入らな
い。同じ入力 2 回で同一。`<TEXT>` の無い文書と一般語だけの本文は空。

## 7. 比較（2026-12-02 実施）

この比較は集約レポート `20261128-trec-pilot-condition-a-results.md` §9.1 にも、他の未測定項目と
並べて blocked として記載してあった。2026-12-02 に guest の現行ビルドで実施し、結果を §7.4 に
記録した。設定は §7.2 のまま変えていない。

### 7.1 実施前の前提（2026-12-02 に解消）

**`spotlight-test` Tart ゲスト上に、散らばめ済みのコーパスと、そのボリュームで完了
した Spotlight 索引が存在し、`kaseifu-bench check-index` ゲートが通っているこ
と。**

2026-12-02 のフォローアップで、Discovery ボリュームの索引が有効であること、
`check-index --samples 100` が A〜D で通ること、scoped 被覆が 528,155 名 /
528,008 本文であること、`verify-scatter` が 528,155 件で不一致 0 であることを確認した。
以下の「このワークスペースには無い」は実施前の記録として残す。

このワークスペース（host の worktree）には次のいずれも無い。

- `spotlight-test` ゲスト自体（`tart` の実行環境と VM）
- 散らばめ済みコーパス（`kaseifu-bench scatter` の出力）とマニフェスト
- そのコーパスに対する Spotlight 索引（`mdfind` がその root を索引している状態）

host の `mdfind` は利用者のホームを索引しており、それをベンチマークの索引として
使うことは実行規則（guest のみ・コーパス外を検索しない）に反する。したがって
**実施前は比較を行っておらず、数値は 1 つも無かった**。2026-12-02 の測定値は
§7.4 にある。

### 7.2 すでに固定した比較設定（比較するときに変えない）

| 項目 | 値 |
|---|---|
| 実行環境 | `spotlight-test` guest のみ（host では実行しない） |
| 条件 | 条件 A（`--strategy flat --filename docno`） |
| 入力 | 凍結 100 入力マニフェストの**マニフェスト順の先頭 50 件**（乱数なし）。#47 の最初の統制された 1 回と同じ集合 |
| seed | 42 |
| 候補上限 | `--candidate-k 100`（K = 100） |
| 検索ウィンドウ | `SPOTLIGHT_SEARCH_HITS` = 10,000。Candidate Hit@K はその先頭 K 件（V1 は 9,999 件に達した記録あり） |
| ランキング | `rank_documents`: スコア降順 → mtime 昇順 → パス昇順（変更しない） |
| 比較する 3 実行 | `--discovery-terms body` / `--discovery-terms body-sanitized` / `--system tfidf`。**他は同一** |
| 指標 | Hit@1、Candidate Hit@5/10/20/100、coverage、候補 0 件数、入力あたりの語数分布、クエリ遅延（p50/p95）。**分母を必ず併記** |
| qrels | 候補リストを凍結した後に採点だけに使う。語の選択・調整・候補選択に使わない |
| 出力 | 新しい private run root。既存の結果を上書きしない。集約値のみ |

比較の主張範囲は #47 の記録と同じ: この条件・このサブセットでの差だけ。100 入力全
体・条件 B〜D・統計的有意性は主張しない。

### 7.3 索引なしで実施できたこと（数値ではなく語の同一性）

`cargo run --example discovery_body_query` の出力（合成本文、4 ケース）。

```text
clean ASCII: the two rules must agree
  body            (3): harbour lantern tide
  body-sanitized  (3): harbour lantern tide

markup and stopwords: what the sanitized rule removes
  body            (9): the headline p at harbour lantern night of tide
  body-sanitized  (4): harbour lantern night tide

Unicode and mixed scripts
  body            (3): caf saka le
  body-sanitized  (5): café ōsaka 東京 file full

no eligible term at all
  body            (5): p and nothing of the
  body-sanitized  (0): <empty query>

cap: 20 distinct terms, never padded
```

読み取れること（テストでも固定）:

- 正規化が不要な本文では 2 つの変種が**同じ語を同じ順序で**返す。つまり差は語規
  則だけに由来する。
- マークアップと一般語がある本文では、`body` が `the headline p …` を、
  `body-sanitized` が内容語だけを返す。
- 非 ASCII では `body` が `caf saka le` に壊し、`body-sanitized` が語を保つ。

これは指標ではない。Hit@1 や coverage の代わりに読んではならない。

### 7.4 2026-12-02 の測定結果

条件 A、先頭 50 入力、seed 42、`K = 100`、guest のみ。3 実行とも同じマニフェスト
（internal hash `4a2144c9…`）・同じ索引・同じ ranking で、skip 0、error 0、timeout 0。
バイナリは commit `a674f2e` の `kaseifu-bench` 0.16.0、SHA-256 `b472369f…`。

| Arm | Hit@1 | CandHit@5 / @10 / @20 / @100 | Coverage | 候補なし | 語数 平均 / 中央値 / p95 | 遅延 平均 / p50 / p95 ms |
|---|---:|---|---:|---:|---|---|
| `body` | .20 | .32 / .40 / .46 / .56 | .74 | 13 | 19.98 / 20 / 20 | 679.36 / 337 / 1,664 |
| `body-sanitized` | .22 | .28 / .28 / .28 / .28 | .34 | 33 | 19.86 / 20 / 20 | 209.70 / 204 / 254 |
| `tfidf` | .52 | .68 / .74 / .76 / .88 | 1.00 | 0 | — | 88.60 / 86 / 112 |

入力ごとの比較（同じ 50 入力）: `body` と `body-sanitized` は両方当たり 5、`body` のみ 5、
`body-sanitized` のみ 6、どちらも外れ 34。coverage は `body` 37 件、`body-sanitized` 17 件で、
17 件はすべて `body` の coverage に含まれる（`body-sanitized` のみは 0）。TF-IDF は 50 件
すべてで候補を返し、`body` の 37 件をすべて含む。

読み取れること: この条件・このサブセットでは、`body-sanitized` は `body` より Hit@1 が
わずかに高い（11 対 10）が、候補を返す入力は大幅に少ない（17 対 37）。TF-IDF が全指標で
最も高い。これは precision と coverage のトレードオフの 1 測定であり、どちらの本文規則が
一般に優れているかの主張ではない。`body` の値は #47 の V1 50 入力の記録（.20 / .74 / 13）
を再現しており、比較の body 側が同じ経路であることを確認している。

### 7.5 残る制約

50 入力は §7.4、100 入力と条件 B〜D は §7.6 に記録した。統計的有意性、100 入力全体を
代表する一般化は主張しない。製品既定の変更はこの比較の結果ではなく、2026-12-02 の
owner 指示による（§0）。候補集合が固定された後に qrels を読む順序は run の実装どお
りで、語の選択・調整には使っていない。

### 7.6 100 入力・条件 B〜D の追加比較（2026-12-02）

既存コーパス上で、100 入力マニフェスト（internal hash `802e5031…`）、seed 42、`K = 100`、
guest のみ。バイナリは commit `a674f2e` の `kaseifu-bench` 0.16.0、SHA-256 `b472369f…`。
`body` と `body-sanitized` は並行 guest worker の private root、TF-IDF は
この作業の `measure-20261202b` root で実行した。12 実行すべて evaluated 100、skip 0、
error 0、timeout 0。コーパス tree hash は A `37d8175d…`、B `871a66a2…`、C `fe9cb2f7…`、
D `05863b36…`。実行前の 100-sample gate は A〜D で ready、100/100 名前、100/100 本文、
0 reasons だった。

| 条件 | Arm | Hit@1 | CandHit@5 / @10 / @20 / @100 | Coverage | 候補なし |
|---|---|---:|---|---:|---:|
| A | `body` | .15 | .27 / .38 / .42 / .50 | .73 | 27 |
| A | `body-sanitized` | .14 | .17 / .17 / .19 / .19 | .27 | 73 |
| A | TF-IDF | .40 | .60 / .68 / .71 / .84 | 1.00 | 0 |
| B | `body` | .16 | .30 / .39 / .41 / .49 | .73 | 27 |
| B | `body-sanitized` | .12 | .17 / .17 / .18 / .19 | .27 | 73 |
| B | TF-IDF | .40 | .60 / .68 / .71 / .84 | 1.00 | 0 |
| C | `body` | .17 | .28 / .34 / .34 / .45 | .73 | 27 |
| C | `body-sanitized` | .13 | .17 / .17 / .18 / .19 | .27 | 73 |
| C | TF-IDF | .40 | .60 / .68 / .71 / .84 | 1.00 | 0 |
| D | `body` | .17 | .27 / .34 / .38 / .44 | .73 | 27 |
| D | `body-sanitized` | .14 | .17 / .18 / .18 / .19 | .27 | 73 |
| D | TF-IDF | .40 | .60 / .68 / .71 / .84 | 1.00 | 0 |

入力ごとの当たり（both / `body` のみ / sanitized のみ / どちらも外れ）は A 7/8/7/78、
B 8/8/4/80、C 6/11/7/76、D 5/12/9/74。coverage は全条件で `body` 73、
`body-sanitized` 27、両方 27、`body` のみ 46、sanitized のみ 0、どちらもなし 27。
つまり sanitized の coverage は全条件で `body` の真部分集合だった。TF-IDF は全 100 入力を
被覆し、`body` の 73 入力をすべて含む。body 系の coverage はファイル名・配置で変わらない。
Hit@1 の 0.02〜0.03 の差は index/run の変動と分離していないので、配置効果とは主張しない。
TF-IDF の Hit@1 .40 と Candidate Hit@5/10/20/100 .60/.68/.71/.84 は A〜D で同一で、
以前の full-corpus の行を再現した。実行後の `verify-scatter` は A〜D 各 528,155 件で
missing/size/digest/mtime/filename の不一致 0、extra 0 だった。

## 8. #51 の受け入れ基準と状態

| # | 基準 | 状態 |
|---|---|---|
| 1 | 規則がマークアップ・ストップワード・Unicode・重み/選択・上限/順序について記録され、各問いが決定または理由付き保留 | **満たす**（§3、§4） |
| 2 | 別の benchmark 語源／変種として実装され、V1 と製品既定が利用可能かつ不変 | **満たす**（`body-sanitized`。`body` と `metadata` は選択可能なまま。既定は 2026-12-02 に §0 のとおり変わった） |
| 3 | 製品既定はファイル名・メタデータ語のまま | **2026-12-02 に owner 指示で撤回**。製品既定は本文優先＋フォールバック（§0） |
| 4 | 句読点・`<TEXT>` 内タグ・一般語・非 ASCII・混在スクリプトの期待語と順序をテストで固定 | **満たす**（§6.1、§6.2。テストは製品側の `src/discovery/query_terms.rs` に移した） |
| 5 | 同じ入力 2 回で同じ語・同じ順序、20 語を超えない | **満たす**（各フィクスチャで 2 回呼び比較、上限テスト） |
| 6 | 20 語未満のときの挙動がテストされ、ファイル名/メタデータ語にフォールバックしない | **満たす**（§6.3、§6.4、§6.6。空本文は検索を呼ばず `Prediction::default()`）。ただし製品経路は本文が語を返さないときだけフォールバックする（§0） |
| 7 | 3 変種を同じ凍結サブセット・同じ入力 ID・コーパス・索引・seed・候補上限・ランキングで比較し、語規則だけが違う | **満たす（2026-12-02 測定）**（§7.4、追加の 100 入力/B〜D は §7.6。設定は §7.2 のまま） |
| 8 | 候補凍結後に qrels を読み、採点だけに使う | **満たす（2026-12-02 測定）**（run は候補リストを凍結してから採点する。語の選択・調整には使っていない） |
| 9 | 集約指標と明示的な分母で報告し、doc ID・本文・qrels 行・候補リスト・payload・資格情報・私的パスを出さない | **満たす（2026-12-02 測定）**（§7.4 と §7.6 は集約値と分母のみ。個別文書は出していない） |
| 10 | 比較が未完了・未レビューなら製品既定を変えない | **満たす**（比較は 2026-12-02 に §7 で完了した。既定の変更はその結果ではなく owner の指示による） |

## 9. やらないこと

- ランキング・閾値・係数・文書スコアの変更（語源の変更は 2026-12-02 の owner 指示で
  実施済み、§0）。
- `--discovery-terms body`（#47 の V1）の規則・語順の変更（レポートの情報源・制約行
  は「本文のみ、フォールバックなし」と述べるためだけに更新した）。
- crate 依存の追加（`unicode-normalization` 以外の Unicode 依存を入れない）。
- レポート形状の変更（フィールド追加・削除・名前変更）。
- guest の再 scatter・再索引・VM 変更・データ移動。
- qrels・topics・judgment を使った語の選択や調整。
- TREC 本文・qrels・実ユーザーパスをリポジトリに置くこと。
