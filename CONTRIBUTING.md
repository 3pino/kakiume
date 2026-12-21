# 開発

Kakiume の開発・リリースの手順です。利用の説明は [README.md](README.md) にあります。

構成は 3 つです（詳しくは [development/architecture.md](development/architecture.md)）。

| 場所 | 中身 |
| --- | --- |
| `core/` | 変換のコア（Rust）。C ABI（`include/kakiume.h`）でアダプタから呼ばれる。zenz（llama.cpp）は Cargo の feature `zenz`（既定） |
| `adapters/` | OS ごとのアダプタ（C++）。`windows/`（TSF）・`fcitx5/` |
| `tool/` | 学習履歴・ユーザー辞書・設定を編集するツール（Tauri 2 + Svelte 5）。3pino の共通パッケージ（design-system・ui-kit-web・app-kit-web）を使う |

版は 1 つで、IME 本体とツールを 1 つのインストーラー・`.deb` にまとめて出します。Android はありません。

## 動かす

```sh
cargo build --manifest-path core/Cargo.toml   # コア（zenz つき。CMake・libclang が要る。--no-default-features で推論なし）
cd tool && npm ci && npm run tauri:dev        # ツール（http://localhost:5185）
```

IME として動かすには、アダプタをビルドして入れます: Linux は [docs/fcitx5.md](docs/fcitx5.md#ビルドと導入)、Windows は [docs/windows.md](docs/windows.md#ビルド)。ツールのビルドは [docs/tool.md](docs/tool.md#ビルド)。

## 確かめる

```sh
npx --yes -p github:3pino/works#v0.21.0 release-version check   # 版がすべての場所でそろっているか
git config core.hooksPath .githooks                             # 一度だけ。commit の前に check-typos --staged（誤字・画面の言葉）を動かす
npx --yes -p github:3pino/works#v0.21.0 check-docs              # Markdown のリンク
npx --yes -p github:3pino/works#v0.21.0 check-typos             # 誤字・文言の決まり
cargo test --manifest-path core/Cargo.toml --no-default-features --locked   # コア（推論なし）
(cd tool && npm run check && npm test && npm run build)                     # ツールの画面
cargo test --manifest-path tool/src-tauri/Cargo.toml --locked               # ツールの Rust 側
ctest --test-dir build/fcitx5 --output-on-failure                           # fcitx5 のアドオン（ビルドしたあと）
```

zenz の実モデルでの確かめ方は [docs/zenz.md](docs/zenz.md#ビルドと検証)。Windows のアダプタの試験は `adapters/windows/build.ps1` が実行します。

## アイコン

`cd tool && npm run icons`（inkscape が要る）。アプリのアイコンとファビコンは 3pino Works 共通の `make-app-icons`、IME のアイコン（fcitx5・Windows の言語バー）は `tool/scripts/make-ime-icons.mjs` が作ります。色相は `--hue: 8`（[docs/tool.md](docs/tool.md#テーマとアイコン)）。

## GitHub Actions

- `CI`: 版の照合・文書・誤字、コアの試験（推論なし）、ツールの型・試験・ビルド
- `Release`: `v` で始まるタグを打つと、Linux の `.deb`・`tar.gz` と Windows のインストーラー・`zip` を作り、署名つきの更新（`latest.json`）と共に GitHub のリリースに載せる。手で動かすと、作るだけ

## リリース

```sh
npx --yes -p github:3pino/works#v0.21.0 check-pins                  # 共通のリポジトリと actions/* が最新か
npx --yes -p github:3pino/works#v0.21.0 release-version bump 0.2.0  # 版を持つファイル（scripts/version-files.txt）を全部 0.2.0 に
git commit -am "v0.2.0" && git push
git tag -a v0.2.0 -m "..." && git push origin v0.2.0
```

配布物・署名・ほかのアプリとの違い（AppImage と Android が無い、など）は [development/release.md](development/release.md)。共通の流れは [3pino/works の docs/release.md](https://github.com/3pino/works/blob/main/docs/release.md)。

## 文書

- 基本の内容（動かす・確かめる・リリースの要点）は、この `CONTRIBUTING.md`
- 詳細は `docs/` の各 `.md`
