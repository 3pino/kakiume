# fcitx5 アダプター

`adapters/fcitx5/` は Ubuntu の fcitx5 用アドオン（C++20）。変換ロジックは Rust コア（`libkakiume_core.so`、C ABI）にあり、アダプターは fcitx5 のキー・プリエディット・候補窓とコアの間の変換だけを行う。設定は Windows と同じ `~/.kakiume/settings.jsonc`（[configuration.md](configuration.md)）。

## ビルドと導入

ビルド済みのものは GitHub の [Releases](https://github.com/3pino/kakiume/releases)（Ubuntu 26.04 以降）。

- **`kakiume_<版>_amd64.deb`（おすすめ）**: `sudo apt install ./kakiume_<版>_amd64.deb`。アドオン（`/usr/lib/x86_64-linux-gnu/fcitx5`）・ツール（`/usr/bin/kakiume-tool`）・辞書の作成（`kakiume-dict`）・アイコンが入る。入れたら fcitx5 を再起動し、fcitx5-configtool で「Kakiume」を追加する。外すときは `sudo apt remove kakiume-tool`（`~/.kakiume` は消えない）。新しい版は、ツールの設定ページに通知が出るので、新しい .deb を入れ直す。
- `kakiume_<版>_linux-x64.tar.gz`（root なしで `~/.local` に入れる）: 展開したフォルダーで `./install.sh`（`--prefix <フォルダー>`・`--uninstall` あり）。

以下はソースからのビルド。

```sh
sudo apt install build-essential cmake libclang-dev clang \
  libfcitx5core-dev libfcitx5utils-dev libfcitx5config-dev fcitx5-modules-dev extra-cmake-modules
sudo apt install nodejs npm libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev   # 編集ツール（Tauri）
cargo build --release --manifest-path core/Cargo.toml
(cd tool && npm ci && npm run build)                     # 編集ツールの画面
cargo build --release --manifest-path tool/src-tauri/Cargo.toml --features custom-protocol   # 学習履歴・ユーザー辞書の編集ツール
cmake -S adapters/fcitx5 -B build/fcitx5
cmake --build build/fcitx5
ctest --test-dir build/fcitx5 --output-on-failure   # 常駐中の fcitx5 には触れない
cmake --install build/fcitx5 --prefix ~/.local       # root 不要
```

`--prefix ~/.local` の導入は `~/.local/lib/fcitx5/{kakiume.so,libkakiume_core.so}`、`~/.local/bin/kakiume-tool`、`~/.local/share/fcitx5/addon/kakiume.conf`、`.../inputmethod/kakiume.conf` を作る。addon 設定の `Library=` に絶対パスを書くため、`FCITX_ADDON_DIRS` は不要。システム全体に入れる場合は `sudo cmake --install build/fcitx5 --prefix /usr`。

導入後は `fcitx5-remote -r`（または fcitx5 の再起動）で読み込み、`fcitx5-configtool` で「Kakiume」を入力メソッドに追加する。`~/.kakiume/` に設定・romaji・辞書・モデルが必要（[zenz.md](zenz.md)）。設定を変えたら fcitx5 を再起動する（KDE Plasma の Wayland では `fcitx5 -r` を使わず、仮想キーボード設定から再起動する。[configuration.md](configuration.md#windows-と-linux-の違い) を参照）。

## 動作

- fcitx5 のキーイベント（押下・解放）を `kakiume_handle_physical_key` へ渡す。物理トークンは X キーコード。キーシンボルを [key-names.md](key-names.md) のコードへ変換する（英字は大文字、記号は配列解決後の文字、円記号は `Backslash`）。変換できないキー（デッドキー・CapsLock 等）はコアへ渡さずアプリに任せる。
- コアが消費したキーだけ fcitx5 へ「処理済み」を返す。コアは通常のキー押下を解放まで保留することがあり、その場合は解放時に `kakiume_take_forward_event` の再送を `forwardKey` でアプリへ返す（fcitx5 は再送を IME へ再配送しない）。
- 確定文字列は `commitString`、未確定文字列は `clientPreedit`（非対応クライアントでは UI 側 preedit）。フォーカス文節は `HighLight`＋`Underline`、ほかは `Underline`。preedit のカーソルは変換中はフォーカス文節の先頭、入力中は末尾に置く。クライアントは候補窓をカーソル位置に出すので、候補窓がフォーカス文節の下に来る（対応はクライアントの IM モジュールに依存）。
- 候補はフォーカス文節の候補を 10 件ずつのページで表示し（数は `conversion.candidates`、既定 50 件まで）、選択位置はコアの値に合わせる。選択はコアのキー操作（Space・↑↓ 等）で行う。
- ライブ変換・Space 待機は `kakiume_has_pending` が真の間 16ms ごとに `kakiume_poll`（fcitx5 のイベントループのタイマー）。フォーカス中のコンテキストだけを更新する。
- 入力コンテキストごとにコアのコンテキストを持つ。zenz のワーカーとモデルは、常駐コンテキストを 1 つ保持して共有する。
- `reset`（フォーカス喪失・入力メソッド切替）は、未確定があればコアのコンテキストを作り直して破棄する（クライアントも未確定を消すため）。未確定が無ければ保留中の物理キーを取消して `kakiume_suspend` する。IME のオン／オフ状態は作り直したコンテキストへ引き継ぐ。新しい入力コンテキストは**オフ**で始まる（`Henkan` などでオンにする）。

## 入力モードの表示とメニュー

- 入力メソッドのラベル（`subModeLabel`）と状態表示エリアの項目で、日本語入力のオン／オフを `あ`／`A` で表示する。トレイには、モードのアイコン（`subModeIcon`。オンは `fcitx_kakiume_hiragana`、オフは彩度を落とした `fcitx_kakiume_direct`）を出す（アイコンは `adapters/fcitx5/icons/`。`cd tool && npm run icons` で作り、`cmake --install` が置く）。状態表示エリアの項目は 1 つ（モードのロゴ）で、クリックすると切り替わる（オフにするときは未確定文字列を確定する）。キー操作で切り替えた場合も更新する。
- [kakiume ツール](tool.md)の「学習履歴...」「ユーザー辞書...」「ローマ字表...」「設定...」は、`kakiume-tool.desktop` のアクション（アプリランチャー・メニューの右クリック）から開く。パネル（KDE の kimpanel）は、項目ごとにクリックが 1 種類で、メニューを持つ項目はクリックでメニューを開く。そのため、モードの切り替え（クリック）とメニューを同じ項目には置けず、状態表示エリアには置かない。「学習を一時停止」は、ツールの学習履歴のページにある。ツールは導入先の `<prefix>/bin/kakiume-tool` を絶対パスで起動する（`cargo build` でツールを作ってから `cmake` を実行する。無い場合は警告を出して導入しない）。

デバッグログ（キーコード・サイズのみ。入力文字・未確定内容は出さない）: `fcitx5 --verbose 'kakiume=5'`。設定エラーは `Error` レベルで出る。

## 既知の制限

- 色・下線種別などの `appearance` は未対応（fcitx5 のテキスト属性は色を持たない）。変換中の文節は強調、全体は下線。
- 候補窓は縦並び（1行に1候補）。
- 候補窓のマウスクリックによる選択は未対応（キー操作のみ）。数字キーは候補選択ではなくコアへの入力。
- Wayland / X11 の実アプリでの GUI 検証は別途必要。ctest は fcitx5 の `testfrontend` を使うプロセス内検証（キー配送・プリエディット・候補・確定・再送・フォーカス喪失）で、実アプリへのキー配送は確認しない。
- 修飾キーの左右同時押しは、片方の解放後も fcitx5 の状態が Shift を保持するため修飾が残る場合がある。
- `KAKIUME_TEST_REAL=1 ctest ...`（または直接 `fcitx5_headless_test`）で、`~/.kakiume` の zenz モデルと Mozc 辞書による実変換を検証できる。
