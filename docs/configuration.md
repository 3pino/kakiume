# 設定ファイル

最終更新: v0.11.28

Windows・Linux ともに、ユーザーのホームディレクトリにある `~/.3pino-works/kakiume/settings.jsonc` を読み込む。Windows の `~` は `%USERPROFILE%`、Linux では `$HOME`。同じ設定ファイル一式を両環境へコピーして利用できる。変更は次の入力の開始で反映する（下記「Windows と Linux の違い」）。

`~/.kakiume` に設定がある場合は、インストール時か [Kakiume ツール](tool.md) の起動時に `~/.3pino-works/kakiume` へ移し、`~/.kakiume` はそこを指すリンクになる。移せない間は `~/.kakiume` をそのまま使う。移す前の設定と学習履歴のコピーは `~/.3pino-works/kakiume/app/local/` に作り、移した後の Kakiume ツールの起動で削除する。移した先に無いファイルのコピーは残る。設定を他のデバイスと同期している場合は、同期するフォルダを `~/.3pino-works/kakiume` に変える。移した後に `~/.kakiume` が `settings.jsonc` の無いフォルダに置き換わった場合は、次の起動で学習履歴と登録語を取り込み、フォルダを `~/.3pino-works/kakiume/app/local/` に移してリンクに戻す。

