# 本文（body）テキストの非アスキー対応の提案

Last updated: 2026-12-10. Status: **実装済み**（R1〜R4。実装記録と未決 1 件は §9）

対象は **ファイル本文から作る検索語（body query terms）だけ**。help・レポート表示・パス・
ポリシーの照合は含めない。関連 issue: #55（未決）、#51（現行規則の決定元）。

## 0. この改訂で変わったこと（前版からの差分）

前版は「非空白言語を文字バイグラムにする」案だった。**Spotlight を実測した結果、この案は撤回する。**

- 実測: 索引は語単位で作られ、一致するのは語の**先頭からの接頭辞**だけ。語の途中から始まる
  2 文字の組（`東京都` に対する `京都`、`コーヒー` に対する `ーヒ`）は一致しない。
- したがってバイグラムを検索語にすると、`src/discovery/similarity.rs` が作る
  `terms.join(" ")` の AND クエリは候補 0 件になる（実測で 0 件）。
- 残る規則は「文字種の境界で切り、Han / Katakana / Latin / 数字の run をそのまま語にする」。
- 新しい論点: `mdfind` は語を AND するため、**語数**が候補集合を決める。バイグラムの代わりに
  「CJK 本文の語数上限」を提案に加える。

## 1. 測定環境（先に読む）

この Mac の Spotlight 索引は実質空で、ホーム配下は索引されていない。

```text
$ mdfind "kMDItemFSName == '*.md'" | wc -l                 → 0    （機械全体）
$ mdfind -onlyin /Users "kMDItemFSName == '*.md'" | wc -l  → 0
$ mdfind -onlyin /Applications "kind:application" | wc -l  → 1
$ mdutil -s /                                              → Indexing enabled
```

索引が「有効」と表示されていてもホーム配下は載っていないため、実データでは測定できない。
**隔離した索引付きボリューム**を作って測った（手順は付録 A）。

- 200 MB の APFS スパースディスクイメージを作り、マウントして `mdutil -i on` で索引を有効化
  （ディスクイメージは既定で索引対象外）。
- 本文だけの `.txt` を置いて `mdimport -i`、`mdfind` で索引が載るまでポーリング。
- 測定後にアンマウントして削除。

コーパスは自作の短文のみ。私的な本文・パスは使っていない。

**副産物（この提案の範囲外）**: kaseifu の本文検索は `mdfind` なので、この Mac では
ホーム配下のファイルに対して現状そもそも候補が出ない。索引の状態は別 issue で扱う。

## 2. 測った Spotlight の挙動

観測から言える一致規則:

1. 索引側・クエリ側の両方が**語に分割**される。
2. 一致するのは**語の先頭からの接頭辞**。語の途中から始まる断片は一致しない。
3. 空白で区切った複数の語は **AND**。
4. 索引側とクエリ側の分割が食い違うと、本文にその文字列があっても一致しない（Thai で観測）。

語分割の内部規則（どの辞書か）までは特定していない。`東京都` は索引側で `東京` と `都` に
分かれたらしく、`東京`（接頭辞）も `都`（2 番目の語）も一致し、`京都`（語の途中）は一致しない。

### 表 1: 語の途中か、語の先頭か（1 ファイル 1 語のコーパス）

| クエリ | 索引側の本文 | 一致 |
|---|---|---|
| `京` | `京都` | する |
| `京` | `東京` / `東京都` / `東京都庁` | しない |
| `京都` | `東京都` | **しない** |
| `東京` | `東京都` / `東京都庁` | する |
| `東京都` | `東京都庁` | する |
| `都庁` | `東京都庁` | する |
| `東京都庁` | `東京都庁舎` | する |
| `庁舎` | `東京都庁舎` | **しない** |
| `コー` | `コーヒー` | する |
| `ーヒ` / `ヒー` | `コーヒー` | **しない** |
| `かん` | `かんたん` | する |
| `たん` | `かんたん` | **しない** |
| `ภาษา` | `ภาษาไทย` | する |
| `ไทย` / `ภาษาไทย` | `ภาษาไทย` | **しない**（本文そのものがあるのに不一致） |

太字が前版のバイグラム案を否定する部分。バイグラムは語の途中から始まることが多く、
その場合は索引側に存在しない語になる。

