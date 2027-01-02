# ビルドと検証

最終更新: v0.11.21-beta.1

開発の要点は [CONTRIBUTING](../CONTRIBUTING.md)、利用者向けの導入は [README](../README.md#インストール)。配布物の作成とアダプタの検証は [Release ワークフロー](../.github/workflows/release.yml)、コア（推論なし）とツールの検証は [CI ワークフロー](../.github/workflows/ci.yml) を参照する。

コアとツールのビルドには Rust 1.98 以降が必要。

## ツール

```sh
(cd tool && npm ci && npm run build)
cargo build --release --manifest-path tool/src-tauri/Cargo.toml --features custom-protocol
```

`custom-protocol` は `tool/dist` を実行ファイルに埋め込む。開発時は `cd tool && npm run tauri:dev`。Windows は WebView2、Ubuntu は WebKitGTK 4.1 が必要。

検証は `cd tool && npm run check`・`npm test`（画面）と `cargo test --manifest-path tool/src-tauri/Cargo.toml --locked`（Rust 側）。画面は Svelte 5 で、部品は [@3pino/ui-kit-web](https://github.com/3pino/ui-kit-web)・見た目は [@3pino/design-system](https://github.com/3pino/design-system)・土台は [@3pino/app-kit-web](https://github.com/3pino/app-kit-web)。ファイルの読み書きは Rust 側（`tool/src-tauri/`）が行う。

アイコンの元はリポジトリ直下の `icon.svg`。`cd tool && npm run icons`（Inkscape が必要）で 3pino Works の `make-app-icons` がツール用アイコンとファビコンを、`tool/scripts/make-ime-icons.mjs` が fcitx5 のモード用 SVG と Windows の言語バー・プロファイル用 ICO を生成する。色相 `8` は `tool/src/app.css`、`tool/package.json`、`tool/scripts/make-ime-icons.mjs` でそろえる。fcitx5 の `.desktop` はアイコン名 `kakiume-tool` を参照し、TSF のアイコンは `adapters/windows/kakiume.rc` が DLL に取り込む。

## fcitx5

Ubuntu 26.04 での例。ツールを先に作る。ツールが無い場合、CMake は警告を出し、ツール本体をインストールしない。

```sh
sudo apt install build-essential cmake libclang-dev clang \
  libfcitx5core-dev libfcitx5utils-dev libfcitx5config-dev fcitx5-modules-dev extra-cmake-modules \
  libcairo2-dev libpango1.0-dev libwayland-dev wayland-protocols plasma-wayland-protocols
sudo apt install nodejs npm libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev
cargo build --release --manifest-path core/Cargo.toml
(cd tool && npm ci && npm run build)
cargo build --release --manifest-path tool/src-tauri/Cargo.toml --features custom-protocol
cmake -S adapters/fcitx5 -B build/fcitx5
cmake --build build/fcitx5
ctest --test-dir build/fcitx5 --output-on-failure
cmake --install build/fcitx5 --prefix ~/.local
```

`--prefix ~/.local` はユーザーごとの導入。アドオン設定の `Library=` には絶対パスが入り、`FCITX_ADDON_DIRS` は不要。全体へ入れる場合は `sudo cmake --install build/fcitx5 --prefix /usr`。導入後の再起動と有効化は [fcitx5 の利用手順](../docs/fcitx5.md#インストール)。

`ctest` は常駐中の fcitx5 に触れず、候補ウィンドウの描画（`build/fcitx5/candidates-light.png`・`candidates-dark.png` に描いた窓を書く）、キーマッピングと `testfrontend` を使ったキー配送・プリエディット・候補・確定・再送・フォーカス喪失を検証する。`KAKIUME_TEST_REAL=1 ctest --test-dir build/fcitx5 --output-on-failure` で `~/.3pino-works/kakiume` の辞書とモデルを使える。これは実アプリでの GUI 検証とは別。

## Windows

Visual Studio 2022 の「C++ によるデスクトップ開発」（Windows SDK を含む）と Rust の MSVC ツールチェーンが必要。推論ありのビルドは CMake と LLVM の libclang が必要で、自動検出されない場合は `LIBCLANG_PATH` に LLVM の `bin` を指定する。

「x64 Native Tools Command Prompt for VS 2022」から起動した PowerShell で、リポジトリのルートから実行する。

```powershell
./adapters/windows/build.ps1
# 推論なし: ./adapters/windows/build.ps1 -NoZenz
```

`build/windows-x64/` にコア・TSF の DLL とツールを出力し、C ABI スモーク・表示属性・キーマッピング等の試験を実行する。WSL の UNC パスからビルドする場合、MSBuild が UNC 上の出力先を扱えないので `CARGO_TARGET_DIR` を Windows のローカルパスに設定する。DLL を移す場合は 2 本とも同じフォルダへ置く。

管理者として開いた Windows PowerShell から `./adapters/windows/register.ps1` で登録し、[Windows の利用手順](../docs/windows.md#インストール)に従って選択する。UNC 上の DLL を直接 `regsvr32` に渡さず、スクリプトでローカルにコピーして登録する。更新は `-Update`、解除は `-Unregister`。`-Update` は使用中の DLL を上書きせず参照先を切り替えるが、自動ロールバックはない。変更後は入力先アプリを再起動する。

32 ビット版は x86 用の開発シェルで `./adapters/windows/build.ps1 -Arch x86 -NoZenz` を実行し、x64 を登録してから `./adapters/windows/register.ps1 -Arch x86` で COM クラスを登録する。更新・解除にも `-Arch x86` を付ける。入力プロファイルとツールは x64 版を使う。

プログラムから TSF サービスの起動を検証する場合は `ITfInputProcessorProfileMgr::ActivateProfile` の `TF_IPPMF_FORPROCESS` を使う。`ITfThreadMgr::Activate` のクライアント ID でサービスの `ITfTextInputProcessor::Activate` を直に呼ぶと、キーフック登録が `E_INVALIDARG` で失敗する。`GetActiveProfile`、DLL の読み込み先、必要に応じて `activate_done` を確認する。

## コアと C ABI

```sh
cargo test --manifest-path core/Cargo.toml
cargo build --manifest-path core/Cargo.toml
c++ -std=c++17 -pthread -Iinclude tests/ffi_smoke.cpp core/target/debug/libkakiume_core.so -Wl,-rpath,"$PWD/core/target/debug" -o /tmp/kakiume-ffi-smoke
/tmp/kakiume-ffi-smoke
```

## zenz

既定の Cargo feature `zenz` で、固定した `llama-cpp-2` と同梱の llama.cpp をビルドする。C++ コンパイラー、CMake、libclang が必要。CPU 版は CUDA 不要。GPU 版は対応 SDK・ドライバーを用意し、Cargo に `--features cuda` または `--features vulkan`、Windows の `build.ps1` に `-Backend cuda` または `-Backend vulkan` を指定する。

```sh
cargo test --manifest-path core/Cargo.toml --no-default-features --locked
KAKIUME_ZENZ_MODEL=/path/to/ggml-model-Q5_K_M.gguf \
  cargo test --manifest-path core/Cargo.toml real_zenz_model_live_and_partial_conversion -- --ignored
```

実モデルは試験では取得しない。モデルの取得と利用は [zenz とライブ変換](../docs/zenz.md)。変換精度、遅延、実辞書の固定表記の検証は [診断と計測](diagnostics.md)。
