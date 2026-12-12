# テキストの文字コード（Shift_JIS など）を読む（#65）

Last updated: 2026-12-12. Status: **実装済み**。関連: #63（文書本文の入口）、#42
（形式の決定）、#55 / #62（本文語の規則）。

## 0. この文書の位置づけ

対象は `repo_policy::extract_text` が返すテキストの**文字コードの決定**だけ。語の
規則（#51 / #55 / #62）と形式の追加（#63）は変えない。

## 1. 変更前の挙動（オーナー計測、隔離した索引付きボリューム）

| 場面 | 結果 |
|---|---|
| UTF-8（対照）`会社` | 2 / 2 |
| Shift_JIS だけのフォルダ `会社` | 0 / 2（索引に本文が無い）|
| 混在（対象 Shift_JIS・兄弟 UTF-8）| 1 / 2 |
| `kaseifu discover`（Shift_JIS の対象、現行）| Spotlight 候補 0 件（prior のみ）|
| `extract_text` | Shift_JIS は `NotUtf8`、UTF-8 は 25 文字 |

読み方: **ポリシーの `match_text_contains` は黙って不一致**（ルールを書いたのに
何も起きない）。Discovery の改善は**混在フォルダに限られる** — 全部 Shift_JIS の
フォルダは索引側に本文が無いので、デコードしても候補は増えない。

## 2. 決定

**デコードを入れる。** 失敗は今どおり降格（`TextRefusal`）。

- 依存: `encoding_rs`（**既に reqwest 経由でビルド済み**なので新しいクレートが
  増えない）と `chardetng` 1.0.0（ソース 57 KB、依存ゼロ、MIT OR Apache-2.0）。
- 採らなかった案:
  - *BOM だけ対応*: Shift_JIS / EUC-JP は BOM を持たないので、直したい場面
    （ポリシーの黙った不一致）が直らない。
  - *chardetng の推定をそのまま使う*: windows-1252 を返すと**どんなバイト列でも
    テキストになる**。誤って本文と認める方が、降格より悪い。
  - *ISO-2022-JP も許可*: 状態を持つエスケープ列で、推定を外すと全文が文字化け
    する。今回は許可リストに入れない。
- 採用した順序:
  1. **BOM 優先**（UTF-8 / UTF-16LE / UTF-16BE）。UTF-32 の BOM は UTF-16 として
     読まずに拒否する（NUL だらけの本文を作らないため）。
  2. 正しい UTF-8 はそのまま（BOM は本文から外す）。
  3. NUL を含むならバイナリ（`Binary`）。
  4. それ以外は `chardetng` で推定し、**Shift_JIS か EUC-JP のときだけ**採用。
  5. デコード結果の制御文字（タブ・改行・復帰以外）が 10% を超えたら `Binary`。

## 3. 実装

- `src/repo_policy/decoding.rs`（`decode_text`）を追加し、`read_plain_text` の
  `String::from_utf8(...).map_err(NotUtf8)` を置き換えた。
- `TextRefusal::Binary` を追加（`NotUtf8` は「UTF-8 でも、確信を持てるレガシー
  エンコーディングでもない」の意味に広がった）。
- 文書形式（#63 の importer 経路）は importer が返す `\Uxxxx` を復号するので、
  この変更の対象外。

## 4. 検証

- 単体（`repo_policy::decoding` 7 件）: UTF-8 / BOM 除去、Shift_JIS、EUC-JP、
  UTF-16LE・BE、UTF-32 BOM の拒否、バイナリ（PNG 署名・任意バイト列）、
  windows-1252 推定の拒否、制御文字のしきい値。フィクスチャは `iconv` で作った
  合成バイト列。
- 統合（`tests/v143_legacy_encoding_test.rs` 3 件）: Shift_JIS の本文が
  `extract_text` で読め、Discovery の語が UTF-8 版と一致する。ポリシーの
  `match_text_contains` が Shift_JIS に一致する。バイナリは `Binary` で拒否。
- 製品経路（隔離ボリューム、2026-12-12 実測）: 索引に本文が載るのは UTF-8 の
  3 / 4 文書だけ（Shift_JIS の 1 件は載らない。オーナーの計測と同じ）。
  Shift_JIS の対象で `discover` は候補 2 ディレクトリ（`archive` 1 件、
  `utf8only` 2 件）を返した。変更前は 0 件（prior のみ）。
- `bash scripts/quality_check.sh`: OVERALL PASS（1449 passed / 0 failed、
  最大 CC 15、CC≥16 は 0）。

## 5. 範囲と限界

- **Discovery の改善は混在フォルダに限られる。** 全部 Shift_JIS のフォルダは
  索引側に本文が無いので、対象をデコードしても候補は増えない（オーナー計測の
  0 / 2）。この事実は `documents/reference/discovery.md` にも書いた。
- 対応するレガシーエンコーディングは Shift_JIS と EUC-JP だけ。西欧の
  シングルバイト（Latin-1 など）は**意図的に拒否**する（推定が外れると
  どんなバイト列も本文になるため）。
- ポリシーの `match_text_contains` の挙動が変わる（非 UTF-8 のファイルに
  一致するようになる）。`CHANGELOG.md`、`documents/reference/safety.md`、
  `documents/reference/discovery.md` に明記した。