### 表 2: AND の効き方（target + 同じフォルダの兄弟 3 件）

コーパス:

```text
target.txt   東京都に住んでいます。東京の会社に通っています。週末はコーヒーを飲みます。
sibling1.txt 東京の会社に通っています。東京都の天気は晴れです。
sibling2.txt 大阪の会社に通っています。コーヒーが好きです。
sibling3.txt tokyo office weekly report about coffee
```

| クエリ | 一致したファイル |
|---|---|
| `東京` | target, sibling1 |
| `会社` | target, sibling1, sibling2 |
| `コーヒー` | target, sibling2 |
| `東京都` | target, sibling1 |
| `京都` | なし |
| `週末` | target |
| `に` / `の` | 3 件すべて（助詞は絞り込みに寄与しない） |
| `東京 会社` | target, sibling1 |
| `東京 コーヒー` | target |
| `東京 会社 コーヒー` | target |
| `東京 会社 に` | target, sibling1 |
| 現行規則のクエリ（run 3 語を AND） | **target だけ** |
| 前版のバイグラム 7 語（`東京 京都 会社 週末 コー ーヒ ヒー`） | **0 件** |
| バイグラムのうち語頭になるものだけ（`東京 会社 週末 コー`） | target |

- `||` を空白なしで並べた OR 記法（`東京 || 会社`）は、この形では一致 0 件で使えなかった。
- mdfind の結果順は関連度順ではないため、語を減らしすぎると候補が広がりすぎて
  ヒット上限で関連文書が落ちる危険がある。上限との関係は未校正（表 2 のコーパスは 4 件）。

## 3. 現行規則の評価

現行規則（英数字以外はすべて区切り）では、上の target の本文は 3 語になる。

```text
東京都に住んでいます / 東京の会社に通っています / 週末はコーヒーを飲みます
```

この 3 語を AND で投げると **target だけ**が返る。sibling1 は `東京`・`会社`・`東京都` を
共有しているのに、`住んでいます`・`週末`・`飲みます` を持たないため落ちる。

つまり厳しさの原因は**分割規則ではなく語数**（AND の連鎖）にある。1 つの run でも、
Spotlight 側が内部で語に分けて AND するため、実質は「本文の全語を含む文書」になる。

## 4. 改訂案

### R1. 分割: 文字種の境界で切る

本文を文字種（Han / Hiragana / Katakana / Latin / 数字）の連続に切り、run を得る。
NFKC・小文字化は現行のまま。

### R2. Han / Katakana / Latin / 数字の run は、そのまま 1 語

**run をさらにバイグラムへ割らない。** 表 1 のとおり、語の途中から始まる語は一致しない。
run 全体は Spotlight 側で語に再分割され、各語の接頭辞として一致する（表 2 の
`東京都 東京 会社 週末 飲み コーヒー` が target に一致）。

### R3. Hiragana だけの run は語にしない

助詞・助動詞・送り仮名が集まるため（表 2 の `に` `の` は全件に一致し、絞り込みに寄与しない）。
代償として、かなだけの内容語（`かんたん`）は語から落ちる。この制限は文書に明記する。
`通っています` の `通っ`、`飲みます` の `飲み` のように、Han を含む語は Han の run が残る。

### R4. CJK の run を含む本文では、語数を 3 に制限する

AND の連鎖が候補集合を決めるため（表 2: 2 語で 2 件、3 語で 1 件）。並び順は現行どおり
回数降順 → コードポイント順で、上位 3 語を残す。Latin だけの本文は現行の 20 語のまま。

### R5. Thai は今回の規則に含めない

索引側は `ภาษาไทย` を 1 語として持ち、クエリ側は分割するため、本文そのものを投げても
一致しない（表 1）。規則を作るには索引側の分割に合わせる必要があり、別 issue とする。

## 5. 受け入れ条件（BDD）

- **Given** 本文 `東京都に住んでいます。東京の会社に通っています。`
  **When** 検索語を作る **Then** `会社`, `住`, `東京`（回数はすべて 1、コードポイント順で
  上位 3 語）。文全体は語にならず、`京都` も語にならない。`住` は `住んでいます` の
  Han 1 文字で、`駅` や `飲みます` の `飲` と同じ扱い。`東京都` と `通` は同じ 1 回でも
  コードポイント順で 4 番目以降になり、R4 の上限で落ちる（§9 の決定）。
