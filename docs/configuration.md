# 設定ファイル

Windows・Linux ともに、起動時にユーザーのホームディレクトリにある `~/.kakiume/settings.lua` を読み込む。Windows の `~` は `%USERPROFILE%`、Linux では `$HOME`。同じ設定ファイル一式を両環境へコピーして利用できる。変更の反映方法は OS で異なる（下記「Windows と Linux の違い」）。

## Windows と Linux の違い

設定ファイル（`settings.lua`・`romaji.lua`・辞書・モデル）は両 OS で共通。違うのは設定の置き場所の `~`、IME の動作するプロセス、変更の反映方法。

| | Windows | Linux (fcitx5) |
|---|---|---|
| `~` | `%USERPROFILE%` | `$HOME` |
| アダプター | TSF DLL（[windows.md](windows.md)） | fcitx5 アドオン（[fcitx5.md](fcitx5.md)） |
| IME が動くプロセス | 入力先のアプリごと（DLL が各プロセスへ読み込まれる） | fcitx5 の常駐プロセス1つ |
| 設定を読むタイミング | プロセス内で最初に読み込んだ設定を共有 | fcitx5 の起動時 |
| 設定変更の反映 | **入力先アプリの完全な再起動**（DLL 更新は不要） | **fcitx5 の再起動**（アプリの再起動は不要） |
| `appearance`（色・下線種別） | TSF 表示属性で適用（入力先アプリの対応に依存） | 適用しない |

Linux で fcitx5 を再起動する方法は環境による。

- **KDE Plasma (Wayland)**: fcitx5 は KWin が起動して入力メソッドとして接続する（`kwinrc` の `[Wayland] InputMethod=fcitx5-wayland-launcher`）。`fcitx5 -r` や手動起動した fcitx5 は KWin と接続されず、**どのアプリでも日本語が入力できなくなる**。再起動は「システム設定 → キーボード → 仮想キーボード」で一度「なし」にして適用し、もう一度 Fcitx 5 を選んで適用する。または再ログインする。
- **それ以外（X11 など）**: `fcitx5-remote -r` または fcitx5 の再起動で足りる。

どちらの OS でも、構文エラー・ファイルの不在は起動時に通知する。

`settings.lua` と `romaji` の定義が必要。`romaji` に文字変換表全体を指定する。編集の出発点には [`examples/romaji.lua`](../examples/romaji.lua) をコピーして使える。構文エラー・指定ファイルの不在は起動時に通知する。GGUFモデルの不在・推論エラー時には辞書変換を使う。

```lua
-- ~/.kakiume/settings.lua
return {
  romaji = "romaji.lua", -- このファイルからの相対パス
  -- keyevent = "mykeys.lua", -- 独自制御が必要な場合だけ指定。省略時は同梱版
  -- dictionaries = {{format="mecab-ipadic", path="ipadic-utf8"}}, -- 任意
}
```

`romaji` はテーブル全体または1ファイルのパスを指定する。`bindings` と同様に表全体を置き換え、書いた規則だけを使う。`romaji = {}` は空の文字変換表。キー制御は任意の `keyevent` スクリプトへ定義する。相対パスは `settings.lua` のあるフォルダーが基準。

```lua
-- ~/.kakiume/romaji.lua
return {
  romaji = {
    WI = "うぃ",
    KA = "か",
  },
}
```

上の例で使える規則は `WI` と `KA` の2個。通常の日本語配列を使うなら、全規則を含む `examples/romaji.lua` をコピーして編集する。

連続入力はキーの名前を連結して書く（長さの上限はない）。英字は `A`～`Z`、数字は `N0`～`N9`、Fキーは `F1`～`F24`。`F12` はF12、`F1N2` はF1と数字2の連続。`EnterA` はEnterを離してからAを押す連続入力。特殊キーの連続は物理入力で認識し、不一致の保留キー列は順にアプリへ配送する。bindingsを優先するため、Enterを連続規則に使うときはEnterの単独bindingも調整する。

`L+A` は順不同、`L>A` は押下順を指定した組み合わせ。OS修飾キーには `Shift>Left`、`Ctrl>J` のように `>` を使う。[キー名](key-names.md)を参照。

