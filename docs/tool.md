# kakiume ツール（学習履歴・ユーザー辞書の編集）

`tool/` は学習履歴とユーザー辞書を編集する簡易GUI（Rust・[egui](https://github.com/emilk/egui)）。WindowsとLinuxで同じ実装を使う。IMEとは直接通信せず、IMEと同じファイル（`learning.tsv`・`user_dictionary.tsv`）を読み書きする。変更は、各アプリで新しく入力を始めたとき（新しい入力セッションの開始時）に反映される。

## 起動

- Windows: タスクバーの入力インジケーター（あ/A）を右クリックし、「学習履歴...」「ユーザー辞書...」「設定...」を選ぶ（[windows.md](windows.md#入力モードの表示とメニュー)）。
- fcitx5: fcitx5 のトレイアイコン（またはパネル）のメニューの「kakiume ツール」から開く（[fcitx5.md](fcitx5.md#入力モードの表示とメニュー)）。
- コマンドライン: `kakiume-tool [--page history|dictionary|settings] [--settings <settings.lua>]`。設定ファイルの既定は `~/.kakiume/settings.lua`。ツールは設定からファイルの場所だけを読み、辞書やモデルは読み込まない。

日本語の表示にはOSのフォントを使う（Windows: Yu Gothic／Meiryo／MS Gothic、Linux: Noto Sans CJK など fontconfig で日本語に対応するもの）。

## 学習履歴

学習した文節と文節の組を一覧する。列は次のとおり。

| 列 | 内容 |
|---|---|
| 種類 | `文節`、または `組`（直前の文節があるときだけ効く学習。[configuration.md](configuration.md#変換履歴の学習)） |
| 前の文節 | 組の直前の文節の表記 |
| 読み・表記 | 学習した読みと表記 |
| 手動 | 候補を選び直して確定した回数 |
| 確定 | そのまま確定した回数 |

- 行頭のチェックで選び「選択を削除」すると、その文節（または組）を**すべての確定から**消す。`forget_candidate`（最後の確定1件だけを消す）とは異なる。文節を消しても、その文節を含む組は残る（組は別の行で消す）。
- 「すべて削除…」は確認後に履歴全体を消す。
- 削除は履歴ファイルへの追記として記録するので、IMEを使っている他のアプリにも反映される（ファイルは小さくならない）。

## ユーザー辞書

表を直接編集し、「保存」でファイルへ書き込む。保存していない変更があるまま閉じようとすると確認する。

| 列 | 内容 |
|---|---|
| 読み | ひらがな（空白・制御文字は不可） |
| 表記 | 変換結果 |
| 品詞 | `名詞`・`固有名詞`・`人名`・`地名`・`短縮よみ` |
| コメント | 任意のメモ（変換には使わない） |

- 登録した語は、同じ読みの辞書語のうち最もコストの低い語より少し優先される（読みが辞書にない場合は一般的な名詞程度）。品詞は辞書の接続IDとして使われ、前後の語とのつながりに影響する。
- `短縮よみ` は名詞として扱い、さらに強く優先する（例: `よろ` → `よろしくお願いします`）。
- 同じ読みと表記の重複、空の読み・表記は保存できない。
- ファイルは `settings.lua` と同じフォルダーの `user_dictionary.tsv`（UTF-8・タブ区切り: 読み、表記、品詞、コメント）。場所の変更・無効化は [configuration.md](configuration.md#ユーザー辞書)。

### 辞書の品詞表

登録語に品詞の接続IDを付けるため、`kakiume-binary` 辞書には品詞表が必要。`kakiume-dict compile`／`compile-mozc` で作った辞書には品詞表が入る（形式 v4）。それより前に作った辞書には無いので、ツールのユーザー辞書の画面に警告が出て、登録語は変換に使われない。作り直すか、品詞表だけを追加する。

```sh
# Mozc: 辞書を作ったときと同じ版の id.def を指定する
kakiume-dict add-pos ~/.kakiume/mozc.kdict /path/to/mozc/src/data/dictionary_oss/id.def ~/.kakiume/mozc.kdict
# IPADIC: UTF-8 CSV のフォルダーを指定する
kakiume-dict add-pos ~/.kakiume/ipadic.kdict /path/to/ipadic-utf8 ~/.kakiume/ipadic.kdict
```

`add-pos` は id.def の行数（または IPADIC の接続行列の大きさ）が辞書と一致しない場合は失敗する。変換結果は変わらない（品詞表を足すだけ）。IPADIC の CSV を直接読む `mecab-ipadic` 形式では、読み込み時に品詞表を作る。

## ビルド

```sh
cargo build --release --manifest-path tool/Cargo.toml   # tool/target/release/kakiume-tool
```

Windows の `adapters/windows/build.ps1` は `kakiume-tool.exe` も作り、`register.ps1` が `kakiume_tsf.dll` と同じフォルダーへ配置する（メニューはそこから起動する）。fcitx5 は `cmake --install` で `<prefix>/bin/kakiume-tool` へ配置する。Linux では OpenGL と X11 または Wayland が必要。
