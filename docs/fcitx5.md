# fcitx5 で使う

最終更新: v0.11.26

Ubuntu 26.04 以降の fcitx5（5.1.19 以降）向け。設定は Windows と共通です（[設定ファイル](configuration.md)）。

## インストール

[Releases](https://github.com/3pino/kakiume/releases) から、どちらかの配布物を取得します。

- **`kakiume_<版>_amd64.deb`**: `sudo apt install ./kakiume_<版>_amd64.deb` を実行します。アンインストールは `sudo apt remove kakiume-tool`。
- **`kakiume_<版>_linux-x64.tar.gz`**: 展開したフォルダで `./install.sh` を実行します。既定では管理者権限なしで `~/.local` に入り、`--prefix <フォルダ>` で変更できます。削除は `./install.sh --uninstall`（導入先を変えた場合は同じ `--prefix` を指定）。

導入後は [fcitx5 を再起動](configuration.md#windows-と-linux-の違い)し、`fcitx5-configtool` で「Kakiume」を入力メソッドに追加します。`~/.3pino-works/kakiume` に [設定ファイルと文字変換表](configuration.md) を用意し、必要に応じて [辞書とモデル](zenz.md) を導入します。アンインストールしても `~/.3pino-works/kakiume` は残ります。

`.deb` は [Kakiume ツール](tool.md#設定ページと版)と Pinohub からも更新できます。どちらも、入れたあとに fcitx5 を再起動します。`tar.gz` は新しい配布物を展開して `./install.sh` を実行します。

## 入力モードの表示とメニュー

- 入力メソッドのラベル・状態表示エリアに、日本語入力のオン／オフが `あ`／`A` で表示されます。新しい入力コンテキストではオフで始まります。`Henkan` などでオンにするか、状態表示エリアの項目をクリックして切り替えます。クリックでオフにするときは未確定文字列を確定します。
- [Kakiume ツール](tool.md)の各ページはアプリランチャーの「Kakiume ツール」を右クリックして開けます。「学習を一時停止」はツールの「学習履歴」にあります。

## 制限

- 未確定文字列は下線、変換中の文節は強調で表示します。`appearance` の色・下線種別は適用しません。候補窓をフォーカス中の文節の下に出せるかは、入力先アプリの IM モジュールに依存します。
- 候補窓は縦並びで、10 件ずつ表示します。選択は Space・↑・↓ や数字キー（[キー割り当て](keyevent.md#標準の-bindings)）で行います（マウスクリックには対応しません）。候補の左に選ぶキー、右に「半」「全」と辞書のモードの読みを出します。
- KDE Plasma の Wayland のアプリでは、Kakiume が描く候補窓（見出しに読みかモード名、ライト / ダーク、影）を出します。書体はデスクトップの標準で、共通のテーマがあれば書体・色・角の丸みを反映します（[候補窓のテーマ](tool.md#候補窓のテーマ)）。他のアプリ（XWayland・X11、`GTK_IM_MODULE=fcitx` などで fcitx5 へ直接つなぐアプリ）と他の環境では、fcitx5 の候補窓で表示します。
- Shift の左右を同時に押すと、片方の解放後も修飾が残る場合があります。

ログの取得は [診断ログと入力トレース](debugging.md)、ソースからのビルドは [開発用の手順](../development/build.md#fcitx5) を参照してください。