```lua
-- romaji.lua: この例で使う規則全体
return {
  romaji = {
    KA = "か",               -- 入力を消費して出力
    KK = {"っ", "k"},      -- kk を消費し「っ」を出力、k を次の入力に残す
    NK = {"ん", "k"},      -- nk → んk、さらに a で「んか」
    NN = "ん",              -- n を2文字消費して「ん」（残す入力なし）
    N = {final = "ん"},    -- 入力中は n、Enter や convert で「ん」
  },
}
```

記号は `{candidates = {"表示する第1候補", "第2候補", ...}}` と書くと、最初の候補を未確定表示に使い、変換中は残りを Space / ↑ / ↓ で選べる（最大9件）。`examples/romaji.lua` に標準の記号一覧がある。例えば `Exclam = {candidates={"！", "‼", "❗"}}`、`ExclamQuestion = {candidates={"⁉"}}`、`PeriodPeriodPeriod = {candidates={"…"}}`。`!?`・`?!`・`+-`・`...` は入力時にはそれぞれ `！？`・`？！`・`＋ー`・`。。。` と表示し、変換候補に `⁉`・`⁈`・`±`・`…` を出す（連続入力）。`[]`・`()` は下記の開閉ペアとして扱う。記号に続く通常の文章も入力でき、変換候補は末尾の記号を差し替える。括弧は開閉を組にして `LbracketRbracket = {pairs = {{"「", "」"}, {"『", "』"}, {"【", "】"}}}` のように設定する。`[]` なら「」を表示し、「か」なら `【か】` のように**両端を一緒に**変換する。ユーザーがペアを上書きすると単独の `[` と `]` の表示・候補もそのペアに合わせる。同じファイルで単独のキーを明示した場合はその指定を優先する。開き・閉じの片側だけを上書きする場合は、ペア規則も合わせて更新すること。`examples/romaji.lua` に `[]` と `()` の開閉ペアを定義している。ユーザーが同じキーを通常の文字列で上書きすれば、そのキーの候補指定はなくなる。

文字変換は、その位置から適用できる最長の規則を選ぶ。`Comma` と `CommaA` の両方を定義すると、`,a` には `CommaA` を適用する。末尾専用の `{final = ...}` は確定・変換開始時に適用する。`{出力, 残す入力}` の残りは、キーより短い小文字ASCIIローマ字列（`-` / `'` も可）とする。同じ文字列キーを二度定義するとLuaが後の値で上書きする。`A+B` と `B+A` 等、正規化後の重複は設定エラー。

パスは絶対パス、`~/...`、または `settings.lua` のあるフォルダーからの相対パスを指定できる。`settings.lua` と各 `romaji` ファイルは独立した実行環境で評価し、`return` したテーブルを読む。キー制御スクリプトは別で、グローバル関数を定義し、入力コンテキストごとのVMを保持する。いずれもファイル操作・モジュール読み込み機能を公開せず、命令数・メモリ・ファイルサイズを制限する。

## 変換しない拡張入力

連続入力・コード入力のどちらも `{text = "表記", convert = false}` で固定表記を挿入できる。同じ文字列を通常のローマ字で入力した場合には影響しない。任意の `reading` を付けて漢字の読みを保存できる。

```lua
return {
  romaji = {
    ["L>D"] = {text = "ない", convert = false},
    ["L>K"] = {text = "感じ", reading = "かんじ", convert = false},
    ["L>J"] = {text = "漢字", reading = "かんじ", convert = false},
    ZZ = {text = "ない", convert = false}, -- z → z の連続入力でも同じ形式
    ["L>T"] = {text = "ないといけない", reading = "ないといけない", restruct = true},
  },
}
```

`L>D` は **Lを押して保持し、Dを押して先に離す**順序付きコード。`examples/extended-romaji.lua` に最小の設定例がある。`text` は空でない UTF-8 文字列。`text` 形式の `convert` は省略時 `false`（固定表記）、`true` で通常変換。通常の文字列形式の規則は変換対象になる。`reading` は `convert = false`（省略を含む）のときだけ指定でき、空でない UTF-8 文字列とする。読み・表記が辞書の語と一致すると、その語の品詞ID・単語コスト・接続コストを使い、固定表記を保ったまま前後の通常文節の候補順位に反映する。読みを省略したひらがなの固定表記は、その表記を読みとして使う（長音・繰り返し記号も可）。漢字の読みは推測しない。`restruct=false` で一致する辞書語がない固定入力は検索の境界にする。

