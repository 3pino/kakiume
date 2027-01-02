# 開発

最終更新: v0.11.12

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

IME として動かすには、アダプタをビルドして入れます。依存関係・手順は [ビルドと検証](development/build.md)（[fcitx5](development/build.md#fcitx5)・[Windows](development/build.md#windows)・[ツール](development/build.md#ツール)）。

## 検証

```sh
npx --yes -p github:3pino/works#v0.29.10 release-version check   # 版がすべての場所でそろっているか
git config core.hooksPath .githooks                             # 初回のみ。commit の前に check-typos --staged（誤字・画面の言葉）を動かす
npx --yes -p github:3pino/works#v0.29.10 check-docs              # Markdown のリンク
npx --yes -p github:3pino/works#v0.29.10 check-typos             # 誤字・文言の決まり
cargo test --manifest-path core/Cargo.toml --no-default-features --locked   # コア（推論なし）
(cd tool && npm run check && npm test && npm run build)                     # ツールの画面
cargo test --manifest-path tool/src-tauri/Cargo.toml --locked               # ツールの Rust 側
ctest --test-dir build/fcitx5 --output-on-failure                           # fcitx5 のアドオン（ビルドしたあと）
```

push の前には、`.githooks/pre-push` が CI の検査のうちコンパイルの要らないものを動かします。

[zenz の実モデル検証](development/build.md#zenz) と [診断・計測](development/diagnostics.md) は別手順です。Windows のアダプタの試験は `adapters/windows/build.ps1` が実行します。

## アイコン

`cd tool && npm run icons`（inkscape が要る）。アプリのアイコンとファビコンは 3pino Works 共通の `make-app-icons`、IME のアイコン（fcitx5・Windows の言語バー）は `tool/scripts/make-ime-icons.mjs` が作ります。色相は `--hue: 8`（[ビルドと検証](development/build.md#ツール)）。

## GitHub Actions

- `CI`: 版の照合・文書・誤字、コアの試験（推論なし）、ツールの型・試験・ビルド
- `Release`: `v` で始まるタグを push すると、Linux の `.deb`・`tar.gz` と Windows のインストーラー・`zip` を作り、署名つきの更新（`latest.json`）と共に GitHub のリリースに載せる。手動実行では成果物を作成し、公開しない

## リリース

```sh
npx --yes -p github:3pino/works#v0.29.10 check-pins --strict         # 共通のリポジトリと actions/* が最新か
npx --yes -p github:3pino/works#v0.29.10 release-version bump 0.2.0  # 版を持つファイル（scripts/version-files.txt）を全部 0.2.0 に
git commit -am "v0.2.0" && git push
git tag -a v0.2.0 -m "..." && git push origin v0.2.0
```

配布物・署名・他のアプリとの違いは [development/release.md](development/release.md)。共通の流れは [3pino/works の docs/release.md](https://github.com/3pino/works/blob/main/docs/release.md)。

## 文書

- 開発者向け: [設計](development/architecture.md)・[ビルドと検証](development/build.md)・[診断と計測](development/diagnostics.md)・[リリース](development/release.md)
- 利用者向け: [README](README.md) と `docs/`