- **Given** 既存フィクスチャ `東京都庁 東京都庁 東京` **Then** `東京都庁`（2 回）, `東京`（1 回）の 2 語。
- **Given** 本文 `café ōsaka 東京ファイル` **Then** run は `café`, `ōsaka`, `東京`, `ファイル` の 4 つで、
  R4 の上限により語は `café`, `ōsaka`, `ファイル` の 3 つ（`東京` は落ちる。回数が同じなので
  コードポイント順で切られる）。
- **Given** 本文 `駅` **Then** `駅` 1 語。
- **Given** Hiragana だけの run（`は`, `かんたん`）**Then** 語にならない。
- **Given** Han の run が 1 文字（`飲みます` の `飲`）**Then** その 1 文字が語になる。
- **Given** 4 語以上の Han / Katakana を含む本文 **Then** 回数順 → コードポイント順で 3 語に切り詰める。
- **Given** 英語・アクセント付き・全角（`Ｆｕｌｌ` → `full`）だけの本文 **Then** 語も順序も変わらず、上限は 20 のまま。
- **Given** Shift_JIS の `.txt` **Then** 現行どおり本文を使わず降格し、そのことをテストで固定する。
- **Given** 実測コーパス相当の日本語本文 **Then** 生成した語で `mdfind` の AND クエリが 0 件にならないことを
  手動で確認し、結果を issue に記録する（自動テストには索引を要求しない）。

## 6. 影響範囲とコスト

- 変更は `src/discovery/query_terms.rs` の分割関数と上限、そのテスト。新規依存なし。
- ASCII の本文の結果は不変（英語・アクセント付き・全角のフィクスチャで固定）。
- 既存フィクスチャ `a script without spaces stays one token` は更新対象（これが提案の目的）。
- ポリシーの `match_text_contains` は分割ではなく部分文字列一致なので、この提案では変えない。
- 複雑度ゲート（CC 16 以上を作らない）と `bash scripts/quality_check.sh` の OVERALL PASS を完了条件にする。

## 7. やらないこと

- 文字バイグラム（実測で一致しないため撤回）。
- 辞書分割・形態素解析・モデルによる分割（新規依存）。
- 漢字→かなの読み、翻字、言語別の停止語リスト。
- Shift_JIS / CP932 のデコーダ。
- Thai の規則（R5）。
- PDF・画像など本文以外の形式（#42）。

## 8. 判断してほしいこと（1 問）

**R1〜R4 を採用し、CJK 本文の語数上限を 3 にするか。**

- 推奨: 採用する。表 2 のとおり、語数を絞らないと兄弟文書が候補に入らない。
- 上限を 3 より小さくする（2 以下）と候補は広がるが、mdfind の結果順が関連度順でないため
  ヒット上限で関連文書が落ちる危険が増える。この関係は未校正。
- 採用する場合は「R1–R4 で進めて」と返してください。R4 を外す場合は「R1–R3 のみ」と返してください。

## 付録 A: 測定手順

```bash
# 索引付きの隔離ボリューム（ディスクイメージは既定で索引対象外）
IMG="$HOME/kaseifu-spot-test.sparseimage"
hdiutil create -size 200m -fs APFS -volname KASEIFUSPOT -type SPARSE -quiet "$IMG"
hdiutil attach "$IMG" -nobrowse -noautoopen
mdutil -s /Volumes/KASEIFUSPOT          # → Indexing disabled
mdutil -i on /Volumes/KASEIFUSPOT
mdutil -s /Volumes/KASEIFUSPOT          # → Indexing enabled

# コーパスを置いて索引に載せる（載るまで mdfind でポーリング）
mdimport -i /Volumes/KASEIFUSPOT/lab
mdfind -onlyin /Volumes/KASEIFUSPOT/lab "京都"

# 測定後
hdiutil detach /Volumes/KASEIFUSPOT
rm -f "$IMG"
```

表 1・表 2 は、上記ボリュームに自作の `.txt` を置いて得た結果をそのまま転記した。