`restruct` は真偽値で、内部分割と前後との結合の許可を指定する。既定値は `convert` と同じ。`convert=false, restruct=true` なら固定表記を保護しつつ辞書経路で単語・文節を再構成する。混合文節の通常部分は変換でき、固定部分だけを保持する。読み・表記の対応は辞書の一致経路を使い、対応不明の内部は分割しない。`restruct=false` は一つの編集単位を保持する指定で、辞書への単語登録は行わない。`text` 形式と `candidates` / `pairs` / `final` / 継続規則は同じ規則内で併用しない。不明なフィールドや型の違いは設定エラーとなる。

固定表記は**その入力から生成された範囲だけ**に適用する。例えば「わから」＋固定「ない」は、前半を変換しても後半が「無い」「内」にはならない。入力時にアプリへ確定せず、Enter 等で全文を確定するまで編集できる。

- 表示・編集上は固定範囲の前後を別文節にする。辞書に一致する固定語は同じラティスで前後と接続して評価するが、固定範囲をまたぐ辞書語・別表記・未知文字の経路は許可しない。候補・カタカナ化の対象は通常部分だけ。Left / Right の文節フォーカスは固定範囲を飛ばす。
- 文節長変更は固定範囲を取り込まない。通常文節を縮めて固定範囲の直前に別の通常文節を作ることはできる。
- 固定部分だけなら Space の変換操作は表記を保つだけで、候補窓を開かない。
- Escape による変換取消後も固定属性と読みを保持する。入力中のBackspaceは元の入力の末尾1文字を削除し、固定範囲の残りも固定のまま。その表記を削った場合、対応が不明になる読みは取り除く。全文削除は属性も破棄する。
- 固定範囲をまたぐ括弧は片側だけ変更しない。両端を一緒に置換できない場合、括弧の別表記候補を出さない。

### 固定語を使った文脈評価

例えば通常入力「いか」＋固定「ない」では、「ない」との接続コストを含めて「行か」「以下」などを順位付けする。複数の品詞IDを持つ同じ固定語は、すべて候補経路として残す。読みが同じでも別表記の語のIDを借りない。辞書のモデルにある情報だけを使い、MozcとIPADICのIDは混ぜない。

フォーカス文節の各候補は、周囲の通常文節と固定語を含む**最も低コストの全文経路**で順位付けする。文節境界は保ち、前後の表示やユーザー選択を勝手に変更しない。他の通常文節で手動選択した表記を制約として検索し直す処理は未実装。記号候補を優先する。未知の固定語の位置で文脈評価を区切り、その隣の範囲に既知の固定語がなければ独立検索へ戻る。文脈範囲が256文字を超える場合も独立検索へ戻る。`restruct=true` の固定句は、表記に一致する複数語の経路と各語の品詞IDで解析する。

新しい人工辞書は作らず、手元の `.kdict` で順位比較と固定表記の保持を確認する任意テストを用意している：

```sh
KAKIUME_TEST_DICTIONARY=/path/to/mozc.kdict cargo test --manifest-path core/Cargo.toml fixed_context_with_real_dictionary -- --ignored --nocapture
```

## 複数の読みから変換するOR入力

`alternatives` に複数の読みを優先順で指定する。

```lua
return {
  romaji = {
    ["L>R"] = {alternatives = {"かえりたい", "かえたい"}},
  },
}
```

- 入力中は先頭の読みを表示する。変換せずEnterなら「かえりたい」を確定する。
- 変換時は各読みから候補を作り、同じ表記を除いて最大9件にまとめる。各読みの第1候補を設定順で並べ、次に第2候補、と交互に取り込む。実際のMozc辞書で「帰りたい」「変えたい」の両方を確認している。
- OR範囲は1つの分割できない文節。前後の通常部分は分割できるが、OR範囲を削ったり隣の文節へ取り込んだりはできない。
- BackspaceはOR範囲を丸ごと削除する。上の `L>R` では「かえりたい」全体を削除する。
- 変換取消では先頭の読みの表示に戻り、他の読み・OR範囲・固定属性を保持する。`katakana` コマンド（標準では変換中のHenkan）は先頭の読みを使う。

