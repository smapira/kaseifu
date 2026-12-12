---
name: homebrew-tap-formula-bump
description: routeflags/homebrew-tap の Formula（kaseifu / aicm）を新しい upstream リリースへ bump する手順。タグと sha256 の実測、Homebrew 7 での audit / style / livecheck / install / test、fast-forward push、upstream の Homebrew acceptance CI の実行と結果報告までを一貫して行う。新しいタグが切られたとき、Formula の url / sha256 を更新するとき、tap の受け入れ CI を回すときに使う。
---

# homebrew-tap の Formula bump

`routeflags/homebrew-tap` は 2 つの formula を持つ public tap。手順と落とし穴が formula ごとに違うので、必ず該当する節を読んでから動く。このスキルは kaseifu リポジトリの `.github/skills/` にあるが、tap は kaseifu と aicm の 2 formula を共有するので両方を扱う。

| formula |  upstream | 方式 | 版の上げ方 |
|---|---|---|---|
| `Formula/kaseifu.rb` | `smapira/kaseifu` | タグのソース tarball からソースビルド | `url` + `sha256` の 1 組 |
| `Formula/aicm.rb` | `routeflags/ai-citation-monitor` | GitHub Release の prebuilt バイナリ | 4 プラットフォーム分の `url` + `sha256` |

## 0. 順序を守る

**必ず upstream のタグ → tap の bump の順**。tap を先に進めると `url` が 404 になり、`brew install` が壊れる。依頼が「リリースした」で来ても、タグとアセットが実際に公開されているか最初に確認する。

## 1. 事実を自分で測る（推測値を使わない）

kaseifu:

```sh
git ls-remote --tags --refs https://github.com/smapira/kaseifu | sed 's#.*refs/tags/##' | sort -V | tail -3
git ls-remote --tags https://github.com/smapira/kaseifu | grep "vX.Y.Z"   # ^{} があれば annotated
curl -sSL -o /tmp/k.tgz https://github.com/smapira/kaseifu/archive/refs/tags/vX.Y.Z.tar.gz
shasum -a 256 /tmp/k.tgz
tar tzf /tmp/k.tgz | grep -E "^kaseifu-X\.Y\.Z/(LICENSE|Cargo\.(toml|lock)|build\.rs)$"
```

aicm:

```sh
gh release list --repo routeflags/ai-citation-monitor --limit 3
gh release view vX.Y.Z --repo routeflags/ai-citation-monitor --json assets -q '.assets[].name'
cd /tmp && gh release download vX.Y.Z --repo routeflags/ai-citation-monitor --pattern checksums.txt
curl -sSL -o /tmp/a.tgz https://github.com/routeflags/ai-citation-monitor/releases/download/vX.Y.Z/ai-citation-monitor_X.Y.Z_darwin_arm64.tar.gz
shasum -a 256 /tmp/a.tgz   # checksums.txt の darwin_arm64 行と一致すること
```

`checksums.txt` と Formula の 4 組を突き合わせる（取り違え検出）:

```sh
grep -E "url \"|sha256 \"" Formula/aicm.rb | sed 's/^ *//' | paste - - | python3 -c '
import sys, re, pathlib
pub = dict(reversed(l.split()) for l in pathlib.Path("/tmp/checksums.txt").read_text().splitlines())
bad = 0
for row in sys.stdin:
    m = re.search(r"url \"(\S+)\"\s+sha256 \"(\w+)\"", row)
    url, sha = m.group(1), m.group(2); name = url.rsplit("/", 1)[-1]
    if pub.get(name) != sha: bad += 1; print("MISMATCH", name)
print("ALL_MATCH" if not bad else "FAILED")
'
```

バイナリの挙動も実物で確認する（`tar xzf` して直接実行）。例: `aicm version` は `aicm X.Y.Z (tool_version …)` を返すが **`aicm --version` は unknown flag**。kaseifu は `kaseifu --version` が `kaseifu X.Y.Z`。

## 2. Formula を更新する

- kaseifu: `url` と `sha256` の 1 組。`depends_on`・`install`・`test` は触らない。
- aicm: 4 組（darwin_arm64 が基底、darwin_amd64 は `on_macos { on_intel }`、linux は `on_intel` / `on_arm`）。`livecheck` の代わりに置いてあるコメントの「verified: X.Y.Z」も更新する。
- `version` は url から導出されるので書かない。

## 3. ゲートを回す（Homebrew 7 の制約に注意）