`settings.jsonc` は JSON にコメント（`//` と `/* */`）と、最後の項目の後ろのカンマを許した形式（JSONC）。キー制御スクリプト（[keyevent.md](keyevent.md)）だけが Lua で、`settings.jsonc` の `keyevent` で指定する。[Kakiume ツール](tool.md#ローマ字表)が書き換える（ローマ字表の選択）ときは、その項目の値だけを変え、コメントも他の項目もそのまま残る。

## 設定の確認

```sh
3pino-works kakiume check                                  # ~/.3pino-works/kakiume/settings.jsonc
3pino-works kakiume check --settings <settings.jsonc>      # 別のフォルダにコピーした設定
```

設定、文字変換表、記号、キーの割り当て、キー制御スクリプトを調べ、読み込めない所と動かない行を、ファイルと行番号で表示する。`settings.jsonc` の知らない項目名は警告し、誤りがあると終了コードは 1。

`3pino-works kakiume commands` はキーに割り当てるコマンド名の一覧、`3pino-works kakiume default-bindings` は標準の割り当て（`bindings.tsv` の下地）、`3pino-works kakiume guide` は設定とテーマの手引き（AI 向けにも）。

`3pino-works kakiume` は [Pinohub](https://github.com/3pino/pinohub) v0.3.29 以降のコマンド。それが無いときは、`kakiume-dict` を直に使う（`.deb` では `/usr/bin`、`tar.gz` では `~/.local/bin`、Windows ではインストール先や zip の `x64\`）。

## フォルダの中身

`~/.3pino-works/kakiume/` には、`settings.jsonc` と 2 つのフォルダがある。

- `user/`: 自由に編集してよい物です。文字変換表、キー制御の Lua、`user_dictionary.tsv`、`special-characters/`、`custom-dictionaries/`。
- `app/`: Kakiume が管理する物です。`dictionaries/`、`models/`、`learning.tsv`、`mode_learning.tsv`、`local/`、`logs/`。使わなくなった物は `app/old/` に移ります。

`settings.jsonc` に書いた `romaji.tsv` や `mozc.kdict` は、そのファイルが無ければ `user/` か `app/` の中の同じ物を指します。

以前の版の配置のファイルは、インストール時と [Kakiume ツール](tool.md) の起動時に移します。以前の版の IME を使っているアプリがある間は移さず、今の場所のまま使います。以前の版のアプリを終了するか、サインインし直してから、Kakiume ツールを起動してください。移した後で v0.11.18 より前の版に戻すと、表・辞書・学習履歴が読めなくなります。

## 他のデバイスとの同期

Pinohub の Sync の「アプリの設定」で、`settings.jsonc`・`user/`・`app/dictionaries/`・`app/learning.tsv`・`app/mode_learning.tsv` が Windows と Linux の PC の間でそろう。`app/models/`・`app/local/`・`app/logs/`・`app/old/` は送らない。

- 学習履歴は行を足し合わせる。どのデバイスで入力した分も残る。全消去と削除も全デバイスに反映する。`learning.tsv` を削除した場合は、サーバーから戻る。
- `user_dictionary.tsv` は、両方で変えた場合も行の単位で合わせる。削除した語は戻らない。同期を始めるデバイスの語は、サーバーの語と合わせる。1 行目が `# kakiume-user-dictionary 1` でないファイルは送らない。
- 他のファイルは、後の変更が残る。もう一方は Pinohub の版から戻せる。
- 同期は、ファイルが `user/` と `app/` に移ってから始まる。以前の版の配置のデバイスは、サインインし直して Kakiume ツールを起動する。

## Windows と Linux の違い

設定ファイル（`settings.jsonc`・`romaji.tsv`・辞書・モデル）は両 OS で共通。違うのは設定の置き場所の `~` と IME の動作するプロセス。

| | Windows | Linux (fcitx5) |
|---|---|---|
| `~` | `%USERPROFILE%` | `$HOME` |
| アダプタ | TSF DLL（[windows.md](windows.md)） | fcitx5 アドオン（[fcitx5.md](fcitx5.md)） |
| IME が動くプロセス | 入力先のアプリごと（DLL が各プロセスへ読み込まれる） | fcitx5 の常駐プロセス1つ |
| `appearance`（色・下線種別） | TSF 表示属性で適用（入力先アプリの対応に依存） | 適用しない |

保存した設定・表・辞書・モデルは、どちらの OS でも次の入力の開始で反映する。IME やアプリの再起動は要らない。

- 打っている途中の入力は、前の内容のまま確定や取り消しができる。
- 辞書を入れ替えたときは、新しい辞書を読み込むまで前の辞書で変換する。
- 辞書モードを続けている間は、モードを抜けた後に反映する。

Linux では、Kakiume を導入・更新した後に fcitx5 を再起動する。方法は環境による。

- **KDE Plasma (Wayland)**: fcitx5 は KWin が起動して入力メソッドとして接続する（`kwinrc` の `[Wayland] InputMethod=fcitx5-wayland-launcher`）。`fcitx5 -r` や手動起動した fcitx5 は KWin と接続されず、**どのアプリでも日本語が入力できなくなる**。再起動は「システム設定 → キーボード → 仮想キーボード」で一度「なし」にして適用し、もう一度 Fcitx 5 を選んで適用する。または再ログインする。
- **それ以外（X11・GNOME など）**: fcitx5 を再起動する（`fcitx5 -rd`）。`fcitx5-remote -r` は fcitx5 自体の設定を読み直すのみで、Kakiume は入れ替わらない。
- fcitx5 が更新前の版のまま動いていると、[Kakiume ツール](tool.md#設定ページと版)が再起動する。

どちらの OS でも、構文エラー・ファイルの不在は起動時に通知する。起動後に読めない内容になった場合は、前の内容のまま入力できる。

`settings.jsonc` と `romaji` の定義が必要。`romaji` に文字変換表全体を指定する。編集の出発点には [`examples/settings.jsonc`](../examples/settings.jsonc) と [`examples/romaji.tsv`](../examples/romaji.tsv) をコピーして使える。構文エラー・指定ファイルの不在は起動時に通知する。GGUFモデルの不在・推論エラー時には辞書変換を使う。

```json
{
  "romaji": "romaji.tsv",
  "keyevent": "mykeys.lua",
  "dictionaries": [{ "format": "mecab-ipadic", "path": "ipadic-utf8" }]
}
```

`romaji` は文字変換表のファイル（`romaji.tsv` など）のパスを指定する。表全体を置き換え、書いた規則だけを使う。`~/.3pino-works/kakiume/user/` に何枚か置いて、[Kakiume ツール](tool.md#ローマ字表)で使う表を選べる（選ぶと `romaji` が書き換わる）。`final` は、[`[[final]]`](romaji.md#末尾の規則final) のない文字変換表で使う末尾の規則のファイル、`symbols` は記号・括弧の変換候補（`symbols.tsv`、省略すると候補は出ない）。文字変換表の書き方（連続入力・組み合わせ、固定表記、OR入力、Shift の扱い）は **[romaji.md](romaji.md)**、記号入力（変換候補・自動カーソル移動・ペア制約）は **[symbols.md](symbols.md)** を参照。`bindings` はキーの割り当て（`bindings.tsv`、省略すると標準の割り当て。書き方は [keyevent.md](keyevent.md#bindings-の書き方)）。キー制御は任意の `keyevent` スクリプトへ定義する（省略時は同梱版）。

パスは絶対パス、`~/...`、または `settings.jsonc` のあるフォルダからの相対パスを指定できる。`romaji.tsv`・`symbols.tsv`・`bindings.tsv` は Lua を使わない表。キー制御スクリプトだけが Lua で、グローバル関数を定義し、入力コンテキストごとのVMを保持する。ファイル操作・モジュール読み込み機能を公開せず、命令数・メモリ・ファイルサイズを制限する。

## Lua のキー制御

`"keyevent": "keyevent.lua"` で制御スクリプトを指定する。通常文字の表は `romaji.tsv` のまま継続する。新スクリプトには引数なしの `keyevent()` を定義し、必要なら `before_bindings()` / `after_bindings()` を追加する。キーの割り当てはスクリプトではなく `bindings.tsv`（`settings.jsonc` の `bindings`）に書く。省略時は標準の割り当てを使う。スクリプトに Lua の `bindings` を書くとエラーになる。

`modifiers_policy` は、Ctrl・Alt・Win・Shift の扱い（`"hold"` が既定、`"pass"`）。`"pass"` は、押した時点で修飾キーをアプリへ渡し、bindings に無い Ctrl・Alt・Win 付きのキー（Ctrl+W など）をそのままアプリへ渡す。詳しくは [keyevent.md](keyevent.md)。

仕様・操作関数・配送・リピート・制限は **[keyevent.md](keyevent.md)** を参照。標準は [`examples/keyevent.lua`](../examples/keyevent.lua)、モードの例は [`examples/macros2.lua`](../examples/macros2.lua)。

## 辞書のモード

`special-characters/` の表や、`modes` に指定した辞書のみで変換するモードです。書き方は **[modes.md](modes.md)** を参照してください。

## 同時押しレイアウト（メジロ式）

ローマ字の代わりに、同時押しの和音でかなを入力する方式は、キー制御スクリプト `examples/mejiro.lua` を `keyevent` に指定して使う。読み方と設定は **[mejiro.md](mejiro.md)** を参照。

## 変換辞書と表示

bindings（キーの割り当て）は `bindings.tsv` に書く。標準値・書き方・コマンドの一覧は [keyevent.md](keyevent.md#bindings-の書き方) を参照。

```json
{
  "dictionaries": [
    { "format": "kakiume-binary", "path": "dictionaries/ipadic.kdict" }
  ],
  "appearance": {
    "preedit": { "foreground": "#202020", "background": "#FFF2B3", "underline": "solid" },
    "converting": { "foreground": "#FFFFFF", "background": "#3467B2", "underline": "bold" }
  }
}
```

（`settings.jsonc` と同じフォルダの `app/dictionaries/` 内に `.kdict` を、また `user/custom-dictionaries/` 内に `.tsv`（2列の `読み\t表記`、3列以上のユーザー辞書形式、5列の Mozc TSV 形式、UTF-8）か `.kdict` を置くと自動ですべて読み込む。`mozc.kdict` があれば先頭の土台になり、残りはファイル名順に統合する。特定の辞書を一時的に無効化したい場合は `"disabled_dictionaries": ["ut-neologd.kdict", "custom-dictionaries/my.tsv"]` のようにファイル名または相対パスを指定する。`dictionaries` 配列は `mecab-ipadic` やフォルダ外の辞書を追加で指定したいときに使う。）

- `kakiume-binary` は後述の `3pino-works kakiume` や Kakiume ツールで生成する移植可能なバージョン付きバイナリ。`app/dictionaries/` 内の `.kdict` や `dictionaries` 配列に複数ある場合は先頭を基準にして順番に統合する（後続の辞書は重複語をもとにコスト尺度を自動調整する。Mozc OSS辞書とIPADICは異なる品詞体系だが名詞IDなどへフォールバックして統合でき、Mozc OSSモデルどうしの併用を推奨）。`mecab-ipadic` を指定すると起動時にCSVを直接読み込む。IPADICの入力はディレクトリ内の `*.csv`（13列）と `matrix.def`。**CSVはUTF-8が必要**。`examples/ipadic-mini/` は接続確認用の極小CSV。ライブ結果を引き継ぐ場合は辞書経路から文節を区切る（`docs/zenz.md`）。辞書なしでもかな候補を表示する。コスト順のため、頻度・文脈を反映した自然な順位はまだ保証されない。読みと同じひらがなの表記も他の経路と同じコスト順で並ぶ（「そもそも」「やはり」のように、ひらがなが最も低コストならそれが第1候補）。辞書の経路として現れない場合だけ末尾に付ける。
- `dictionaries`、`disabled_dictionaries`、`conversion`、`learning`、`user_dictionary`、`appearance` は **`settings.jsonc` の直下**に指定する。`romaji.tsv` に書いても反映されない。色は `#RRGGBB`。色を省略するとOS標準色を使う。下線は色と独立して指定でき、色を無視するアプリでも対応していれば下線を表示する。OS／入力先アプリが表示属性を無視・簡略化する場合があり、すべてのアプリで同じ見た目になる保証はない。fcitx5アダプタは色・下線種別を適用しない（[fcitx5.md](fcitx5.md)）。

### 下線

`appearance.preedit.underline`（入力中・非選択文節）と `appearance.converting.underline`（選択中の変換文節）を別々に指定する。

| 値 | 下線 |
|---|---|
| `solid` | 実線 |
| `dotted` | 点線 |
| `bold` | 太線 |
| `wavy` | 波線 |
| `bold_wavy` | 太波線 |
| `none` | 下線を要求しない |

省略時は入力中が `solid`、選択文節が `bold`。既存の色だけの設定にもこの既定値を適用する。不明な値・文字列以外の指定は設定エラー。

```json
{
  "appearance": {
    "preedit": { "underline": "dotted" },
    "converting": { "underline": "bold_wavy" }
  }
}
```

（色を指定せず、下線だけで区別する例。）

WindowsはTSFの `lsStyle`（実線・点線・波線）と `fBoldLine`（太さ）で指定する。設定した文字色・背景色と下線をTSF属性へ渡し、省略した色と下線色は `TF_CT_NONE` で入力先に任せる。色対応の検出や、指定色が反映されたかどうかの判定は行わない。

### zenz・ライブ変換（標準）

`"conversion": {"backend": "zenz"}` が既定。GGUF モデルと上記の辞書を配置すると、入力中のライブ変換と文節別編集を併用できる。モデル未配置時は辞書へフォールバックし、辞書未設定時はかな入力のまま。モデルの取得・設定・ビルド依存関係・操作は **[docs/zenz.md](zenz.md)** を参照。辞書のみでライブ変換する場合は `"conversion": {"backend": "dictionary"}`。

### 変換履歴の学習

確定した変換を記録し、次の変換から優先する。既定で有効。履歴は `settings.jsonc` と同じフォルダの `app/learning.tsv` に追記する（初回の確定時に作成）。

```json
{
  "learning": {
    "enabled": true,
    "path": "learning.tsv",
    "zenz_margin": 2.0,
    "min_length": 3
  }
}
```

（すべて省略可。`path` は `settings.jsonc` からの相対パス・絶対パス・`~/...`。`zenz_margin` は学習した表記を zenz が上書きするのに必要な確信度（0〜100）。`min_length` は、読みがこの文字数に満たない文節は学習しない（1〜20）。）

- 候補を選び直した・カナ化した文節は強く、そのまま確定した文節は弱く学習する。そのまま確定した分は3回分で頭打ちになり、1回の手動選択を上回らない。時間による減衰はない。
- 隣り合う文節の組も学習する。例えば「ちちのおもい」を「父の想い」と確定すると、「父」「想い」に加えて「直前の文節が『父の』のときの おもい→想い」を記録し、直前が「父の」のときだけ追加で優先する（「彼のおもい」には効かない）。慣用表現や決まった言い回しに効く。組は、どちらかの文節を選び直していれば強く、そうでなければ弱く学習する。間に固定表記などがある文節同士は組にしない。直前の文節は、同じ入力内（ライブ変換）と文節編集中の前の文節（選択中の表記）を見る。前回確定した文字列は見ない。
- 学習するのはローマ字で打った通常の文節と、`default {script = "katakana"}` で打ったカタカナ。固定表記・OR入力・それらを含む文節、かなを含まない読み（記号など）、パスワード等の欄（Windows: TSF の入力スコープ、fcitx5: Password/Sensitive）では記録しない。読みを指定せずに入れた漢字（[keyevent.md](keyevent.md#漢字だけを指定する)）は、打ったかなと同じように扱う。
- 読みを指定せずに入れた漢字を含む文節は、打ったとおりの文字列（`速こうで` → 速攻で）で学習する。推測した読み（`そっこうで`）では覚えないので、かなで打ったときの候補は変わらない。漢字は 1 文字と数えるため、`速く`（2 文字）は `min_length` の既定では学習しない。漢字で終わる文節に次の文節が続くときは、2 つをまとめて 1 つの文節として学習する（次の文節のかなだけを覚えないようにするため）。
- 読みが `min_length`（既定 3）文字に満たない文節は学習しない。「き」「はし」のような短い文節は、打ち間違いの修正である可能性が高いため。文節の中の単語にも同じ基準を使う。学習しない文節も、次の文節との組では「直前の文節」として使う。`min_length = 1` で制限なし。
- 変換中に `forget_candidate`（標準 `Ctrl>Delete`）で、選択中の候補を含む**最後の確定1件**だけを履歴から消す。入力中は `forget_last`（標準 `Ctrl>Delete`）で、**直前に学習した確定**を確認のうえ消す（[keyevent.md](keyevent.md#forget_last)）。
- zenz 使用時、zenz の判断が学習と食い違っても、確信度の差が `zenz_margin`（学習の強さに比例）に満たなければ学習を優先する。`zenz_margin = 0` なら zenz が常に優先、大きくするほど学習が優先される。
- 同じ履歴ファイルを使う別プロセス（Windows では別アプリ）の学習は、新しい入力セッションの開始時や確定時に取り込む。
- 学習した文節・組の一覧・削除・全消去は [Kakiume ツール](tool.md#学習履歴) で行う（他のアプリにも反映される）。学習の一時停止（履歴は使い続けるが新しく記録しない）は、ツールまたは入力モードアイコンのメニューから切り替える。停止状態も履歴ファイルに記録し、すべてのアプリで共有する。
- `default {script = "katakana"}`（keyevent で Esc を押している間だけ指定する、など）で打ったカタカナは、変換せずに書いたとおり確定したものとして、**「確定」で数える**（候補を選び直した扱いにはしない）。単語ごとに学習し（辞書にカタカナ表記がある語は 1 語ずつ、「アメリカタイ」→「アメリカ」「タイ」）、辞書にない部分は 12 文字までを 1 つのまとまりにする。読みが `min_length` に満たない語は学習しない。続けて打った単語は組としても学習する。ひらがな（`script = "hiragana"`）は学習しない。
- `insert` で入れた文字列（固定表記・変換対象の文字列とも。読みを指定しない漢字を除く）、英字にした文節は学習しない（`hiragana` / `katakana` / `half_katakana` で選んだ表記は、ふつうの手動選択として学習する）。ただし `insert` した文字列は、その次の文節の「直前の文節」として組の学習には使う。
- 履歴は入力した文章の一部を含む平文ファイル。共有・同期する場合は注意する。ファイルを削除した場合は、IMEを使う全アプリ（Linux では fcitx5）の再起動後に反映する（[同期](#他のデバイスとの同期)している場合は戻る）。実行中にファイルを手で編集しない（追記以外の変更は全体を読み直すが、長さが増える置き換えは検出しない）。
- 両OSで同じ形式。辞書の品詞IDは保存しないので、辞書を替えても使える。

### ユーザー辞書

[Kakiume ツール](tool.md#ユーザー辞書)で登録した語を、辞書の語と同じように変換に使う。既定で有効。ファイルは `settings.jsonc` と同じフォルダの `user/user_dictionary.tsv`（無ければ空として扱う）。

```json
{
  "user_dictionary": {
    "enabled": true,
    "path": "user_dictionary.tsv",
    "zenz_margin": 10
  }
}
```

（すべて省略可。`path` は `settings.jsonc` からの相対パス・絶対パス・`~/...`。`zenz_margin` は、zenz が登録語を書き換えるのに必要な確信度の差（0〜100）。）

- 品詞は `名詞`・`名詞サ変`（「勉強」「設定」のように「する」が付く名詞）・`固有名詞`・`人名`・`地名`・`短縮よみ`。`名詞サ変` は、品詞表が `名詞サ変` の追加前に作られた辞書では普通の名詞として扱う（`3pino-works kakiume add-pos` で作り直すと本来の接続になる）。辞書の品詞表から接続IDを決めるため、品詞表の無い古い `.kdict` では使われない（`3pino-works kakiume add-pos` で追加する。[tool.md](tool.md#辞書の品詞表)）。
- 登録した語は、zenz の確信度の差が `zenz_margin`（既定 10）に届かないと書き換えられない。zenz は登録語を知らず、珍しい語では下書きが正しくても差が 8 前後になるため、`conversion.margin` や学習の保護（`learning.zenz_margin`、既定 2）より高くしてある。値の意味は [zenz.md](zenz.md) の `margin`。小さくすると zenz の判断が通りやすくなり、大きくすると登録語が固定される。
- 読み・表記に `|` を入れて語を前半と後半に分けられる（例: `でんし|きゅういん` / `電子|求引`）。後半は、前半が直前の文節に確定しているときだけ先頭に出る。各部分は、その読みの候補にも辞書の最良の語の次に加わる。書かなくても辞書の語で自動的に分ける。詳細は [tool.md](tool.md#ユーザー辞書)。
- ファイルが変わると、各アプリで新しい入力セッションを始めたときに読み直す。読めない行は読み飛ばす（入力は止めない）。
- 両OSで同じ形式。

### 辞書の事前コンパイル

Mozc OSSの `src/data/dictionary_oss/`（`dictionary00.txt`～`dictionary09.txt`、`id.def`、`connection_single_column.txt`）を入手した場合は、**同じ版のファイルを揃えて**コンパイルできる。Mozc OSSはGoogle日本語入力の非公開辞書とは異なり、語彙の多くはIPADIC由来。UT辞書・医歯薬・各種IMEテキスト辞書など Mozc 互換の TSV（5列の `読み\t左ID\t右ID\tコスト\t表記`、または 3〜4列の `読み\t表記\t品詞[\tコメント]`）は、`app/dictionaries/mozc.kdict` または Mozc OSS ディレクトリを基準にして `compile-tsv` で `.kdict` へ変換し、`~/.3pino-works/kakiume/app/dictionaries/` へ置くと自動で併用できる（SudachiDict 形式や n-gram には対応していない）。

```sh
mkdir -p ~/.3pino-works/kakiume/app/dictionaries
3pino-works kakiume compile-mozc /path/to/mozc/src/data/dictionary_oss ~/.3pino-works/kakiume/app/dictionaries/mozc.kdict
# 追加の Mozc 互換 TSV（UT辞書や IME ユーザー辞書 TSV）を .kdict へ変換:
3pino-works kakiume compile-tsv ~/.3pino-works/kakiume/app/dictionaries/mozc.kdict ~/.3pino-works/kakiume/app/dictionaries/ut.kdict /path/to/mozcdic-ut.txt
# 境界モデルがある場合は辞書と同じ id.def 由来の segmenter.dat を間に指定する:
3pino-works kakiume compile-mozc /path/to/mozc/src/data/dictionary_oss /path/to/segmenter.dat ~/.3pino-works/kakiume/app/dictionaries/mozc.kdict
3pino-works kakiume query ~/.3pino-works/kakiume/app/dictionaries/mozc.kdict きょうはいいてんきですね
# 読みの3文字目の後に境界を固定して検索:
3pino-works kakiume query-boundary ~/.3pino-works/kakiume/app/dictionaries/mozc.kdict きょうはいいてんきですね 3
```

`segmenter.dat` は [JapaneseKeyboard](https://github.com/KazumaProject/JapaneseKeyboard) がMozcの `boundary.def` / `segmenter.def` と `id.def` から生成している MSGM v1形式。**辞書の `id.def` と生成元の `id.def` が一致することを確認する**（サイズだけでは判別できない）。同梱すると境界フラグに応じて単語の接頭・接尾ペナルティを加える。全文変換の候補列挙は前向きDP＋後ろ向きA*で行い、かな候補を最後に残す。Spaceで最新のライブ結果の区切りを引き継ぎ、未到着なら結果を待って文節編集へ入る。`Shift>Left` でフォーカス中の文節を1文字縮めて右側を別文節に分割し、`Shift>Right` で右隣の文節から1文字取り込む（1文字文節を取り込むと結合）。読みと固定表記の対応が不明な内部では分割せず、対応の取れるまとまりを移動する。`Left` / `Right` は文節間のフォーカス移動。Space / ↑ / ↓ は**フォーカス中の文節の候補だけ**を選ぶ。`Henkan` は同文節をカタカナ候補に切り替え、Enterで全文を確定する。候補ウィンドウはフォーカス中の文節の候補だけを表示する。未確定文字列では対象文節に `appearance.converting`、それ以外の文節に `appearance.preedit` の色を使う（入力先アプリがTSFの表示属性に対応する場合）。変更していない文節の選択は維持し、拡縮した文節は再検索する。Escapeで全文を変換前に戻す。境界をまたぐ辞書語は使わない。辞書に一致する固定語を含む範囲では通常文節間も接続コストとMozc境界ペナルティを含めて評価する。それ以外は各文節の独立検索で、文節間の連接コストは共有しない。文節境界は Mozc の許可フラグで厳密には制限しない。ライブ結果の辞書経路から自動分割する。既存の辞書（v1〜v3）も読み込める。現在の形式（v4）はユーザー辞書用の品詞表を含む。古い辞書には `3pino-works kakiume add-pos` で追加できる（[tool.md](tool.md#辞書の品詞表)）。`settings.jsonc` の `dictionaries` を `[{"format": "kakiume-binary", "path": "dictionaries/mozc.kdict"}]` に変更する。Windowsでも `3pino-works kakiume compile-mozc <Mozc辞書フォルダ> [segmenter.dat] <出力.kdict>` が使える。元データと参照実装のライセンス表記を確認し、生成ファイルと共に管理すること。

IPADICを使う場合、元データがEUC-JPなら**各CSVのみ** UTF-8へ変換し、`matrix.def` はそのままコピーする。Linuxの例（ライセンス条件を確認して入手したIPADICのディレクトリを `$src` に指定）:

```sh
src=/path/to/ipadic
mkdir -p ~/.3pino-works/kakiume/user/ipadic-utf8 ~/.3pino-works/kakiume/app/dictionaries
cp "$src/matrix.def" ~/.3pino-works/kakiume/user/ipadic-utf8/
for f in "$src"/*.csv; do iconv -f EUC-JP -t UTF-8 "$f" > ~/.3pino-works/kakiume/user/ipadic-utf8/"$(basename "$f")"; done
3pino-works kakiume compile ~/.3pino-works/kakiume/user/ipadic-utf8 ~/.3pino-works/kakiume/app/dictionaries/ipadic.kdict
3pino-works kakiume query ~/.3pino-works/kakiume/app/dictionaries/ipadic.kdict わたしはがくせいです
```

Windowsでは `3pino-works kakiume compile <UTF-8 CSVフォルダ> <出力.kdict>` を使用できる。生成した `.kdict` は同じ形式でWindows/Ubuntuの双方から読み込める。`settings.jsonc` の `dictionaries` を上記の `kakiume-binary` 指定に変更する。辞書ファイルと元辞書のライセンス表記は自身で管理すること（辞書はリポジトリに同梱しない）。破損・未対応バージョンのバイナリはエラーとして拒否する。