## 9. 実装記録（2026-12-10）

R1〜R4 を実装した。変更は `src/discovery/query_terms.rs` の `body_runs`（旧
`normalize_and_tokenize`）、`sanitized_body_terms`、`top_terms`（上限を引数に）と、
新しい定数 `CJK_BODY_QUERY_TERM_LIMIT = 3`（`src/discovery/mod.rs` から再
export）。旧来の未サンタイズ規則（`benchmark::systems::spotlight_query`）は 20 語
のまま。

- 英数字（Latin・数字・その他の英数字スクリプト）は **1 クラス**にした。
  `report2026` は今日 1 語であり、この分割で ASCII 本文の語が変わらないため。
- `ー`（長時間音記号）と `々`（踊り字）は**前の run を延ばす**。語頭になれない
  文字が単独の語（`らーめん` の `ー`）にならないようにするため。
- テスト: `the_body_splits_at_script_boundaries`、
  `the_prolonged_sound_mark_and_iteration_mark_join_their_run`、
  `the_worked_examples_of_the_non_ascii_rule`、`a_cjk_body_caps_at_three_terms`、
  `an_ascii_body_keeps_its_terms_and_order`。旧フィクスチャ
  `a script without spaces stays one token` は
  `a Han run is one term, however long (no character bigrams)` に改名（期待する語は
  同じ）。
- 参照文書は `documents/reference/discovery.md` と両方の
  `skills/kaseifu/SKILL.md` を更新した。

### 未決: §5 の最初の受け入れ行

本文 `東京都に住んでいます。東京の会社に通っています。` の語を `会社`, `東京`,
`東京都` とする行は、R1〜R3 では満たせない。`住` と `通` も各 1 回の Han 1 文字の
run であり、`駅` や `飲みます` の `飲` を語にする同じ規則がそれらも語にする（実装
の出力は `会社`, `住`, `東京`）。落とすには辞書分割か送り仮名の解釈が要り、§7 で
除外している。

**決定（2026-12-10）**: 規則の出力を正とし、§5 のこの行を `会社`, `住`, `東京` に
直した。理由は 3 つ。

1. Han 1 文字は語の接頭辞として一致する（`京` → `京都`、`かん` → `かんたん` を
   実測済み）。`住` も同じ形で `住んでいます` の語頭に当たる。落とすと
   `住んでいます` しか持たない文書を引けなくなる。
2. 動詞の語幹だけを落とす条件は、辞書か送り仮名の解釈を要求する。§7 で除外した
   依存と判断を、この 1 行のために例外として持ち込むことになる。
3. `駅`・`飲` を残す規則と同じ形なので、Han 1 文字 run に特別扱いが増えない。

上限 3 語に `東京都` と `通` が入らないのは、回数が同じときのコードポイント順で
4 番目以降になるため。語数を増やせば入るが、R4 の根拠（AND の厳しさ）と衝突する。

## 10. 実装後の測定（2026-12-10、ASCII と非アスキーを分けて）

**環境**: この Mac のホームは索引されていない（§1）ため、隔離した索引付き APFS ボリュームを使った。
`mdutil -i on` → `mdimport -i` → `mdfind` で載るのを確認し、クエリは `mdfind -onlyin <corpus>`。
コーパスは合成テキストのみ（ASCII 1 テーマ、日本語 2 テーマ。各テーマは target 1 + 兄弟 3）。

**語の生成**: 旧規則は変更前の仕様（NFKC・小文字化・非英数字で分割・英語停止語・20 語）を
そのまま適用した文字列。新規則は実装（`sanitized_body_terms`）の出力。ASCII 本文で両者が
一致することは下の表で確認した。

**指標**: 兄弟 3 件のうち何件が候補に入ったか（Hit@1 ではない）。

### 表 3: 語（旧 → 新）

| 本文 | 旧規則の語 | 新規則の語 |
|---|---|---|
| `harbour lantern harbour tide lantern harbour` | `harbour`, `lantern`, `tide` | 同じ（ASCII は不変） |
| `東京都に住んでいます。東京の会社に通っています。週末はコーヒーを飲みます。` | `東京都に住んでいます`, `東京の会社に通っています`, `週末はコーヒーを飲みます` | `コーヒー`, `会社`, `住` |
| `猫が好きです。猫の写真をたくさん撮りました。休日は公園を散歩します。` | `猫が好きです`, `猫の写真をたくさん撮りました`, `休日は公園を散歩します` | `猫`, `休日`, `公園` |

