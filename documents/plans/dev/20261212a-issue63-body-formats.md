# 本文テキストの読み取り形式を広げる（#63）— 計画・測定・未決

Last updated: 2026-12-12. Status: **計画と測定まで。実装は未決 3 件（§6）の回答待ち。**

Issue: [#63](https://github.com/smapira/kaseifu/issues/63)。関連: #42（メディア形式を
入れない決定と再開条件）、#55 / #62（本文語の規則）、#51（現行の語規則）。

## 0. この文書の位置づけ

対象は **本文テキストの入口**だけ。Discovery が本文から検索語を作る経路
（`src/discovery/query_terms.rs`）と、ポリシーの `match_text_contains` が読む経路
（`src/repo_policy/mod.rs`）の両方が同じ入口 `extract_text` を使う。

この文書は測定記録と BDD・タスク分解まで。**実装はまだ無い。** 形式・上限・
画像の扱いという製品判断（§6）が未回答で、そこを推測で埋めると後から
「読めるはずの形式が読めない」「読むはずのない形式を読む」のどちらかになる。

測定は隔離した索引付き APFS ボリューム上で、合成テキストだけを使って行った。
利用者の文書、実パス、TREC 本文、認証情報は使っていない・載せていない。
再現手順は付録 A と `.github/skills/spotlight-body-query-measurement/SKILL.md`。

## 1. 現状（コードの事実）

| 場所 | 事実 |
|---|---|
| `repo_policy::extract_text` | `.txt` / `.md` / `.markdown` のみ、UTF-8、1 MiB。ほかは `UnsupportedFormat`（`MATCH_TEXT_EXTENSIONS`）|
| `discovery::query_terms` | 本文語が空ならファイル名・メタデータへ降格し、`QueryTermSource` に `name-and-metadata` を残す |
| `rename::document` | **別経路**。txt/md/pdf/html の先頭 32 KiB を読み、PDF は `(...)` / `<...>` の文字列だけを拾う。Discovery からは呼ばれていない |
| `Cargo.toml` | PDF・ZIP・inflate のクレートは無い。Unicode は `unicode-normalization` だけ |
| 画像 | 本文は読まない。`context::image_metadata` が EXIF 等の属性だけを見る |

> **再現手順の範囲**: `scripts/spotlight_body_probe.sh` は同じ形の 14 ファイルを
> 組み立てる（下表の 32 ファイル版より小さい）。傾向は同じで、2026-12-12 に
> このハーネスで再実行しても `mdls` は 4/4 null、`== 'zarnex'` は 7/14、
> 中国語の文全体は 0/14・バイグラム OR は 2/14、タイ語の全体は 0/14・
> `== 'สำนักงาน'` は 2/14・`== 'ประจำปี'` は 0/14、キリル `о` の有無で 1/14 同じ、
> だった。表の数値はより大きいコーパスのものなので、ハーネスの出力とは分母が違う。

## 2. 測定（2026-12-12、隔離ボリューム、コーパス 32 ファイル）

コーパスは `s63/`（9 ファイル）と `s62/`（23 ファイル）の 2 群。`s63` は形式ごとの
1 話題で、`inbox/ledger-report.pdf`（本文あり PDF）と `archive/` の
`ledger-draft.pdf`・`old-report.docx`・`meeting.docx`・`policy.html`・`plain.txt`・
`quillon-notes.txt`・`blank.pdf`（本文レイヤ無し）・`text-photo.png`（文字を描いた画像）。
語は全部その場で作った語（`zarnex` など）で、実在の文書の語ではない。

`scripts/spotlight_body_probe.sh` は同じ測定を 14 ファイルの小さいコーパスで
再現する（2026-12-12 の実測: mdls は 4 / 4 が `(null)`、`== 'zarnex'` は 7 / 14、
漢字だけの中国語は 0〜1 / 14 → バイグラム OR 2 / 14、タイ語は 0 / 14 → 2 / 14）。

### 2.1 索引は形式ごとに本文を持つか

`mdfind -onlyin <corpus> "kMDItemTextContent == 'zarnex'"` の結果は **8 件 / 32**。
内訳は、本文にその語を含む 8 ファイル全部（`ledger-report.pdf`、`ledger-draft.pdf`、
`old-report.docx`、`policy.html`、`plain.txt`、`quillon-notes.txt`、`s62/en/target.txt`、
`s62/en/note.txt`）で、含まない 24 ファイルは 0 件。

つまり **PDF（テキスト層あり）・DOCX・HTML の本文は索引に載っていて、語で正確に
引ける**。載らないのは、本文レイヤの無い PDF と、文字を描いた PNG。

| 形式 | 本文にその語を含むファイル | ヒット |
|---|---|---|
| `.txt` | 4 | 4 / 4 |
| `.pdf`（テキスト層あり）| 2 | 2 / 2 |
| `.docx` | 1（もう 1 件は語を含まない）| 1 / 1（含まない方は 0）|
| `.html` | 1 | 1 / 1 |
| `.pdf`（本文レイヤ無し）| 0 | 0 |
| `.png`（文字を描いた画像）| 0（見た目は文字でもテキスト層が無い）| 0 |

索引の本文は「文字として埋め込まれたテキスト」に限られる。画像の上の文字は
それに当たらない（2.6）。

### 2.2 `mdls` では本文を読み戻せない（案 A は成立しない）

`mdls -name kMDItemTextContent` は **9 件 / 9 件が `(null)`**。索引に入っていて
`kMDItemTextContent` クエリで引ける `plain.txt` でも `(null)`。

理由は importer の出力にある。`mdimport -t -d3 <file>` は属性一覧に
`kMDItemTextContent = "zarnex quillon brimfast ledger report"` を出す
（RichText.mdimporter）。つまり本文は **索引の中にしか無く、保存属性としては
読み戻せない**。

- したがって「Spotlight に聞く（`mdls`）」という案は、索引の有無に関係なく本文を
  返さない。所要時間を測る意味も無い（実測 0.04 s で `(null)`）。

### 2.3 importer をその場で走らせる（案 A'）

`mdimport -t -d3 <file>` は **未索引のファイルでも**本文を返す。

| 形式 | 出力 | 所要（プロセス起動込み）| plugIn |
|---|---|---|---|
| `.pdf` | `zarnex quillon brimfast ledger report audit` | 0.03 s（1 例）/ 0.99〜1.03 s（繰り返し）| PDF.mdimporter |
| `.docx` | `zarnex quillon brimfast ledger report archive` | 0.85 / 0.83 / 0.82 s | Office.mdimporter |
| `.html` | `zarnex\n\nquillon ledger policy brimfast` | 0.93 / 0.82 / 0.81 s | RichText.mdimporter |
| `.rtf` | `zarnex quillon brimfast ledger report rtf` | ― | RichText.mdimporter |
| `.png`（文字入り）| `(null)` | ― | Image.mdimporter |

- 出力は `\Uxxxx` エスケープを含む属性ダンプなので、本文の取り出しと復号が要る。
- usage に「test-import … not send the results to the Spotlight index」とあり、
  索引は書き換えない。
- 1 ファイルあたり 0.8〜1.0 s。Discovery は 1 入力につき 1 回だけ本文を読むので、
  `organize` が N ファイルを扱うと **+N 秒**。PTY の期限（30 s）に触るのは
  1 回の入力が 1 s 増える場合ではなく、多数入力のとき。

### 2.4 自前パース（案 B）の実力

- 既存の `rename::document::extract_signals(DocumentKind::Pdf, ..)` は、
  `cupsfilter` が作る通常の PDF（FlateDecode）で **本文 0 語**。返る 12 個の
  `T:` 信号は圧縮バイトの復号ノイズで、`zarnex` も `quillon` も含まない。
  非圧縮の手書き PDF（`tests/v101_pdf_excerpt_quality_test.rs` の合成 PDF 形）では動く。
- `.docx` は ZIP。`Cargo.toml` に ZIP も inflate も無い。
- `.html` は `rename::document::blank_tags` が既にある（タグを空白に落とすだけ）。
- `.rtf` は制御語の除去が要る（未実装）。

### 2.5 `textutil`（macOS 標準）

| 形式 | 出力 | 所要 |
|---|---|---|
| `.docx` | `zarnex quillon brimfast ledger report archive` | 0.08 s |
| `.html` | `zarnex` / `quillon ledger policy brimfast` | 0.52 s |
| `.rtf` | 可 | ― |
| `.pdf` | 不可（`textutil` の対応形式外）| ― |

### 2.6 画像（Live Text）

文字を大きく描いた 900×300 の PNG を索引したが、`kMDItemTextContent` は
Image.mdimporter の出力でも `(null)`、索引でも 0 件。少なくともこの 1 例では、
**画像内文字は索引の本文にならない**。

### 2.7 製品経路での現状

| 入力 | `discover` の候補 | 由来 |
|---|---|---|
| `ledger-report.pdf` | 2 件（`s63/archive`、`s62/en`）| ファイル名の語（`report`、`ledger`）だけ |
| `old-report.docx` | 0 件（`--format json` は prior の 1 件のみ）| 本文もファイル名語も当たっていない |
| `policy.html` | 0 件 | 同上 |

PDF・DOCX・HTML は「**自分の**本文から語を作れない」だけで、兄弟側の索引には
載っている（2.1）。したがって #63 の受け入れ（兄弟が候補に入る）は、入口を
広げれば満たせる見込みがある。ただし現行の `discover` はファイル名語でも
2 件返しているので、**受け入れテストのコーパスはファイル名と本文で語を
重ねない**こと（重ねると変更前から通ってしまい、何も測れない）。

## 3. 決定案（未承認・§6 の回答待ち）

### 3.1 抽出経路の比較

| 案 | PDF | DOCX | HTML | RTF | 依存 | 時間/ファイル | 決定性 |
|---|---|---|---|---|---|---|---|
| A `mdls` | 不可 | 不可 | 不可 | 不可 | なし | 0.04 s（本文は常に null）| ― |
| A' `mdimport -t -d3` | 可 | 可 | 可 | 可 | なし（標準ツール）| 0.8〜1.0 s | importer の版に依存 |
| B 自前 | 不可（inflate 無し）| 不可（ZIP 無し）| 可（既存 `blank_tags`）| 要実装 | クレート追加 | ms 台 | 決定的 |
| B' クレート追加 | pdf-extract 等 | zip + xml | 不要 | 不要 | 2〜3 クレート | ms 台 | 決定的 |
| C `/usr/bin/textutil` | 不可 | 可 | 可 | 可 | なし | 0.08〜0.52 s | 決定的に近い |

### 3.2 推奨（案 A'）とその理由

**推奨: A'（`mdimport -t -d3`）を主経路にし、`.txt`/`.md` は今の UTF-8 読みを残す。**

1. 索引と同じ抽出器を使うことになる。兄弟は索引側の importer が作った語で
   載っているので、**目標側の語と索引側の語が同じ規則で作られる**。これは
   #62 で測った「索引側とクエリ側の語分割が食い違う」問題を増やさない唯一の案。
2. 案 A は測定で不可能（2.2）。案 B は Flate 展開と ZIP が無く、実測でも
   通常の PDF から本文を取れない（2.4）。
3. 依存追加なし。`textutil` は PDF を扱えず、PDF だけ別経路にすると規則が 2 つになる。

**採用しない場合の代替**は B'（クレート追加）。そのときの最小構成は
PDF 用 1 つ（`pdf-extract` は依存木が大きい、`lopdf` + `flate2` は中）と
DOCX 用（`zip` + `quick-xml`）。フットプリントとライセンスの提示が要る。

A' を選ぶ場合に実装前に確かめること（未検証）:

- macOS の TCC（書類・デスクトップ・ダウンロードへのアクセス許可）が
  `mdimport` の子プロセスにもかかるか。開発機の `/tmp` では検証できていない。
- `mdimport -t` は usage に「索引へは送らない」とあるが、副作用が無いことを
  実装時にテストで確かめる（実行前後の索引件数）。

### 3.3 形式リストの推奨

| 段 | 形式 | 理由 |
|---|---|---|
| 残す | `.txt` `.md` `.markdown` | 現行。UTF-8 をそのまま読む（importer より速く、厳密）|
| 追加 | `.pdf` | テキスト層ありは索引でも引ける（2.1）。スキャンだけなら降格 |
| 追加 | `.docx` | 同上 |
| 追加 | `.html` `.htm` | 同上 |
| 追加 | `.rtf` | importer が本文を返す（2.3）|
| 保留 | `.pptx` `.xlsx` `.key` `.pages` `.odt` | importer の出力は取れるが見本が無い。形式ごとの「本文とは何か」を決めてから |
| 対象外 | 画像（OCR）| 2.6。製品の OCR は Vision を Swift ブリッジ越しに呼ぶ別経路で、費用が違う |
| 対象外 | 音声・動画 | #42 の決定どおり |

### 3.4 上限の推奨

| 対象 | 上限 | 根拠 |
|---|---|---|
| 平文（`.txt`/`.md`）| 1 MiB（現行 `MATCH_TEXT_MAX_BYTES`）| 変更しない |
| コンテナ形式の入力（PDF/DOCX 等）| 20 MiB | 10 MB 級の PDF でも本文は小さい。まずは入力を弾く |
| 抽出後の本文 | 1 MiB | 語を作るには十分。超えたら全文拒否（部分抽出しない）|
| 1 ファイルの抽出時間 | 15 s（importer の spawn に待ち上限）。当初 5 s にしたが、CI のコールド importer が 5 s を超えて 3 テストが落ちたため引き上げた | 実測はウォーム 0.03〜1.0 s、コールドは 5 s 超。超えたら拒否 |

### 3.5 ポリシー（`match_text_contains`）への影響

同じ入口なので、入口を広げると **ポリシーの部分一致も同じ形式に広がる**。
推奨は「広げる（Discovery と同一の入口を保つ）」＋文書に明記。片方だけ広げると
入口が 2 つになり、#42 が決めた「抽出の規則は 1 か所」が崩れる。

## 4. BDD シナリオ（受け入れ）

コーパスは合成のみ。ファイル名と本文で語を重ねない（2.7）。

1. **Given** テキスト層のある `ledger-report.pdf`（本文 `zarnex …`）**When**
   `discover --roots <corpus>` **Then** 本文語がクエリに載り、同じ語を含む
   `ledger-draft.pdf` と `old-report.docx` が `s63/archive` の候補に入る
   （測定は付録 A の手順で、分母つきで記録する）。
2. **Given** 同じ PDF **When** 本文を読む **Then** `QueryTermSource` は `body`。
3. **Given** 本文レイヤの無い `blank.pdf` **Then** `TextRefusal::Empty`（importer が
   本文を返さない）で降格し、語源は `name-and-metadata` のまま。OCR は対象外。
4. **Given** `old-report.docx` **Then** 見出しと本文の語がクエリに載る。
5. **Given** 画像だけの docx（本文テキスト無し）**Then** 降格（拒否理由は `Empty`）。
6. **Given** 入力 20 MiB 超の PDF **Then** 開く前に拒否（`TooLarge`）し、
   ファイル名・メタデータへ降格。
7. **Given** 抽出後 1 MiB 超の本文 **Then** 全文拒否（部分抽出で語を作らない）。
8. **Given** `policy` の `match_text_contains` が PDF を指す **Then** 本文の
   部分一致で一致する（文書に明記した場合のみ）。
9. **Given** 文字入りの PNG **Then** 現行どおり画像属性だけを根拠にし、本文語は
   作らない（対象外であることを `documents/reference/discovery.md` と
   `skills/kaseifu/SKILL.md` に書く）。
10. **Given** 同じファイルを 2 回読む **Then** 同じ語（importer の版が変われば
    変わり得ることを文書に書く）。

## 5. タスク分解（回答後に着手）

順序: **#63 を先に、#62 を後に**。両方とも `src/discovery/query_terms.rs` と
`similarity.rs` のクエリ形を触るので、同時に進めると同じ関数を取り合う。
#63 で語の入口が広がってから、#62 で言語ごとの語規則を載せる。

| # | タスク | 期待する振る舞い |
|---|---|---|
| T1 | 抽出の入口を形式で分ける（`extract_text` の内側）| `.txt`/`.md` は現行の UTF-8 読みのまま、追加形式は importer 経路。未知形式は今どおり `UnsupportedFormat` |
| T2 | importer 出力のパーサ（`kMDItemTextContent = "..."` と `\Uxxxx` 復号）| 改行・引用符・非 ASCII を含む本文でも語が壊れない。壊れた出力は拒否 |
| T3 | 形式ごとの上限（入力/本文/時間）| 上限ちょうどは通り、+1 は全文拒否。テストで境界を固定 |
| T4 | 拒否理由の追加（`TooLarge` の入力版、`Empty`、`Timeout`）| 降格しても語源とログに本文・語を出さない |
| T5 | `query_terms` の配線（新しい拒否を「本文語なし」として扱う）| 既存の降格と同じ結果。`QueryTermSource` の値は増やさない |
| T6 | `discover` の受け入れテスト（合成 PDF/DOCX/HTML をテスト内で生成）| §4 の 1〜3 を実行形で固定。ファイル名と本文の語を重ねない |
| T7 | `v101` の PDF 合成関数を共有ヘルパに寄せる（重複生成を避ける）| 既存テストの意味は変えない |
| T8 | 文書: `documents/reference/discovery.md`、`skills/kaseifu/SKILL.md`（2 ファイルはバイト一致）、`CHANGELOG.md` | 形式表・上限・画像の対象外・決定性の但し書き |

### 5.1 テストの形（A' を選んだ場合の注意）

A' はプロセスを起こすので、テストをそのまま実ファイル + `mdimport` にすると
macOS 依存で 1 ファイル 1 秒になる。分ける:

1. **パーサの単体テスト**: `mdimport -t -d3` の出力形（`kMDItemTextContent = "..."`、
   `\Uxxxx` エスケープ、改行入り）を文字列フィクスチャとして、復号と切り出しだけを
   固定する。プロセスを起こさないので全 OS で速い。
2. **配線のテスト**: 抽出器を trait（既存の `RuleText` と同じ発想）にして、
   テストでは偽の抽出器を差す。既存の `LocalRuleText` の形を踏襲する。
3. **実物の結合テスト**: `mdimport` があるときだけ実行（無ければ skip）。
   合成 PDF（`tests/v101_pdf_excerpt_quality_test.rs` の関数を共有）を一時ディレクトリに
   置き、本文語が出ることを 1 件だけ確認する。

B' を選ぶなら 1 と 3 は同じ形で、2 の偽抽出器は不要（すべてプロセス内）。

## 6. 未決（オーナーの判断が要る）

### D1 抽出経路

- 選択肢: **A'（importer をその場で）** / B'（クレート追加）/ C（`textutil` + PDF だけ別扱い）
- 推奨: A'（3.2）。根拠: 案 A は測定で不可、案 B は実測で本文 0 語、A' だけが
  「索引と同じ抽出器」を保証する。
- 選ぶと変わること: A' は 1 ファイル 0.8〜1.0 s と importer 版への依存を受け入れる。
  B' は依存とライセンスの審査が要るが ms 台で決定的。

### D2 形式リスト・上限・ポリシーへの波及

- 推奨: 3.3 の表（pdf/docx/html/rtf を追加、pptx/xlsx は保留）と 3.4 の上限、
  ポリシーにも広げて文書に明記（3.5）。
- 選ぶと変わること: 形式を絞るほど実装とテストは小さい。ポリシーに広げない場合は
  入口を 2 つに分ける（#42 の「1 か所」原則と衝突する）。

### D3 画像・OCR

- 推奨: 対象外。根拠: 索引の本文にならない（2.6）。製品の OCR は Vision 経由で
  費用が別。
- 選ぶと変わること: 対象外なら「画像は属性だけで判断する」現行の説明を
  維持・明記。対象にするなら OCR の費用・権限・失敗規則を別 issue で決める。

## 7. 制約

- 新しい関数の循環的複雑度は 16 未満（`scripts/quality_check.sh` の baseline gate）。
  §5 の T1〜T5 は 1 関数に詰めず、形式ごとの小さな関数に分ける。
- `src/skill/kaseifu/SKILL.md` と `.github/skills/kaseifu/SKILL.md` はバイト一致
  （`tests/v109_skill_distribution_test.rs`）。
- 本文・語・パスをレポート・JSON・journal・ログへ出さない（`QueryTerms` の `Debug`
  は語を出さない、という現行の契約を守る）。
- ローカルだけで完結。モデルへ本文を送らない。新規の外部呼び出しを足さない。

## 8. 範囲外

- 音声・動画の書き起こし（#42）。
- `pptx` / `xlsx` / `epub`（形式ごとの「本文とは何か」が未定）。
- OCR と Live Text。
- 索引の状態に依存する案（`mdls`）——測定で不可能と分かった。

## 9. 測定の限界

- 合成コーパス 32 ファイル、1 台の Mac、1 世代の索引。qrels は無い。
- importer は OS の版で変わり得る。同じファイルでも OS 更新後に語が変わる可能性を
  文書に書く（D1 の「決定性」は「同一 OS 内で決定的」の意味）。
- 画像は 1 例だけ（文字を描いた PNG）。Live Text の可否を一般化しない。
- 独立検証: 別のエージェントが別の索引・別コーパス（8 ファイル）で
  「`mdls` は 8/8 で null（索引されて検索できる txt でも null）」
  「PDF/DOCX/HTML の本文は索引され、空 PDF と文字入り PNG は索引されない」
  「Image.mdimporter の値は null」を再現した。importer の名前は
  txt/html = RichText、pdf = PDF、docx = Office。
- インポート直後の測定は信用しないこと（`spotlight-body-query-measurement`
  スキル §2 に、ヒット数が 2 回連続で同じになるまで待つ手順を追記した）。
- 0.8〜1.0 s は開発機の実測で、CPU・索引の混み具合で動く。

## 付録 A: 測定手順（再現用）

```bash
# 1. 隔離した索引付きボリューム（ディスクイメージは既定で索引対象外）
IMG="$TMPDIR/kaseifu-measure.sparseimage"
hdiutil create -size 200m -fs APFS -volname KASEIFUMEASURE -type SPARSE -quiet "$IMG"
hdiutil attach "$IMG" -nobrowse -noautoopen
mdutil -s /Volumes/KASEIFUMEASURE        # Transitioning の間は待つ
mdutil -i on /Volumes/KASEIFUMEASURE

# 2. 合成コーパス（本文はすべて架空の語）。PDF は cupsfilter、DOCX は textutil
cupsfilter -i text/plain -m application/pdf line.txt > ledger-report.pdf
textutil -convert docx -output old-report.docx line.txt

# 3. 索引とポーリング
mdimport -i /Volumes/KASEIFUMEASURE/corpus
mdfind -onlyin /Volumes/KASEIFUMEASURE/corpus "zarnex"

# 4. 形式ごとの読み取り経路を比べる
mdls -name kMDItemTextContent <file>          # 常に (null)
mdimport -t -d3 <file>                        # importer の生出力（
                                              #   kMDItemTextContent を含む）
textutil -convert txt -stdout <file>          # docx/html/rtf のみ

# 5. 後始末
hdiutil detach /Volumes/KASEIFUMEASURE
rm -f "$IMG"
```

同じ手順を 1 コマンドにまとめた `scripts/spotlight_body_probe.sh` を追加した
（コーパス・クエリ・後始末を含む）。

## 10. 決定（2026-12-12、オーナー回答）と実装

オーナーの回答は「`mdimport -t -d3` をその場で走らせ、返る `kMDItemTextContent` を
本文に使う。`mdls` は不可」だった（回答の見出しは「B を採用」だが、本文の指定は
本稿の案 A' = importer をその場で、であり、B（自前パーサ）とは別物。実装は
本文の指定に従った）。以下は採用した仕様と、採らなかった案の実測値。

### 10.1 採用しなかった案（実測値つき）

| 案 | 実測 | 採らなかった理由 |
|---|---|---|
| A `mdls -name kMDItemTextContent` | 9 / 9 が `(null)`。索引されて `kMDItemTextContent` クエリで引ける `plain.txt` でも `(null)`。所要 0.04 s | 本文が常に取れない。速さは無関係 |
| B 自前パーサ（既存 `rename::document`）| `cupsfilter` の通常 PDF（FlateDecode）で本文 0 語。返る 12 個の `T:` 信号は復号ノイズ。DOCX は ZIP で `Cargo.toml` に ZIP/inflate なし | 実際の PDF から本文が取れない。取れるようにするには展開器と ZIP のクレート追加が要る |
| C `textutil` 併用 | docx 0.08 s、html 0.52 s、**PDF 不可** | PDF だけ別経路になり、抽出規則が 2 つに分かれる |
| D 画像 OCR | 文字を描いた PNG の `kMDItemTextContent` は `(null)`、索引でも 0 / 1 | 索引の本文にならない。製品の OCR は Vision を Swift ブリッジ越しに呼ぶ別の費用体系 |

採った案 A'（`mdimport -t -d3`）の根拠は、**索引と同じ抽出器**になること。
兄弟は索引側の importer が作った語で載っているので、目標側の語と索引側の語が
同じ規則で作られる（#62 で測った「索引側とクエリ側の語分割の食い違い」を増やさない）。

### 10.2 実装した仕様

| 項目 | 実装 |
|---|---|
| 形式 | `.txt` / `.md` / `.markdown` は現行の UTF-8 読み。`.pdf` / `.docx` / `.html` / `.htm` / `.rtf` は importer。それ以外は `UnsupportedFormat`（名前で判定し、ファイルに触らない）|
| 入力上限 | `IMPORTER_INPUT_MAX_BYTES` = 20 MiB。メタデータで先に判定し、超えたら importer を起動しない |
| 本文上限 | `MATCH_TEXT_MAX_BYTES` = 1 MiB（既存）。超えたら全文拒否（部分抽出しない）|
| 時間 | `IMPORTER_TIMEOUT` = 15 s。超えたら子プロセスを `kill` して `wait` し、`TextRefusal::Timeout`。CI のコールド起動（初回 PDF/DOCX が 5 s 超）を受けて 5 s から引き上げた |
| 新しい拒否 | `ImporterUnavailable`（起動不可・想定外の出力）、`Timeout`。`Empty` は「本文なし」（スキャン PDF、画像だけの文書）|
| パース | `kMDItemTextContent = "..."` の行だけを取り、`\Uxxxx` を復号。閉じ引用符が無い・値が属性でない・行が無いは `ImporterUnavailable`（将来の macOS で壊れても降格するだけ）|
| 差し替え | `TextSource` trait（`read_plain` / `read_imported`）と `extract_text_with`。単体テストは偽の source でディスパッチ・上限・拒否を固定し、importer の実物に依存しない |
| ポリシー | 同じ入口なので `match_text_contains` も 4 形式に広がる（意図した変更。`documents/reference/discovery.md` と `safety.md` に明記）|

### 10.3 性能（オーナー指定の実測）

`organize` は 1 回 1 ファイルなので、1 ファイルあたりの増分がそのまま N ファイルの
増分になる。`discover`（同じ本文読みを通る）で、隔離 HOME・stdin 閉じで 3 回ずつ:

| 入力 | 実測 |
|---|---|
| `.txt`（UTF-8 読み）| 0.17 / 0.14 / 0.14 s |
| `.pdf`（importer）| 0.51 / 0.17 / 0.17 s |

- 冷えた 1 回目だけ +0.34 s、以後は +0.03 s。**キャッシュは入れない**。理由:
  `LocalRuleText` が 1 回の評価内で既にメモ化しており、複数ルールでも 1 回しか
  読まない。呼び出しは 1 ファイル単位なので、実行をまたぐキャッシュは永続化が
  必要になり、+0.03 s には見合わない。
- シェルから `mdimport -t -d3` を直接 3 回測ったときは 0.8〜1.0 s だった
  （§2.3）。製品から呼ぶと 0.17 s なので、差は計測条件（同時に走っていた他の
  測定、Python 経由の起動）とみられる。**製品経路の数値を採る。**

### 10.4 検証

- 単体（`repo_policy::importer`）: パーサ 4 件（正常・エスケープ・本文なし・
  想定外の形）と、ハングする子を 50 ms で打ち切る 1 件。
- 単体（`repo_policy`）: 形式表、ディスパッチ、拒否の通過、入力上限の境界
  （ちょうど 20 MiB は通り +1 は拒否し、importer を起動しない）。
- 統合 `tests/v142_document_body_text_test.rs` 8 件: 実 PDF の本文、Discovery の
  語、本文レイヤなし PDF の拒否、HTML、`textutil` で作った DOCX、ポリシーの
  PDF 一致、20 MiB 超の拒否、画像の非対応。`mdimport` / `textutil` が無いホストでは
  skip する。
- 全体: 1442 passed / 0 failed。