- `brew audit <path>` は **無効**、`brew install <path>` / `brew livecheck <path>` も **拒否**される（`Homebrew requires formulae to be in a tap`）。必ず **名前ベース**で実行する。
- brew が見ている tap は `$(brew --repository)/Library/Taps/routeflags/homebrew-tap` の clone。作業 worktree とは別物なので、検証したいときは formula を一時コピーし、終わったら必ず戻す:

```sh
T="$(brew --repository)/Library/Taps/routeflags/homebrew-tap"
cp Formula/<f>.rb "$T/Formula/"
brew trust --formula routeflags/tap/<f>          # 未 trust だと load を拒否される
brew audit --strict --new --online --os=all --arch=all routeflags/tap/<f>
brew style routeflags/tap/<f>
brew livecheck routeflags/tap/<f>                # 期待: `<f>: X.Y.Z ==> X.Y.Z`
brew install routeflags/tap/<f>                  # 既存版があれば brew upgrade routeflags/tap/<f>
brew test routeflags/tap/<f>
git -C "$T" checkout -- Formula/<f>.rb           # 後片付け（clone を clean に戻す）
git -C "$T" status --short                       # 空であること
```

- 実体の版を確認する。**PATH の shadowing に注意**: `which -a <bin>` で候補を全部見て、Cellar のバイナリ（`/opt/homebrew/Cellar/<f>/X.Y.Z/bin/<bin>`）が正しい版を返すことを確かめる。過去に古い `go install` 版が PATH で勝っていた例がある。

## 4. commit と push

- 1 行目は `Bump <formula> to vX.Y.Z`。本文に、実測した sha256、実行したゲートの結果、利用者に影響する upstream の変更（破壊的変更・設定ファイルの追加など）を書く。
- **fast-forward のみ**。`git fetch origin` して remote が先行していないか確認してから `git push origin main`。force-push と履歴書き換えは禁止。
- tap は public。内部メモ・plan ドキュメントは **コミットしない**（`~/Documents/kaseifu-handoffs/` 等リポジトリ外に置く）。秘密情報も書かない。

## 5. upstream の Homebrew acceptance を回す

```sh
gh workflow run "Homebrew acceptance" --repo smapira/kaseifu            # kaseifu
gh workflow run "Homebrew acceptance" --repo routeflags/ai-citation-monitor  # aicm
gh run list --repo <owner>/<repo> --workflow "Homebrew acceptance" --limit 1
gh run watch <run-id> --repo <owner>/<repo> --exit-status --interval 30
```

- 判定は `formula=X.Y.Z installed=X.Y.Z`（aicm 側は「バイナリが PATH 上の別実体でなく tap 由来か」も確認する step がある）。
- `The job was not acquired by Runner of type hosted even after multiple attempts` は **runner キャパシティ由来**でコードの問題ではない。`gh run rerun <run-id> --repo <owner>/<repo>` で再実行する。

## 6. 報告

commit ハッシュ、run id、`formula` / `installed` の値、実行したゲート、残タスク（issue のクローズ判断など）を、依頼してきたスレッドへ返す。

## 触らない・戻さない設定（理由つき）

kaseifu:

- `depends_on xcode: ["26.0", :build]` は必須。Swift bridge の `@Generable` マクロ plugin は Xcode.app 同梱で、Command Line Tools だけでは build が失敗する。
- `install` は `*std_cargo_args` のまま（`--locked` と 2 バイナリ install を兼ねる）。
- `test` の `kaseifu label` は状態 DB を作るが、`brew test` は `HOME` を staging に隔離するので実ユーザーには影響しない。`KASEIFU_KEY_SOURCE=env` / `KASEIFU_NO_COMPLETION_UPDATE=1` を外さない。
- `livecheck` ブロックは置かない（GitHub のタグ archive URL は既定の Git 戦略が追う）。

aicm:

- Windows は対象外（アセットはあるが tap に入れない）。
- `aicm --version` は存在しない。test は `aicm version` の 1 行目（`aicm X.Y.Z`）を見る。
- `livecheck` ブロックは置かない（release download URL も既定の Git 戦略でタグを追う）。

## 参考

- tap: `https://github.com/routeflags/homebrew-tap`（`README.md` に formula ごとの bump 手順と install/trust 手順がある）
- 直近の bump: `cf99c45`（aicm v0.4.0）、`2634815`（kaseifu v0.16.0）