### 表 4: 兄弟が候補に入った数（3 件中）

| 本文 | 旧規則（AND） | 新規則（AND） | 新規則の語を OR にした形 |
|---|---|---|---|
| ASCII | 1 | 1 | 2 |
| 日本語 A | 0 | 0 | 3 |
| 日本語 B | 0 | 0 | 2 |

OR の形は `kMDItemTextContent == '語' || kMDItemTextContent == '語' || …`。各項の一致は
素の語クエリと同じ（接頭辞一致）で、同じコーパスで `東京` と `kMDItemTextContent == '東京'` が
同一の 3 件を返すことを確認した。裸の `東京 || 会社` は 0 件で、この形では使えない。

![Grouped bar chart of sibling documents retrieved out of three, for one ASCII body and two Japanese bodies, under the old AND query, the new AND query and an OR form of the new terms. ASCII 1, 1 and 2. Japanese A 0, 0 and 3. Japanese B 0, 0 and 2.](../../../assets/body-terms-ascii-vs-cjk.svg)

**結論**: 語の作り方は直った（run がそのまま語になり、文全体が 1 語で投げられない）。
しかし R4 の 3 語上限では、兄弟が候補に入らない（0/3）。原因は語数ではなく **AND そのもの**で、
対象文書の語を全部含む文書しか残らない。属性述語を OR で並べた形なら入る（3/3、2/3）。

**限界**: 8 文書・2 テーマの自作コーパスで、方向を示すのが目的。Hit@1 ではなく、TREC
（英語コーパス）ではこの変更の効果を測れない（ASCII 本文の語は不変）。

## 11. 決定と実装: CJK 本文のクエリを OR にする（2026-12-10）

R4 は「語数を減らせば候補が広がる」という前提だったが、表 4 はそれを否定している。同じ
3 語でも、AND なら 0/3、OR なら 3/3・2/3 になる。したがって次の変更候補は語数ではなく
**クエリの形**である。

owner の指示（2026-12-10）で**案 1 を採用**し、実装した。

- 本文が Han / Katakana の run を返したときだけ、`similarity::build_search_query` が
  `kMDItemTextContent == '<語>' || …` を組み立てる。ASCII 本文は現行の AND のまま。
- 語の出所（本文かファイル名・メタデータか）を検索まで運ぶようにした
  （`QueryTermSource` を `find_similar_files` / `scan_similar_files_with` に渡す）。
  ファイル名・メタデータの語は全フィールド検索なので、Content 述語にすると狭めすぎる。
- クエリ言語が読み違える語（英数字と `. - _ @ # +` 以外）が 1 つでもあるときは、
  語を黙って捨てずに従来の語クエリへ戻す。
- 画像は従来どおり `image_scoped_query` を先に使う。
- テスト: `a_japanese_body_ors_one_content_predicate_per_term`、
  `an_ascii_body_keeps_the_word_query`、
  `metadata_terms_keep_the_word_query_even_in_japanese`、
  `a_term_the_query_language_would_misread_keeps_the_word_query`、
  `an_image_target_keeps_its_scoped_query`（`src/discovery/similarity.rs`）。
- 語の規則（R1〜R4）と `CJK_BODY_QUERY_TERM_LIMIT = 3` は据え置き。上限は OR の
  項数になるので、今後下げる理由は「候補の広がりすぎ」になる。

end-to-end 確認（2026-12-10）: 隔離した索引付きボリューム入力 `inbox/note.txt`（本文は
表 3 の日本語 A）と同じ語を共有する兄弟 2 件を `topic-a/` に置き、`kaseifu discover` が
`/…/topic-a` を `evidence_count: 2` で候補に出すことを確認した。同じ 3 語を AND にした
`mdfind` は `note.txt` だけ（兄弟 0）、OR の述語形は `note.txt`・`osaka.txt`・`report.txt`
を返す。