通常・固定・OR入力を組み合わせる場合はLuaで `insert()` を順に呼ぶ。

```lua
function keyevent()
    if key == "T" and modifiers.L then
        insert {alternatives = {"かえり", "かえ"}}
        insert {text = "たい", convert = false}
    else
        default()
    end
end
```

`alternatives` は重複のない非空・NULなしUTF-8文字列を2～9件、各16 KiBまで。OR範囲と固定範囲を別々に保持し、「帰りたい」「変えたい」のように組み合わせて確定する。

複数のOR範囲がある場合、各範囲を独立に選ぶ。文脈検索では選択中のOR範囲の読みを差し替え、隣のOR範囲は先頭の読みを使う。全OR範囲の読みの組み合わせを一括評価する処理はまだ行わない。

## Lua のキー制御

`keyevent = "keyevent.lua"` で制御スクリプトを指定する。通常文字の表は `romaji.lua` のまま継続する。新スクリプトには引数なしの `keyevent()` を定義し、必要なら `bindings`、`before_bindings()` / `after_bindings()` を追加する。`bindings` の省略時は標準の割り当てを使う。

仕様・操作関数・配送・リピート・制限は **[keyevent.md](keyevent.md)** を参照。標準は [`examples/keyevent.lua`](../examples/keyevent.lua)、モードの例は [`examples/macros2.lua`](../examples/macros2.lua)。

## 同時押しレイアウト（メジロ式）

ローマ字の代わりに、同時押しの和音でかなを入力する方式は、キー制御スクリプト `examples/mejiro.lua` を `keyevent` に指定して使う。読み方と設定は **[mejiro.md](mejiro.md)** を参照。

## 変換辞書とキーバインド

bindings は制御スクリプトのコンテキスト別テーブルとして定義する。指定すると表全体を置き換え、省略時は標準の表を使う。以下はカスタム例。標準値・照合時のShift記号の例外・コマンドの適用条件は [keyevent.md](keyevent.md) を参照。

```lua
-- keyevent.lua
bindings = {
  input = {Space="convert", Enter="commit", Backspace="delete_char", Escape="delete_all",
           Muhenkan="ime_off"},
  imeoff = {Henkan="ime_on"},
  conversion = {Space="candidate_next", Enter="commit", Escape="cancel",
                ["Shift>Left"]="segment_shorter", ["Shift>Right"]="segment_longer"},
}
function keyevent() default() end
```

```lua
-- settings.lua の return {...} の中
dictionaries = {
  { format = "kakiume-binary", path = "ipadic.kdict" }, -- 事前コンパイル済みを推奨
},
appearance = {
  preedit = { foreground = "#202020", background = "#FFF2B3", underline = "solid" },
  converting = { foreground = "#FFFFFF", background = "#3467B2", underline = "bold" },
},
```

