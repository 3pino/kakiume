# Kakiume（書埋）

最終更新: v0.11.20

日本語の入力メソッド（IME）。Windows（TSF）と Linux（fcitx5）で、同じ設定ファイル・同じ変換で動きます。
変換は、辞書と、ローカルで動く言語モデル（[zenz](docs/zenz.md)）。変換のために入力をネットワークへ送ることはありません。
学習履歴・ユーザー辞書・ローマ字表・記号入力・設定は、付属の [Kakiume ツール](docs/tool.md) で編集できます。

## Features

- **拡張できる**: 文字変換表（[romaji.tsv](docs/romaji.md)）・記号（[symbols.tsv](docs/symbols.md)）・キー操作（[Lua のキー制御](docs/keyevent.md)）を、自分で書けます。[メジロ式](docs/mejiro.md)のような同時押しの入力も、Lua の設定で使えます
- **辞書のモード**: [ギリシャ文字や記号の表、専門用語の辞書](docs/modes.md)のみで変換する状態に、決めたキーで切り替えられます
- **両方の OS で同じ設定**: `~/.3pino-works/kakiume/settings.jsonc`（[設定ファイル](docs/configuration.md)）を、そのままコピーして使えます
- **ライブ変換**: 打ちながら変換し、文脈から候補を選びます（[zenz とライブ変換](docs/zenz.md)）
- **PC の間の同期**: [Pinohub](https://github.com/3pino/pinohub) の Sync の「アプリの設定」で、設定・表・辞書・登録語・学習がそろいます（[他のデバイスとの同期](docs/configuration.md#他のデバイスとの同期)）

## インストール

[最新のリリース](https://github.com/3pino/kakiume/releases/latest)から、デバイスに合ったファイルをダウンロードします。

| デバイス | ファイル | 入れ方 |
|---|---|---|
| Windows 10/11 | `kakiume_*_x64-setup.exe` | 実行してインストールする（管理者権限の確認が出る）。「Windows によって PC が保護されました」と出たら「詳細情報」→「実行」。Windows の設定で、日本語キーボードに Kakiume を追加する |
| Ubuntu 26.04 以降（fcitx5） | `kakiume_*_amd64.deb` | `sudo apt install ./kakiume_*_amd64.deb`。[fcitx5 を再起動](docs/configuration.md#windows-と-linux-の違い)し、fcitx5-configtool で「Kakiume」を追加する |

- 手で入れる版（`kakiume_*_windows.zip`・`kakiume_*_linux-x64.tar.gz`）もあります。入れ方は [Windows](docs/windows.md)・[fcitx5](docs/fcitx5.md)
- 初めて使う場合は [`settings.jsonc`](examples/settings.jsonc) を `~/.3pino-works/kakiume` に、そこから参照する設定例をその中の `user/` に配置します。最小構成は [設定ファイル](docs/configuration.md) を参照してください。
- 辞書とモデルは配布物に入っていません。ツールの「変換」ページから、Mozc の辞書と zenz のモデルを入れられます（手で置くときは [設定ファイル](docs/configuration.md)・[zenz とライブ変換](docs/zenz.md)）
- アンインストール: Windows は「設定」→「アプリ」から kakiume-tool を。Ubuntu は `sudo apt remove kakiume-tool`。どちらも `~/.3pino-works/kakiume`（設定・辞書・学習）は残ります

## 更新

インストーラー・`.deb` で入れた版は、ツールの「設定」→「バージョン」の「アップデートを確認」から更新できます。更新時は署名を確認し、IME 本体とツールを同時に更新します。手で入れた版（zip・tar.gz）は [Windows](docs/windows.md#更新とアンインストール)・[fcitx5](docs/fcitx5.md#インストール) の手順に従います。

## 文書

- 設定: [設定ファイル](docs/configuration.md)・[キー名](docs/key-names.md)・[文字変換表](docs/romaji.md)・[記号入力](docs/symbols.md)・[辞書のモード](docs/modes.md)・[Lua のキー制御](docs/keyevent.md)・[メジロ式](docs/mejiro.md)・[zenz とライブ変換](docs/zenz.md)
- OS ごと: [Windows（TSF）](docs/windows.md)・[fcitx5](docs/fcitx5.md)・[入力のトレース](docs/debugging.md)
- [Kakiume ツール](docs/tool.md)
- 開発・リリース: [CONTRIBUTING.md](CONTRIBUTING.md)

[3pino Works](https://github.com/3pino/works) のアプリの 1 つです。

## ライセンス

MIT
