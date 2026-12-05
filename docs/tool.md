# kakiume ツール（学習履歴・ユーザー辞書・ローマ字表の編集）

`tool/` は学習履歴・ユーザー辞書・文字変換表を編集するGUI（[Tauri](https://tauri.app/) 2）。WindowsとLinuxで同じ実装を使う。画面は Svelte 5 で、部品は [@3pino/ui-kit-web](https://github.com/3pino/ui-kit-web)・見た目は [@3pino/design-system](https://github.com/3pino/design-system)（色相 `--hue: 8`）・土台は [@3pino/app-kit-web](https://github.com/3pino/app-kit-web)。ファイルを読み書きするのは Rust 側（`tool/src-tauri/`。コアを使う）だけで、画面は Tauri のコマンドで頼む。IMEとは直接通信せず、IMEと同じファイル（`learning.tsv`・`user_dictionary.tsv`・`romaji.tsv`）を読み書きする。変更は、各アプリで新しく入力を始めたとき（新しい入力セッションの開始時）に反映される。

## 起動

- Windows: タスクバーの入力インジケーター（あ/A）を右クリックし、「学習履歴...」「ユーザー辞書...」「設定...」を選ぶ（[windows.md](windows.md#入力モードの表示とメニュー)）。
- fcitx5: アプリランチャー・メニューの「kakiume ツール」（右クリックで「学習履歴...」「ユーザー辞書...」「ローマ字表...」「設定...」）から開く（[fcitx5.md](fcitx5.md#入力モードの表示とメニュー)）。
- ツールは 1 つしか開かない。起動済みのときにもう一度起動すると（メニュー・コマンドライン）、新しいウィンドウは作らず、開いているウィンドウを前に出して、求めたページ（`--page`）に切り替える。`--settings` は最初の起動のものを使う。単語登録のウィンドウはこれとは別で、ツールとは独立して開く。
- キー: 入力中・文節編集中・確定の直後に `Ctrl>F7`（`register_word`）で、語を登録する小さなウィンドウが開く（下記「ユーザー辞書」）。
- コマンドライン: `kakiume-tool [--page history|dictionary|romaji|settings] [--settings <settings.lua>]`。設定ファイルの既定は `~/.kakiume/settings.lua`。ツールは設定からファイルの場所だけを読み、辞書やモデルは読み込まない。単語登録のウィンドウは `kakiume-tool --register [--reading <ひらがな>] [--surface <表記>] [--settings <settings.lua>]`。

日本語の表示にはOSのフォントを使う（design-system の `--font`。Windows: Yu Gothic UI／Meiryo、Linux: Noto Sans JP など）。

## テーマとアイコン

- テーマは「設定」ページで 自動（システムに合わせる）・ライト・ダーク から選ぶ（disnans と同じ）。選びはツールの WebView に保存され、単語登録のウィンドウにも効く。
- アイコンは、リポジトリ直下の `icon.svg`（Lucide の 24x24 の線画）から作る。ダークの面の色と accent（色相 8）の線を、角丸の正方形に載せる。fcitx5 では `cmake --install` が、アプリアイコン（`kakiume-tool`）と fcitx5 の入力メソッドのアイコン（`fcitx_kakiume`）を `<prefix>/share/icons/hicolor/` へ、`kakiume-tool.desktop` を `<prefix>/share/applications/` へ置く（Wayland のタスクバーは、ウィンドウのアイコンではなく、アプリ ID `kakiume-tool` の .desktop とアイコンテーマから引く）。導入後にアイコンが変わらないときは、ツールを開き直す。
`cd tool && npm run icons`（inkscape が必要）で `tool/src-tauri/icons/` と `tool/public/icon.svg` を作り直す。色相を変えるときは `tool/src/app.css` の `--hue` と `tool/scripts/make-icons.mjs` の `HUE` を同じ値にする。

## 設定ページと版

設定ページは、ほかの 3pino のアプリと同じ部品（@3pino/app-kit-web の `SettingsField`・`UpdateSettings`）で作る。テーマ、ファイルの場所（設定ファイル・学習履歴・ユーザー辞書・辞書）、設定フォルダーと settings.lua を開くボタン、「アプリについて」のバージョンの行。

版は GitHub の Releases で管理する。kakiume は IME 本体（コア・アドオン）とツールで 1 つの版（`0.1.0` の形）。

- 版の置き場所は `core/Cargo.toml`・`tool/src-tauri/Cargo.toml`・`tool/src-tauri/tauri.conf.json`・`tool/package.json`（とそれぞれのロックファイル）。`scripts/bump-version.sh 0.2.0` で全部を揃え、`scripts/bump-version.sh --check` でそろっているかを確かめる（CI も同じ確認をする）。
- リリースは、揃えてコミットしてからタグ `v0.2.0` を打って push する。`.github/workflows/release.yml` が、タグとファイルの版が合っているかを確かめ、配布物をビルドして GitHub Releases に公開する（変更の一覧は自動生成）。
  - `kakiume_<版>_x64-setup.exe`: **Windows のインストーラー**（NSIS）。x64 と、32 ビットのアプリ用の x86（推論なし）の TSF の DLL、ツールを入れて、登録まで行う（管理者権限の確認が出る）。外すと登録も解除する。`tool/src-tauri/windows/hooks.nsh` と、同梱の `register.ps1`。
  - `kakiume_<版>_amd64.deb`: **Linux のパッケージ**。Ubuntu 26.04 以降（fcitx5 5.1.19 以降）用。`tool/src-tauri/tauri.conf.json` の `bundle.linux.deb` と `scripts/stage-deb.sh`（アドオンを集める）で作る。
  - 手で展開して入れる版も付く: `kakiume_<版>_linux-x64.tar.gz`（`./install.sh`。root なしで `~/.local` へ）と `kakiume_<版>_windows.zip`（`register.cmd`。[windows.md](windows.md)）。
  - どれも辞書・zenz のモデルは含まない（[zenz.md](zenz.md)・[configuration.md](configuration.md)）。コード署名はしていない（Windows の SmartScreen が警告を出す）。
  - インストーラーの更新ファイルには、Tauri の署名鍵で署名する（公開鍵は `tauri.conf.json` の `plugins.updater.pubkey`。秘密鍵とそのパスワードは、リポジトリの Secrets の `TAURI_SIGNING_PRIVATE_KEY`・`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。失くすと、既存の版から更新できなくなる）。リリースには、更新の情報 `latest.json`（Windows のインストーラーと Linux の .deb。署名は `.sig`）も付く。
  - Actions の「Release」を手で実行すると、公開せずにビルドだけして、配布物を成果物に置く（試用と、ビルドのキャッシュを温めるため）。
- ツールは起動時・6 時間おき・フォーカスが戻ったとき（前回の確認から 1 時間以上）に、最新のリリースの版を GitHub に問い合わせる（未認証の API なので、間をあけている）。新しい版があれば、トーストと、ナビゲーションの「設定」の点で知らせ、設定ページの「バージョン」の行から手で確認もできる。単語登録のウィンドウでは確認しない。
- 新しい版の確認は、認証なしの GitHub API を使うので、**リポジトリが公開（public）でないと見つからない**（非公開だと「リリースなし」と同じ扱いになり、通知は出ない。リリースの配布物のダウンロードにも GitHub へのログインが要る）。
- 「アップデート」を押すと、**Windows** では、署名つきの更新（`latest.json`）からインストーラーをダウンロードして実行する（管理者権限の確認が出る。インストーラーが IME 本体もツールも入れるので、版はずれない。使用中の DLL は上書きせず、新しいフォルダーに入れて切り替えるので、アプリを開いたままでもよい。切り替わるのはアプリを開き直してから）。**Linux** でも、同じ更新から .deb をダウンロードして入れ替える（管理者の認証が出る。アドオンも .deb に入っているので版はずれない。fcitx5 の再読み込みで反映）。.deb でなく `install.sh`（tar.gz）で入れた場合は、アップデーターが使えないので、新しい版の通知も出ない（リリースのページで手で入れ直す）。

## 学習履歴

確定1回を1行にして、新しいものから順に一覧する。「今日大学に行ったら誰もいなかった」と一度に確定したなら、その全体が1行になる。内部では文節・文節の組・文節内の単語に分けて学習している（[configuration.md](configuration.md#変換履歴の学習)）が、一覧は確定した入力のまとまりで見せる。列は次のとおり。

| 列 | 内容 |
|---|---|
| 表記 | 確定した文字列の全体。候補を選び直した（F6〜F8 で表記を変えた）文節だけ色が付く。カーソルを合わせると、学習した中身（文節・単語・直前の文節との組）が出る |
| 読み | その読み |

- 行頭の「削除」で、**その確定が教えた内容**（文節・組・単語）を消す。ほかの確定で同じ文節を学習していれば、そちらの学習は残る。`forget_candidate` は候補の文節を含む最後の確定を消す。
- 固定表記（数字や英字など）や短くて学習しない文節も、確定した文字列としては行に含まれる（学習はしない）。この全体の文字列は、確定のたびに履歴ファイルへ `T` 行として一緒に記録する（古い版はこの行を読み飛ばす）。`T` 行のない古い記録は、学習した文節だけをつなげて表示する。同じ文節が1回の確定に複数回あれば、古い記録の行には1回だけ現れる。
- 「すべて削除…」は確認後に履歴全体を消す。
- 「学習を一時停止」は、すべてのアプリで新しい学習を止める。履歴は変換に使い続ける。タスクバー（Windows）のメニューからも切り替えられ、状態は履歴ファイルを通じて共有される。
- 削除は履歴ファイルへの追記として記録するので、IMEを使っている他のアプリにも反映される（ファイルは小さくならない）。

## ユーザー辞書

### 入力しながら登録する（`Ctrl>F7`）

標準では `Ctrl>F7`（`register_word`。[keyevent.md](keyevent.md#register_word)）で「ユーザー辞書に登録」ウィンドウが前面に開く。入力中なら読みだけ、文節編集中や確定の直後なら読みと表記（フォーカスしていた文節）が入っている。品詞を選び、Enter か「登録」で現在のファイルへ追加して閉じる（Esc で閉じるだけ）。同じ読みと表記がすでにあれば登録しない。開いている表のページとは別のウィンドウで、表の未保存の編集には触れない。

### 表で編集する

表を直接編集し、「保存」でファイルへ書き込む。保存していない変更があるまま閉じようとすると確認する。

| 列 | 内容 |
|---|---|
| 読み | ひらがな（空白・制御文字は不可） |
| 表記 | 変換結果 |
| 品詞 | `名詞`・`名詞サ変`・`固有名詞`・`人名`・`地名`・`短縮よみ` |
| コメント | 任意のメモ（変換には使わない） |

- 登録した語は、同じ読みの辞書語のうち最もコストの低い語より少し優先される（読みが辞書にない場合は一般的な名詞程度）。品詞は辞書の接続IDとして使われ、前後の語とのつながりに影響する。
- `短縮よみ` は名詞として扱い、さらに強く優先する（例: `よろ` → `よろしくお願いします`）。
- **区切り**: 読みと表記に同じ数の `|` を入れると、その位置で語を分ける（例: 読み `でんし|きゅういん`、表記 `電子|求引`）。分けた語の**後半は、前半の文節が直前に確定しているときだけ**先頭に出る（「電子」の次の「求引」）。`|` で分けた各部分は、その読みの候補にも**辞書の最良の語の次の順位**で加わる（`きゅういん` → 吸引、求引）。辞書にある部分は重複しない。これで、文節が部分の途中で切れたときも選んで学習できる。普通の変換の第1候補は、辞書にその読みの語がなければ別として変わらない。語全体の変換（`でんしきゅういん` → 電子求引）はこれまでどおり。`|` は変換の読み・表記には含まれない。
- `|` を書かなくても、辞書（や登録済みの別の語）の語で先頭から分けられるときは自動で分ける。前半は読みが2文字以上で、辞書の語の読み・表記がともに先頭と一致するもののうち最長を選び、残りを後半とする。語の分かれ方が意図と違うときは `|` で指定する（指定が優先）。3つ以上に分けた場合、組になるのは最初の前半と、残り全体。`短縮よみ` は分けない。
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

## ローマ字表

`settings.lua` の `romaji` に指定した `romaji.tsv`（[romaji.md](romaji.md)）を、規則の表で編集する。列は キー・出力・残す入力・オプション。グループ → 規則行の木の形で、グループは開閉できる。`[romaji]` より上（ファイルの説明）は、表の上のメモ欄（普通のテキスト欄）で直せ、保存しても `[romaji]` の前にコメントとして残る。

- **グループ**は、`#` のコメントの行（見出し）と、そのあとの規則。見出しの文字はその場で直せる。「グループを追加」でファイルの終わりに新しいグループを作り、グループの「+」で規則を足す。グループの削除は、見出し・説明・中の規則をまとめて消す（確かめる）。
- **1 行 = ファイルの 1 行**。`KA,KI,KU,KE,KO　か,き,く,け,こ` のようにカンマでまとめた行は、**展開せずに、まとめたまま**編集する。項目ごとにキー・出力・残す入力を縦に並べたカードになり、「+」で項目を足し、キーのセルで Delete を押すとその項目を消す。出力・残す入力は「キーごと」と「全部に同じ 1 つ」を切り替えられる。
- **セルを選んで編集する**（表計算ソフトのように）。矢印キー・Tab でセルを移り、**Enter を押して初めて**そのセルだけが入力欄になる（Enter で確定、Esc で取り消し、ダブルクリックも同じ）。Delete でセルを空にする。セルの中のカンマと空白は 1 つの文字として扱い、ファイルには `\,`・`\s` として書いて保存する。オプションは空白で並べる（`@fixed @reading=かんじ`）。- **キー列は文字ではなく、キーを押して入力する**。キーの欄を押すと開くダイアログで、押したキーが順に並ぶ。文字は押した文字で決まる（Shift+2 で `@` が出る配列なら `At`。ファイルには名前で書くが、画面では `@` のように文字で見せる）。Shift・Ctrl・Alt・Win を押したまま文字以外のキーを押すと `Shift>Left` のようにつながり、修飾キーだけを押して離すとそのキーだけになる。キーのあいだの印（`·` 続けて押す・`+` 同時に押す・`>` この順に押す）を押すと切り替わる。押せないキー・名前で選びたいキーは、「押せないキーを足す」から選ぶ。ダイアログではどのキーも（Esc・Enter・Tab も）キーとして受け取るので、「決定」「キャンセル」はマウスで押す。

- 編集していない行（コメント・空行を含む）は、書かれていたとおりに残る。編集した行は、セルから書き直す（行末のコメントは残る）。見出しとメモを直したときを除いて、コメントの行（説明）はここでは編集しない。
- 編集のたびに、IME がファイルを読むときと同じ検査（重複キー・不明なオプションなど）を行い、通らない間は保存できない。保存は、同じフォルダーに一時ファイルを書いて入れ替える（半端なファイルを IME が読まない）。反映は、新しく入力を始めたとき。
- `final.tsv`（末尾の規則）と `symbols.tsv`（記号・括弧の変換候補）は、まだツールで編集できない。

## ビルド

```sh
cd tool && npm ci && npm run build                        # 画面を tool/dist へ（Node.js が必要）
cargo build --release --manifest-path src-tauri/Cargo.toml --features custom-protocol   # tool/src-tauri/target/release/kakiume-tool
```

`--features custom-protocol` は、`tool/dist` を実行ファイルに埋め込む（付けないと、開発サーバー `npm run dev` を見に行く）。開発中は `cd tool && npm run tauri:dev`。確かめるのは `npm run check`・`npm test`（画面）と `cargo test --manifest-path tool/src-tauri/Cargo.toml`（Rust 側）。

Windows の `adapters/windows/build.ps1` は `kakiume-tool.exe` も作り、`register.ps1` が `kakiume_tsf.dll` と同じフォルダーへ配置する（メニューはそこから起動する）。fcitx5 は `cmake --install` で `<prefix>/bin/kakiume-tool` へ配置する。Linux では webkit2gtk 4.1（`libwebkit2gtk-4.1-dev`）が必要。Windows は WebView2（Windows 11 には入っている）が必要。