- 同時押しは `+` で順不同、`>` で段階順を指定する。キー数に上限はない（同じキーは重複できない）。解放時に主キーと修飾キーを正確に照合する。A↓B↓A↑B↑は単押し2回、A↓B↓B↑A↑はA修飾のB。修飾付き入力に単独バインドを無条件適用しない。記号は現在の配列に従い、キー名は [key-names.md](key-names.md) を参照。
- `context` は `input`（入力中）、`conversion`（文節編集中）、`imeoff`（IMEオフ）。`command` は `convert`、`candidate_next`、`candidate_prev`、`segment_shorter`、`segment_longer`、`focus_prev`、`focus_next`、`delete_char`、`delete_all`、`ime_off`、`ime_on`、`katakana`、`hiragana`、`commit`、`cancel`、`forget_candidate`。キー名は `docs/key-names.md` の名前に加え、`Enter`、`Backspace`、`Escape`、`Up`、`Down`、`Left`、`Right`、`Henkan`、`Muhenkan` を指定できる。異なるキー表記が同一コンテキストの同じ組み合わせへ正規化されるとエラー。bindings はローマ字表・`keyevent()` より常に優先する。入力が空等でコマンドを適用できない場合は `default()` へ戻す。配送切り替えの `modifiers_pass` / `modifiers_hold` も利用できる。
- 入力中の `passthrough` 指定キー（既定は矢印とBackspace）は、bindings に一致しなければフックを呼ばずアプリへそのまま渡す。長押しもできる。詳細は [keyevent.md](keyevent.md#入力中にアプリへそのまま渡すキー)。
- 既定では入力中の Backspace (`delete_char`) は元の入力の末尾1文字を消し（OR範囲は丸ごと）、Escape (`delete_all`) は未確定文字列を破棄する。いずれも確定しない。`ime_off` は未確定入力を全消去して英語モードへ切り替え、`Henkan` (`ime_on`) で再開できる（入力がない状態でも受け付ける）。変換中の `katakana` は読みを全角カタカナの候補にして選択する。Enter 等で確定するまで入力欄に確定しない。IMEオフ状態は入力コンテキストごとに保持する。
- Space も他の保持キーと同じ。複合規則の先頭になる場合、単独コマンドは解放時まで保留され、`Space+E` 等が成立した場合は実行しない。単独バインドを使わず押したSpaceは通常の半角スペースとして扱う。Enter・Backspace の動作も `bindings` の設定のみで決まり、コアには専用の削除・確定イベントはない。
- `kakiume-binary` は後述のCLIで生成する移植可能なバージョン付きバイナリ。Mozc OSS辞書とIPADICはそれぞれの接続行列・IDを持つ別モデルとして扱う（**まだ1つのラティスへの統合は未実装**）。まずMozc OSSモデル単独を推奨。`mecab-ipadic` を指定すると起動時にCSVを直接読み込む。IPADICの入力はディレクトリ内の `*.csv`（13列）と `matrix.def`。**CSVはUTF-8が必要**。`examples/ipadic-mini/` は接続確認用の極小CSV。複数辞書は未実装（変換履歴の学習は下記）。ライブ結果を引き継ぐ場合は辞書経路から文節を区切る（`docs/zenz.md`）。辞書なしでもかな候補を表示する。コスト順のため、頻度・文脈を反映した自然な順位はまだ保証されない。
- `dictionaries`、`conversion`、`learning`、`user_dictionary`、`appearance` は **`settings.lua` の直下**に指定する。`romaji.lua` に書いても反映されない。色は `#RRGGBB`。色を省略するとOS標準色を使う。下線は色と独立して指定でき、色を無視するアプリでも対応していれば下線を表示する。OS／入力先アプリが表示属性を無視・簡略化する場合があり、すべてのアプリで同じ見た目になる保証はない。fcitx5アダプターは色・下線種別を適用しない（[fcitx5.md](fcitx5.md)）。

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

```lua
-- 色を指定せず、下線だけで区別する例（settings.lua の return 内）
appearance = {
  preedit = { underline = "dotted" },
  converting = { underline = "bold_wavy" },
},
```

WindowsはTSFの `lsStyle`（実線・点線・波線）と `fBoldLine`（太さ）で指定する。設定した文字色・背景色と下線をTSF属性へ渡し、省略した色と下線色は `TF_CT_NONE` で入力先に任せる。色対応の検出や、指定色が反映されたかどうかの判定は行わない。

### zenz・ライブ変換（標準）

`conversion = {backend = "zenz"}` が既定。GGUF モデルと上記の辞書を配置すると、入力中のライブ変換と文節別編集を併用できる。モデル未配置時は辞書へフォールバックし、辞書未設定時はかな入力のまま。モデルの取得・設定・ビルド依存関係・操作は **[docs/zenz.md](zenz.md)** を参照。辞書のみでライブ変換する場合は `conversion = {backend = "dictionary"}`。

### 変換履歴の学習

確定した変換を記録し、次の変換から優先する。既定で有効。履歴は `settings.lua` と同じフォルダーの `learning.tsv` に追記する（初回の確定時に作成）。

```lua
-- settings.lua の return {...} の中（すべて省略可）
learning = {
  enabled = true,
  path = "learning.tsv",  -- settings.lua からの相対パス、絶対パス、~/... も可
  zenz_margin = 2.0,      -- 学習した表記を zenz が上書きするのに必要な確信度（0〜100）
},
```

- 候補を選び直した・カナ化した文節は強く、そのまま確定した文節は弱く学習する。そのまま確定した分は3回分で頭打ちになり、1回の手動選択を上回らない。時間による減衰はない。
- 隣り合う文節の組も学習する。例えば「ちちのおもい」を「父の想い」と確定すると、「父」「想い」に加えて「直前の文節が『父の』のときの おもい→想い」を記録し、直前が「父の」のときだけ追加で優先する（「彼のおもい」には効かない）。慣用表現や決まった言い回しに効く。組は、どちらかの文節を選び直していれば強く、そうでなければ弱く学習する。間に固定表記などがある文節同士は組にしない。直前の文節は、同じ入力内（ライブ変換）と文節編集中の前の文節（選択中の表記）を見る。前回確定した文字列は見ない。
- 学習するのは通常の文節だけ。固定表記・OR入力・それらを含む文節、かなを含まない読み（記号など）、パスワード等の欄（Windows: TSF の入力スコープ、fcitx5: Password/Sensitive）では記録しない。
- 変換中に `forget_candidate`（標準 `Ctrl>Delete`）で、選択中の候補を含む**最後の確定1件**だけを履歴から消す（[keyevent.md](keyevent.md)）。
- zenz 使用時、zenz の判断が学習と食い違っても、確信度の差が `zenz_margin`（学習の強さに比例）に満たなければ学習を優先する。`zenz_margin = 0` なら zenz が常に優先、大きくするほど学習が優先される。
- 同じ履歴ファイルを使う別プロセス（Windows では別アプリ）の学習は、新しい入力セッションの開始時や確定時に取り込む。
- 学習した文節・組の一覧・削除・全消去は [kakiume ツール](tool.md#学習履歴) で行う（他のアプリにも反映される）。
- 履歴は入力した文章の一部を含む平文ファイル。共有・同期する場合は注意する。ファイルを削除した場合は、IMEを使う全アプリ（Linux では fcitx5）の再起動後に反映する。実行中にファイルを手で編集しない（追記以外の変更は全体を読み直すが、長さが増える置き換えは検出しない）。
- 両OSで同じ形式。辞書の品詞IDは保存しないので、辞書を替えても使える。

### ユーザー辞書

[kakiume ツール](tool.md#ユーザー辞書)で登録した語を、辞書の語と同じように変換に使う。既定で有効。ファイルは `settings.lua` と同じフォルダーの `user_dictionary.tsv`（無ければ空として扱う）。

```lua
-- settings.lua の return {...} の中（すべて省略可）
user_dictionary = {
  enabled = true,
  path = "user_dictionary.tsv",  -- settings.lua からの相対パス、絶対パス、~/... も可
},
```

- 品詞は `名詞`・`固有名詞`・`人名`・`地名`・`短縮よみ`。辞書の品詞表から接続IDを決めるため、品詞表の無い古い `.kdict` では使われない（`kakiume-dict add-pos` で追加する。[tool.md](tool.md#辞書の品詞表)）。
- ファイルが変わると、各アプリで新しい入力セッションを始めたときに読み直す。読めない行は読み飛ばす（入力は止めない）。
- 両OSで同じ形式。

### 辞書の事前コンパイル

Mozc OSSの `src/data/dictionary_oss/`（`dictionary00.txt`～`dictionary09.txt`、`id.def`、`connection_single_column.txt`）を入手した場合は、**同じ版のファイルを揃えて**コンパイルできる。Mozc OSSはGoogle日本語入力の非公開辞書とは異なり、語彙の多くはIPADIC由来。追加辞書・n-gramはまだ未実装。

```sh
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- compile-mozc /path/to/mozc/src/data/dictionary_oss ~/.kakiume/mozc.kdict
# 境界モデルがある場合は辞書と同じ id.def 由来の segmenter.dat を間に指定する:
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- compile-mozc /path/to/mozc/src/data/dictionary_oss /path/to/segmenter.dat ~/.kakiume/mozc.kdict
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- query ~/.kakiume/mozc.kdict きょうはいいてんきですね
# 読みの3文字目の後に境界を固定して検索:
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- query-boundary ~/.kakiume/mozc.kdict きょうはいいてんきですね 3
```

`segmenter.dat` は [JapaneseKeyboard](https://github.com/KazumaProject/JapaneseKeyboard) がMozcの `boundary.def` / `segmenter.def` と `id.def` から生成している MSGM v1形式。**辞書の `id.def` と生成元の `id.def` が一致することを確認する**（サイズだけでは判別できない）。同梱すると境界フラグに応じて単語の接頭・接尾ペナルティを加える。全文変換の候補列挙は前向きDP＋後ろ向きA*で行い、かな候補を最後に残す。Spaceで最新のライブ結果の区切りを引き継ぎ、未到着なら結果を待って文節編集へ入る。`Shift>Left` でフォーカス中の文節を1文字縮めて右側を別文節に分割し、`Shift>Right` で右隣の文節から1文字取り込む（1文字文節を取り込むと結合）。読みと固定表記の対応が不明な内部では分割せず、対応の取れるまとまりを移動する。`Left` / `Right` は文節間のフォーカス移動。Space / ↑ / ↓ は**フォーカス中の文節の候補だけ**を選ぶ。`Henkan` は同文節をカタカナ候補に切り替え、Enterで全文を確定する。候補窓はフォーカス中の文節の候補だけを表示する。未確定文字列では対象文節に `appearance.converting`、それ以外の文節に `appearance.preedit` の色を使う（入力先アプリがTSFの表示属性に対応する場合）。変更していない文節の選択は維持し、拡縮した文節は再検索する。Escapeで全文を変換前に戻す。境界をまたぐ辞書語は使わない。辞書に一致する固定語を含む範囲では通常文節間も接続コストとMozc境界ペナルティを含めて評価する。それ以外は各文節の独立検索で、文節間の連接コストは共有しない。文節境界をMozcの許可フラグで厳密に制限する処理も未実装。ライブ結果の辞書経路から自動分割する。既存の辞書（v1〜v3）も読み込める。現在の形式（v4）はユーザー辞書用の品詞表を含む。古い辞書には `kakiume-dict add-pos` で追加できる（[tool.md](tool.md#辞書の品詞表)）。`settings.lua` の `dictionaries` を `{{format="kakiume-binary", path="mozc.kdict"}}` に変更してアプリを再起動する。Windowsでも `build/windows-x64/kakiume-dict.exe compile-mozc <Mozc辞書フォルダー> [segmenter.dat] <出力.kdict>` が使える。元データと参照実装のライセンス表記を確認し、生成ファイルと共に管理すること。

IPADICを使う場合、元データがEUC-JPなら**各CSVのみ** UTF-8へ変換し、`matrix.def` はそのままコピーする。Linuxの例（ライセンス条件を確認して入手したIPADICのディレクトリを `$src` に指定）:

```sh
src=/path/to/ipadic
mkdir -p ~/.kakiume/ipadic-utf8
cp "$src/matrix.def" ~/.kakiume/ipadic-utf8/
for f in "$src"/*.csv; do iconv -f EUC-JP -t UTF-8 "$f" > ~/.kakiume/ipadic-utf8/"$(basename "$f")"; done
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- compile ~/.kakiume/ipadic-utf8 ~/.kakiume/ipadic.kdict
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- query ~/.kakiume/ipadic.kdict わたしはがくせいです
```

Windowsでは `build/windows-x64/kakiume-dict.exe compile <UTF-8 CSVフォルダー> <出力.kdict>` を使用できる。生成した `.kdict` は同じ形式でWindows/Ubuntuの双方から読み込める。`settings.lua` の `dictionaries` を上記の `kakiume-binary` 指定に変更してアプリを再起動する。辞書ファイルと元辞書のライセンス表記は自身で管理すること（辞書はリポジトリに同梱しない）。破損・未対応バージョンのバイナリはエラーとして拒否する。

C ABI では `kakiume_context_create_with_settings(path)` に UTF-8 の明示的な設定パスを渡せる（未存在ならエラー）。`kakiume_last_error()` は設定・Lua実行等のエラーを返す。物理打鍵には押下・解放の両方を渡し、再送キューも処理する。詳細はヘッダーと [keyevent.md](keyevent.md) を参照。
