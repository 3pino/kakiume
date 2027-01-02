# Lua によるキー制御

最終更新: v0.11.26

通常の文字変換表は `romaji.tsv`、キーの割り当て（bindings）は `bindings.tsv`、キー制御は `keyevent` スクリプトに分離する。

```json
{
  "romaji": "romaji.tsv",
  "bindings": "bindings.tsv",
  "keyevent": "keyevent.lua"
}
```

（`~/.3pino-works/kakiume/settings.jsonc`。`bindings`・`keyevent` は `settings.jsonc` からの相対パス。`bindings` は省略でき、省略すると標準の割り当てを使う。）

`keyevent` 未指定時は [`examples/keyevent.lua`](../examples/keyevent.lua) の同梱版を使う。独自制御は `keyevent` に任意のファイル名を指定する。制御スクリプトにはグローバルな `keyevent()` と、必要に応じてフックを定義する。[`examples/macros2.lua`](../examples/macros2.lua) は独自制御のサンプル。

## 標準の bindings

候補ウィンドウの番号は、`candidate_1`〜`candidate_10` に割り当てたキーを出す（キーがなければ出さない）。標準は数字キーで、[番号キー](#番号キー)のとおり `bindings.tsv` に書かなくても効く。辞書のモードで打っている間は、数字は読みに入る。

以下は標準の割り当て（同梱の [`examples/bindings.tsv`](../examples/bindings.tsv) と [`examples/candidate-bindings.tsv`](../examples/candidate-bindings.tsv)）。`settings.jsonc` の `bindings` に自分のファイルを指定すれば、番号キーを除く表全体が置き換わる。

| context | キー | コマンド |
|---|---|---|
| `input` | `Space` | `convert` |
| `input` | `Muhenkan` | `ime_off` |
| `input` | `Zenhan` | `ime_off` |
| `input` | `Enter` | `commit` |
| `input` | `Backspace` | `delete_char` |
| `input` | `Escape` | `delete_all` |
| `input` | `Ctrl>Delete` | `forget_last` |
| `input` | `Ctrl>F7` | `register_word` |
| `input` | `F6` | `hiragana` |
| `input` | `F7` | `katakana` |
| `input` | `F8` | `half_katakana` |
| `input` | `F9` | `alphabet` |
| `input` | `F10` | `half_alphabet` |
| `imeoff` | `Henkan` | `ime_on` |
| `imeoff` | `Zenhan` | `ime_on` |
| `conversion` | `Space` | `candidate_next` |
| `conversion` | `Down` | `candidate_next` |
| `conversion` | `Up` | `candidate_prev` |
| `conversion` | `N1` | `candidate_1` |
| `conversion` | `N2` | `candidate_2` |
| `conversion` | `N3` | `candidate_3` |
| `conversion` | `N4` | `candidate_4` |
| `conversion` | `N5` | `candidate_5` |
| `conversion` | `N6` | `candidate_6` |
| `conversion` | `N7` | `candidate_7` |
| `conversion` | `N8` | `candidate_8` |
| `conversion` | `N9` | `candidate_9` |
| `conversion` | `N0` | `candidate_10` |
| `conversion` | `Henkan` | `katakana` |
| `conversion` | `Zenhan` | `ime_off` |
| `conversion` | `Left` | `focus_prev` |
| `conversion` | `Right` | `focus_next` |
| `conversion` | `Shift>Left` | `segment_shorter` |
| `conversion` | `Shift>Right` | `segment_longer` |
| `conversion` | `Enter` | `commit` |
| `conversion` | `Escape` | `cancel` |
| `conversion` | `Backspace` | `cancel` |
| `conversion` | `Ctrl>Delete` | `forget_candidate` |
| `conversion` | `Ctrl>F7` | `register_word` |
| `conversion` | `F6` | `hiragana` |
| `conversion` | `F7` | `katakana` |
| `conversion` | `F8` | `half_katakana` |
| `conversion` | `F9` | `alphabet` |
| `conversion` | `F10` | `half_alphabet` |

## 番号キー

`conversion` の `N1`〜`N9`・`N0` は、表示中のページの 1〜10 番目の候補を選ぶ。この標準のキーは `bindings.tsv` に書かなくても効く。変えるときは `#+` で始まる行に書く（ツールの「キー割り当て」はこの形で書く）。

```bindings
conversion	Space	candidate_next
# 1 番目は A、2 番目はキーなし。3〜10 番目は標準のまま。
#+	conversion	A	candidate_1
#+	conversion	-	candidate_2
```

- `conversion` に `candidate_n` の行がある番目は、その行だけを使う。標準のキーも残す場合は、その行も書く。
- 標準のキーに別のコマンドを割り当てた場合は、そちらが動く。
- キーの列の `-` は、その番目にキーがないことを表す（`#+` の行でだけ書ける）。
- `#+` の行は、0.11.27-beta.2 より前の版ではコメントになる。`#+` を付けない `candidate_n` の行も読めるが、0.11.26 以前の版はその行があるファイルを読み込めず、文字を打てなくなる。古い版の PC と同期するファイルでは `#+` を付ける。

## bindings の書き方

`bindings.tsv` は 1 行が 1 つの割り当てで、`context`・キー・コマンドを TAB（または空白）で区切る。`#` で始まる行はコメント、空行は無視する。3 つ目の後ろに `#` で始まる項目を付けてコメントにもできる。ファイルを指定すると表全体を置き換える（標準の割り当てに足すのではない）。ローマ字表（[romaji.md](romaji.md)）や記号入力（[symbols.md](symbols.md)）と同じ扱いで、ファイルの場所は `settings.jsonc` の `bindings` で指定する。以下はカスタム例。

```bindings
# context	キー	コマンド
input	Space	convert
input	Enter	commit
input	Backspace	delete_char
input	Escape	delete_all
input	Muhenkan	ime_off
imeoff	Henkan	ime_on
conversion	Space	candidate_next
conversion	Enter	commit
conversion	Escape	cancel
conversion	Shift>Left	segment_shorter
conversion	Shift>Right	segment_longer
```

- 読み込みで、context の不明・列の過不足・キー名の誤り・重複はエラーになる（行番号を付けて通知する）。この版にないコマンド名の行は、その行だけを無視して警告をログに出す（ツールの「キー割り当て」にも出る）。
- Lua のスクリプトには `bindings = {...}` を書けない。グローバルの `bindings` があるスクリプトは、「`bindings.tsv` へ移してほしい」というエラーになる。`bindings.tsv` の例: [mejiro-bindings.tsv](../examples/mejiro-bindings.tsv)。

- 同時押しは `+` で順不同、`>` で段階順を指定する。キー数に上限はない（同じキーは重複できない）。解放時に主キーと修飾キーを正確に照合する。A↓B↓A↑B↑は単押し2回、A↓B↓B↑A↑はA修飾のB。修飾付き入力に単独バインドを無条件適用しない。記号は現在の配列に従い、キー名は [key-names.md](key-names.md) を参照。
- 続けて押すキーも書ける（`GG`、`Ctrl>KCtrl>S`、[書き方](key-names.md#連続入力と組み合わせ)）。途中のキーは通常どおり入り、並びがそろうと取り消してコマンドが動く。アプリに届くキーは、次のキーまで保留する。合わないキーが来たら、そのキーから照合する。時間では切れない。IME のオン・オフと入力欄の移動では、途中の並びを捨てる。
- 並びの先頭と同じ割り当てが同じ context にあると、そちらが毎回動く（`G` があると `GG` は動かない。ツールは警告を出す）。
- `context` は `input`（入力中）、`conversion`（文節編集中）、`imeoff`（IMEオフ）。`command` は `convert`、`candidate_next`、`candidate_prev`、`candidate_1`、`candidate_2`、`candidate_3`、`candidate_4`、`candidate_5`、`candidate_6`、`candidate_7`、`candidate_8`、`candidate_9`、`candidate_10`、`segment_shorter`、`segment_longer`、`focus_prev`、`focus_next`、`delete_char`、`delete_all`、`ime_off`、`ime_on`、`katakana`、`hiragana`、`half_katakana`、`alphabet`、`half_alphabet`、`commit`、`cancel`、`forget_candidate`、`forget_last`、`register_word`、`mode_off`、`mode:名前`、`mode_once:名前`（[modes.md](modes.md)）。キー名は [key-names.md](key-names.md) の名前に加え、`Enter`、`Backspace`、`Escape`、`Up`、`Down`、`Left`、`Right`、`Henkan`、`Muhenkan`、`Zenhan` を指定できる。異なるキー表記が同一コンテキストの同じ組み合わせへ正規化されるとエラー。bindings はローマ字表・`keyevent()` より常に優先する。入力が空等でコマンドを適用できない場合は `default()` へ戻す。配送切り替えの `modifiers_pass` / `modifiers_hold` も利用できる。
- 入力中の `passthrough` 指定キー（既定は矢印・Backspace・Delete・Home・End・Pageup・Pagedown）は、bindings に一致しなければフックを呼ばずアプリへそのまま渡す。長押しもできる。詳細は [keyevent.md](keyevent.md#入力中にアプリへそのまま渡すキー)。
- 既定では入力中の Backspace (`delete_char`) は元の入力の末尾1文字を消し（OR範囲は丸ごと）、Escape (`delete_all`) は未確定文字列を破棄する。いずれも確定しない。`ime_off` は未確定入力・変換中をすべて破棄して英語モードへ切り替え、`Henkan` や `Zenhan` (`ime_on`) で再開できる（入力がない状態でも受け付ける）。変換中の `katakana` は読みを全角カタカナの候補にして選択する。Enter 等で確定するまで入力欄に確定しない。IMEオフ状態は入力コンテキストごとに保持する。
- Space も他の保持キーと同じ。複合規則の先頭になる場合、単独コマンドは解放時まで保留され、`Space+E` 等が成立した場合は実行しない。単独バインドを使わず押したSpaceは通常の半角スペースとして扱う。Enter・Backspace の動作も `bindings` の設定のみで決まり、コアには専用の削除・確定イベントはない。

## bindings と前後フック

以下は独自制御の例。割り当ては `bindings.tsv` に書く（`bindings` を指定すると、上記の標準割り当ても含めて全体を置き換える）。

```bindings
input	Space	convert
input	Enter	commit
input	Backspace	delete_char
input	Muhenkan	ime_off
imeoff	F>G	ime_on
conversion	Space	candidate_next
conversion	Enter	commit
conversion	Escape	cancel
conversion	Shift>Left	segment_shorter
```

```lua
local mode = ""
function before_bindings()
    -- binding_command は、この時点ですでに照合した候補名。
end
function after_bindings()
    if binding_command == "commit" and binding_executed then
        mode = ""
    end
end
function keyevent()
    if ime_enabled and key == "C" and modifiers.L then
        insert {text = "行く", reading = "いく", convert = false}
    else
        default()
    end
end
```

1. 論理入力に対して、その時点のコンテキストで bindings を照合する。
2. `binding_command` を設定して `before_bindings()` を呼ぶ。
3. 候補コマンドを適用できるか確認し、適用できれば実行する。
4. `binding_executed` を更新し、`after_bindings()` を呼ぶ。
5. 実行済みなら終了。通常入力では、登録済みで適用不可なら `default()`、未登録なら `keyevent()` を呼ぶ。リピートの停止条件は後述。

前後フックは省略可能。IMEオン中は未登録でも前後フックを呼ぶ。`binding_command` は照合結果であり、適用不可でも名前が残る。before が編集しても照合候補は固定し、その候補の適用可否だけを再確認する。Lua 内で直接呼ぶ `command()` は `binding_command` / `binding_executed` を上書きしない。`binding_executed = true` はコマンドの受付を表す。端でのフォーカス移動・文節拡縮などは無変化でも受け付ける。

bindings は設定の読み込み時に確定し、実行中の書き換えは反映しない。状態依存の動作はフックや `keyevent()` に書く。`bindings` を省略すると既定値を使い、指定すると全体を置き換える。

`+` は順不同、`>` は段階順。`A+B` と `B+A` 等、異なる表記が同じ組へ正規化されて重複するとエラー。

## 参照するグローバル変数

| 名前 | 内容 |
|---|---|
| `key` | 主キーの正規名。英字は大文字、例：`C`、`Shift` |
| `modifiers` | 修飾キーの連想配列。例：`{L=true, Shift=true}`。 |
| `modifierslr` | 左右を区別した集合。例：`modifierslr.LShift` / `RShift` |
| `pressed` | **押されている他のキー**の集合。例：`{A=true, B=true}`。`modifiers` と違い、離したキーより**後に**押したキーも含む。修飾キーは含まない |
| `binding_command` | 照合したコマンド名。未登録なら `nil` |
| `binding_executed` | binding を実行できたか。before では `false` |
| `is_repeat` | OSリピートによる binding 処理か。適用不可の試行も含む |
| `context` | `"input"`（入力中・ライブプレビュー）、`"conversion"`（文節編集中）、`"imeoff"`（IMEオフ） |
| `ime_enabled` | コアのIMEオン状態 |
| `mode_name` | [辞書のモード](modes.md)の名前。モードでないときは `nil` |
| `preedit_text` | 表示中の未確定文字列。変換中は選択表記 |
| `raw_text` | 現在保持しているローマ字バッファ |
| `pending_text` | 未完・未認識のローマ字末尾 |

集合の参照には `modifiers.L`、列挙には `pairs(modifiers)` を使う。入力元から左右情報が渡らない場合は、`modifierslr` にも `Ctrl` 等の統合名を使う。

参照値は**各関数の呼び出し開始時のスナップショット**。同じ関数内で `insert()` を呼んでも、その関数内の `preedit_text` は更新されない。操作を適用した後の次のフックでは更新する。参照値へ代入してもコア状態は変更されない。

## 操作関数

```lua
default() -- 今回の論理入力を標準処理に渡す。
default {script = "katakana"} -- 標準処理の結果をカタカナで入力する（下記）
default {mode = "greek_math"} -- このキーを辞書のモードで打つ（modes.md）
romaji("ka") -- ローマ字表に渡す文字列を追加
-- preedit の文字列を追加
insert("ない")
insert {text="行く", reading="いく"} -- 読み付きの固定表記
insert {text="ないといけない", reading="ないといけない", restruct=true}
insert {alternatives={"かえり","かえ"}}             -- OR入力
command("delete_char") -- 編集・変換コマンドを実行
```

before / after / keyevent のいずれからも呼べる。呼び出しは操作を予約し、各Lua関数が正常終了した後で順に適用する。操作関数の戻り値は `nil` であり、`command()` の戻り値で成否を判定するAPIはない。ファイル読み込み時には呼べない。

`insert` は保持中のローマ字を確定読みへ展開し、未確定文字列を追加する。

`convert` は表記の変換可否で、`{text=...}` 形式では省略時 `false`。通常変換には `convert=true` を指定する。文字列形式の `insert("…")` は変換対象になる。`split`（表記の内側に文節境界ができてよい）と `merge`（前後と同じ文節になってよい）で文節の扱いを指定し、`restruct` は両方をまとめて指定する。既定値は `convert` と同じ。通常の文字列挿入は両方 `true`、固定表記は一つの編集単位として保持する。詳細は [romaji.md](romaji.md#変換しない拡張入力)。

`convert=false, restruct=true` は、挿入した表記を保ったまま辞書で区切りを解析する。前の動詞と「ない」が同じ単語・文節になる場合も、変換を制限するのは「ない」の部分だけ。カナ化・候補選択・文節の伸縮でも固定部分の表記を保つ。読みと表記が異なる範囲は辞書の一致経路から対応を取り、対応不明の内部は一まとまりで保持する。区切りの位置を強制する指定ではない。

OR入力は不可分であり、`restruct` を併用しない。

`insert` / `romaji` で変換中に新規入力した場合は、選択中の表記を確定してから新しい入力を始める。

### 漢字だけを指定する

`insert("速")` のように読みを指定せず漢字を入れると、読みは前後のかなから辞書で決まり、漢字は変わらない。

```lua
function keyevent()
    if key == "C" and modifiers.L then insert("速")
    else default() end
end
```

このキーを `[速]` と書くと、次のようになる（`[生]`・`[上]` も同じように割り当てたキー）。

| 打つもの | 出るもの |
|---|---|
| `[速]こうで` | 速攻で |
| `こう[速]どうろ` | 高速道路 |
| `せん[生]` | 先生 |
| `い[上]です` | 以上です |

- 打ち進めると読みが変わることはあるが、漢字は変わらない。変換の候補にも、指定した漢字が残る。
- 漢字の前後のかなは、別の漢字に変換する部分を除いて、打ったとおりになる（`[上]る` は 上る。上がる にはしない）。
- 読みは、辞書の「漢字 1 字＋かな」の語と、その連濁・促音の形から引く。1 つの語に含められる指定の漢字は 2 字まで。2 字をまとめて読む語（`ひと[人]` → 一人）は出ない。
- `insert{text="速"}`（固定表記）は 1 字だけの文節で、前後と 1 つの語にはならない。`restruct=true` をつけると前後と 1 つの語になれる。
- `romaji.tsv` で漢字を出力する行も同じ扱い。
- 学習は、打ったとおりの漢字を含む文字列で覚える（[configuration.md](configuration.md#変換履歴の学習)）。

コールバックの戻り値は `nil` とする。`return` は追加操作なしで終了する。捕捉したキーは、`default()` を呼ばなければ通常入力や再送を行わない。先に透過したOSイベントは取り消せない。

### default()

今回の入力を通常処理する。文字は自分で定義したromaji表で処理し、IMEオフ中のキーやOSショートカット等はアプリへ渡す。bindingsとLuaコールバックは再実行しない。

通常処理は1回だけ。例えばLを保持してCのLua処理で文字を挿入した後、Lを離してもLの通常入力を追加しない。同じ入力で `default()` を複数回呼んだ場合も出力は1回。

### default {script = ...}

今回のキーが作る文字を、指定した文字種で入力する。`default()` と同じ処理の後で、このキーで完成したローマ字の出力（かな）だけを変換する。それより前に打った文字は、ローマ字バッファに残っているものも含めてそのまま。

| `script` | 出力 |
|---|---|
| `"hiragana"` | ローマ字表の出力のまま |
| `"katakana"` | 全角カタカナ |
| `"half_katakana"` | 半角カタカナ |
| `"alphabet"` | 押した英数字そのものを全角で（ローマ字表を通さない） |
| `"half_alphabet"` | 同じく半角 |

かなの3種は**固定表記**になり、漢字などには変換されない（前後の文字とは同じ文節になれる）。カタカナ（`katakana`）で打った文字は、書いたとおり確定したものとして単語ごとに学習する（「確定」の回数。[configuration.md](configuration.md#変換履歴の学習)）。ひらがな・半角カタカナは学習しない。

`capital` は英字の大文字・小文字（`true` / `false`）。省略（`nil`）なら Shift を押していれば大文字。かなの文字種では無視する。一緒に押している他のキー（下の例の無変換）は文字種の切り替え用とみなし、入力にもアプリへの配送にも使わない。こうして入力した文字も打鍵したローマ字を保持するので、変換中の `alphabet` / `half_alphabet` で英字に戻せる。

```lua
-- 無変換を押しながら打つとカタカナ、L を押しながら打つと半角英字
function keyevent()
    if modifiers.Muhenkan then
        default {script = "katakana"}
    elseif modifiers.L then
        default {script = "half_alphabet"}
    else
        default()
    end
end
```

子音だけのキー（`k` など）は、続く母音でかなが完成したときの `script` で決まる。`kya` の「きゃ」のように1回のキーで複数のかなが完成する場合も同じ。

### 同時押しを1つの和音として読む

`modifiers` は、離したキーより**前**に押され、まだ押されているキーだけを持つ。A↓ B↓ C↓ のあと A を離すと `key=A`、`modifiers` は空で、B・C はそれぞれ後から別々に呼ばれる。どのキーを先に離しても同じ結果にしたい同時押し入力（[メジロ式](mejiro.md)など）では、`pressed` と `ignore_keyevent_pressed()` を使う。

```lua
function keyevent()
    -- 最初に離したキー key と、押されたままの pressed で和音全体になる。
    local chord = {key}
    for name in pairs(pressed) do chord[#chord + 1] = name end
    table.sort(chord)
    insert(table.concat(chord))
    ignore_keyevent_pressed()
end
```

- `ignore_keyevent_pressed()`：その時点で押されている他のキー（`pressed` に入っているもの）を「使用済み」にする。以後、それらを離しても `keyevent()` は呼ばれない。
- 押されたまま新しいキーを押すと、使用済みにしたキーは再び有効になり、次にどれかを離したときの `pressed` にまた入る。同じ和音から一部のキーを離して押し直す、親指を押し続けるといった使い方ができる。
- 呼ばない場合は従来どおり、押されていた他のキーは自分の解放で別々に呼ばれる。
- 修飾キーは対象外で、`modifiers` にだけ現れる。キー数の上限はない。

### press()

```lua
press("Enter") -- そのキーが押されたものとして default() と同じに配送する
```

`bindings` と Lua フックを通らずに、キーを `default()` と同じ扱いにする。文字キーは入力として入り、Space は空白、Enter や Tab などの名前付きキーはアプリへ渡る。修飾キーは指定できない。`bindings` に Space や Enter を割り当てていなくても、`command("convert")` や `command("commit")` と使い分けられる。

## コマンドとリピート

### 入力・変換前 (input)

`convert`:     変換を開始。固定部分だけなら表記を維持
`delete_char`: 元の入力を末尾から1文字削除。OR範囲は丸ごと削除。表示上の末尾1文字を消し、その前のローマ字は打ったまま残す（`gta` → `gた` → 削除で `g`、続けて `a` で `が`）
`delete_all`:  未確定入力を全消去
`ime_off`:     未確定入力を全消去し、英語モードにする。

`katakana` / `hiragana` / `half_katakana` / `alphabet` / `half_alphabet` は**入力中 (input)** にも使える（`input` の bindings に書く。標準では F6〜F10）。Space と同じように変換を始め、**入力全体を 1 つの文節にして**指定の表記にし、文節編集へ入る（変換が区切った文節は使わない。固定表記など、隣と組めない部分だけは別の文節）。変換中（Space のあと）に押したときは、選んでいる文節だけを変える。以降は変換後と同じで、Enter で確定、文節ごとの切り替えもできる。`hiragana` / `katakana` / `half_katakana` で選んだ表記は、手動で選んだ候補として学習する。`alphabet` / `half_alphabet` の対象は打鍵した部分だけで、`insert` や固定表記の部分はそのまま残る（学習しない）。入力が空のときは適用できず `default()` へ戻る。

### 文節編集中 (conversion)

`candidate_next`:  次の候補を選ぶ
`candidate_prev`:  前の候補を選ぶ 
`candidate_1`〜`candidate_10`: 候補ウィンドウの表示中のページ（10 件ずつ）の n 番目を選ぶ（確定は `commit`）。その番目の候補がないときは適用不可で `default()` へ戻る
`segment_shorter`: 文節を1文字短くする。
`segment_longer`:  文節を1文字長くする。
`focus_prev`:      前の文節に移動
`focus_next`:      次の文節に移動
`katakana`:        読みをカタカナ候補にして選ぶ
`hiragana`:        読みをひらがな候補にして選ぶ
`half_katakana`:   読みを半角カタカナ候補にして選ぶ（濁点・半濁点は別の文字）
`alphabet`:        読みを打鍵したローマ字の全角英字にして選ぶ。続けて押すと小文字 → 大文字 → 先頭だけ大文字の順に切り替わる
`half_alphabet`:   同じく半角英字
`forget_candidate`: 選択中の候補を変換履歴から1件だけ忘れる（下記）

`convert` は表示中のライブ表記を維持して文節編集へ入る。ライブ変換で決まった文節は、その表記を先頭に、残りを辞書の順で並べた候補を**その場で**表示する（モデルの再評価は行わない）。文節の拡縮でできた新しい文節だけ、モデルが先頭の1つを決める（辞書の下書きを検証し、食い違えば接頭辞を満たす辞書経路を再検索する。候補数によらず推論は最大 `inference_limit` 回）。

文節移動時は、再構成を許可していない固定文節をスキップする。拡縮でできた文節の候補ウィンドウは、先頭の決定が終わってから一度だけ表示する。表示後の候補列は固定し、他の文節から戻っても再評価しない。その間に候補選択やカナ化を行うと、手動選択として保持して結果を反映しない。

`alphabet` / `half_alphabet` の対象は **romaji として打鍵した部分**だけ。`insert` で入れた文字列・固定表記・OR入力を含む文節には適用できない（`default()` へ戻る）。文節の境界が打鍵の途中（`kya` の き｜ゃ など）にある場合も適用できない。ローマ字は小文字で保持するので、Shift を押して打った文字も小文字から始まる。`half_katakana` は固定表記の部分をそのまま残す。`alphabet` / `half_alphabet` で選んだ表記は確定しても学習しない（`hiragana` / `katakana` / `half_katakana` は手動で選んだ候補と同じく学習する）。

<a id="forget_last"></a>`forget_last`: 直前に学習した確定1件を履歴から削除する（`input` の標準 `Ctrl>Delete`。未確定文字列があるかどうかは問わない）。すぐには消さず、キャレット付近に「直前の学習「…」を削除しますか？」と出して回答を待つ。**Enter または Y** で削除し、**それ以外のキー**（Escape など）はやめる。回答に使ったキーはアプリへ渡さない。フォーカスの移動・IMEオフでもやめる。学習していなければ（学習が無効、履歴が空）適用不可で、`Ctrl>Delete` はアプリへ渡る。履歴があるあいだは、`input` の `Ctrl>Delete` をIMEが受け取るので、アプリ側の「単語単位の前方削除」は使えない（別のキーに割り当て直せる）。履歴ツールの「削除」と同じく、その確定が教えた文節・組・単語をすべて消す。

<a id="register_word"></a>`register_word`: ユーザー辞書に語を登録する小さなウィンドウ（`kakiume-tool --register`）を開く（`input` と `conversion` の標準 `Ctrl>F7`）。読みと表記を、そのときの状態から入れておく。IMEがオフのときは何もしない。

| そのときの状態 | 読み | 表記 |
|---|---|---|
| 入力中（変換前） | 打った読み全体（ひらがな） | 空 |
| 文節編集中 | フォーカス中の文節の読み | その文節で選択中の表記 |
| 確定した直後（次の入力を始めるか、入力欄を離れるまで） | 確定した文節の読み。文節編集で確定したときはフォーカスしていた文節、変換せずに確定したときは確定した全体 | 同じ文節の表記（読みと同じなら空） |
| 上のどれでもない | 空 | 空 |

ウィンドウは、読みが空なら読みに、そうでなければ表記にカーソルを置く。品詞を選び、Enter か「登録」でユーザー辞書へ追加して閉じる（Esc で閉じるだけ）。登録した語は、新しく入力を始めると変換に使われる。ユーザー辞書が無効の設定では登録できない。キーはアプリへ渡らない。

`forget_candidate` は、フォーカス中の文節の読みと選択中の表記を含む**最後に学習した確定1件**だけを履歴から削除する。例えば「これは良いと思う」「あれは良いとはいえない」の順に学習した後で「良い」を忘れると、後の「あれは良いとはいえない」の記録だけが消え、前の記録は残る。その確定で記録した文節の組（直前の文節との組）も一緒に消える。候補ウィンドウの並びと選択はその場では変えない。忘れた表記のまま確定しても、その文節は再学習しない。学習が無効（`learning = {enabled = false}`）なら適用不可。履歴の仕組みは [configuration.md](configuration.md#変換履歴の学習) を参照。

### IME Off時 (imeoff)

`ime_on`: 日本語モードに移行する

### 共通

`commit`: 未確定入力・選択表記・ライブプレビューを確定
`cancel`: 文節編集・ライブプレビュー・変換待機を取り消す。ライブ変換を再開し、同じ入力での再変換には編集した文節区切りを使う
`modifiers_pass`: 修飾キー候補の配送方針を変更
`modifiers_hold`: 修飾キー候補の配送方針を変更

コマンドの適用条件は編集状態で決まり、bindingsは現在のcontextの表から選ぶ。

入力が空の `delete_char` / `delete_all` / `commit` / `convert` 等は適用不可。文節の端や変更不可の固定・OR範囲では、移動・拡縮コマンドが無変化でも `binding_executed = true` になる場合がある。

### リピート

一部のコマンドは長押し時にリピート。
対象: `delete_char`、`candidate_next`、`candidate_prev`、`focus_prev`、`focus_next`、`segment_shorter`、`segment_longer`。

短押しは解放時に1回（`trigger = "press"` のスクリプトでは、実行できるコマンドは押下時に1回）。長押しはOSの最初のリピート通知から実行する（押下時に実行したコマンドは、その後のリピートも続ける）。最初からIME入力が空で適用不可なら標準処理へ戻し、アプリ側のキー操作として配送する。初回押下直後には実行しない。修飾使用済みならリピートせず、リピートを始めたキーは後から修飾へ転用しない。リピート開始時の binding を固定し、コンテキスト等が変わって不成立になったら停止する。削除し尽くした後に、アプリ本文の削除へ切り替えて継続しない。

IMEコマンドのリピート試行時も前後フックを呼ぶが、`keyevent()` を先行実行してコマンドを予測しない。最初にアプリへ委譲した長押しの以後の配送はLuaフックを通さない。Lua の `command("delete_char")` の場合自動リピートを開始しない。

## 実行のタイミング (trigger)

スクリプトに `trigger = "press"` と書くと、通常のキーを押した時点で処理する。既定の `"release"` は離した時点。同梱の標準スクリプトは `"press"`。キーを離すまで表示が変わらない分の遅れがなくなる。

押下時に処理するのは、**他のキーと組み合わさる可能性がないキー**だけ。次のキーは従来どおり解放時に判定する。

- `bindings` で修飾キーや同時押し（`Space+E`、`Shift>Left` の Shift 等）の一部として書いたキー。`romaji` 表の同時押し規則に出てくるキーも同じ。
- 先に押されて、まだ役割が決まっていないキーがあるあいだに押したキー。`Space↓ E↓ Space↑ E↑` は従来どおり2回の単押し。
- 繰り返せるコマンド（`delete_char` 等）のキーで、押した時点でそのコマンドが適用できないとき。Backspace を入力が空の状態で押し続けると、従来どおり最初のリピートからアプリへ委譲する。

押下時に処理したキーは、他のキーの `modifiers` / `pressed` に現れず、離したときは何もしない。`key`・`modifiers` を読んで組み合わせを判定する独自スクリプトは `"release"` のままにする（`mejiro.lua` 等）。IME オフ中は影響しない。

### 押したとき・離したときの一覧（`trigger = "press"`）

| `bindings` の書き方 | 動く時点 | 理由 |
| --- | --- | --- |
| `Space` のように、他のキーと組まない単独のキー | 押した時 | 他のキーと組み合わさらない |
| `Shift>Left` のように、修飾キー（Shift・Ctrl・Alt・Win）を `>` で続けた主キー | 主キーを押した時 | 修飾キーは単押しにならないので、押した時に決められる |
| `Enter>Space`・`A>B` のように、修飾キーでないキーどうしの段階順 | 後ろのキー（Space・B）を離した時。前のキー（Enter・A）は、まだ押している | `Enter↓ Space↓ Enter↑ Space↑`（続けて打ったときの重なり）は、2 回の単押し。Space を押した時には、その区別が付かない |
| `Space+E`・`Ctrl+Space` のように、`+` で結んだ同時押し | どれかのキーを離した時 | どちらを先に押したかも、離すまで決まらない（修飾キーを含んでいても、`+` は同じ） |
| `delete_char` など、繰り返せるコマンドのキー | 押した時に 1 回、押し続けると繰り返す | 適用できないとき（入力が空の Backspace）は、アプリへ渡す |

`trigger = "release"`（既定）では、上の「押した時」も、すべて離した時になる。

## 何も起こさないキー

`ignore = {"Tab", "Delete"}` のように、キー名の一覧をスクリプトに書く。IME オン中、そのキーは押しても離しても**何も起こさず**、他のキーの `modifiers` / `pressed` にも現れず、他のキーを使用済みにもしない。`passthrough`（アプリへそのまま渡す）と違い、アプリへは何も届かない。IME オフ中は通常のキー。ファームウェアが同時押しの途中で余計なキーを出す場合に使う。修飾キーの指定や、同じキーの重複はエラー。

## 入力中にアプリへそのまま渡すキー

```lua
passthrough = {"Left", "Right", "Up", "Down", "Backspace", "Delete", "Home", "End", "Pageup", "Pagedown"}
```

`input` コンテキストで、IMEオフ中と同じ扱いにするキーの一覧。単一の主キー名を並べる（修飾キーと `+` `>` の組み合わせは不可）。同梱スクリプトの値は上の例。省略すると既定値、空にするなら `passthrough = {}`。

- 修飾キーの有無を問わない。`Left` は `Ctrl>Left` や `Shift>Left` にも効き、`Backspace` は `Ctrl>Backspace` にも効く。
- `input` の bindings に一致する押下は bindings が優先する。標準では `Backspace` は `delete_char` なので単押しは削除、`Ctrl>Backspace` は `bindings` にないのでアプリへ渡る。
- [辞書のモード](modes.md#表のモードの入力)で候補が出ている間は、`conversion` の `candidate_next`・`candidate_prev` のキーは候補を移動する。
- 押した時点でアプリへ渡り、`before_bindings()` / `after_bindings()` / `keyevent()` は呼ばない。解放を待たないので、OSのリピートで長押しできる。
- 修飾キーを押したまま主キーを押した場合、保留していた修飾キーを先に再送し、続けて主キー・OSリピート・解放を順に再送する。`modifiers_pass` で修飾キーを先に渡していれば、主キーは再送せずそのまま渡る。
- アプリ側の編集はコアの入力文字列に反映しない。
- `conversion` と `imeoff` には影響しない。修飾キー候補になるキー（`Space>E` の `Space` 等）は指定できず、押下を保留する。

`passthrough` は bindings と同様、ファイル読み込み時に確定し、各コンテキストで同じ値を定義する。

## IMEオフ中の扱い

入力の開始時に `context = "imeoff"` なら、その表のbindingsを照合し、該当コマンドを実行する。未登録・適用不可のキーはアプリへ配送する。`before_bindings()` / `after_bindings()` / `keyevent()` は呼ばない。オンへ戻る入力もこの経路で処理する。

IMEオフ中に離すまで保留するのは、`imeoff` のbindingsで押しながら使うキーと、Shift・Ctrl・Alt・Win。保留しているキーがあるあいだに打ったキーは、打った順でアプリへ渡す。

標準では `Henkan`（`ime_on`）で日本語モードへ戻る。`input` の `ime_off` は未確定入力と属性・保留中の変換を全消去し、確定文字列を出さずに英語モードへ移る。物理キーの観測・修飾キー候補の配送方針は継続する。

## 修飾キー候補の配送

```lua
command("modifiers_pass")
command("modifiers_hold")
```

モディファイアを押した直後にそれをアプリに伝える or 伝えない を制御する。モディファイアは、bindings に定義されているモディファイアを使う。
`pass` 時: Ctrl キーなどを押した直後に、その情報を他アプリに伝える。
  メリット: 長押しや、Ctrl>クリック等をアプリが認識できる。
`hold` 時: Ctrl キーなどを押した直後はアプリに伝えず、もし bindings が拾わないと気づいたときにのみ、まとめて伝える。
  メリット: bindingsが発動したとき、Ctrl 単押しで発動する機能を、アプリが発動しなくなる。

`settings.jsonc` に `"modifiers_policy": "pass"` と書くと、初期値を `pass` にする（既定は `"hold"`。Lua には書かない）。`pass` のあいだは、bindings に無い OS のショートカット（Ctrl・Alt・Win を押しながらのキー。Ctrl+W など）を、コアが捕まえず、押した時点でアプリへそのまま渡す（`before_bindings()` / `keyevent()` は呼ばない）。`hold` では、捕まえたあとに再送するので、再送で修飾キーが落ちるホスト（fcitx5 の Wayland で、Ctrl+W が W だけになる）がある。そのときは `pass` にする。

Windows の `hold` では、再送した主キーが、ユーザーが押したままのキーなので、アプリへ自動リピート（lParam のビット30）として届く。リピートの押下を無視するアプリ（Orca の Ctrl+Shift+N・Ctrl+Shift+C など、Chromium 系のショートカット）では、IMEオンのとき効かなかった（`pass` では効く）。そこで、再送の先頭にそのキーの解放を足し、主キーの押下を新しい押下として届ける。修飾キーには足さない（Win の単独の解放はスタートメニューを開くため）。OS のリピートで届くキーはそのままリピートで再送する。Windows の `pass` では、環境によってホットキーが効かない場合がある。

## 状態と制限

Lua VMとローカル変数は入力コンテキストごとに保持する。物理的な押下・リピートはフォーカス喪失時に終了し、同じコンテキストのLua変数は保持する。

一つの論理入力全体で、Luaから予約する操作は合計32個まで（自動実行するbindingは別）。`romaji` / `insert` の文字列は非空・NULなしで各16 KiBまで、OR入力は2～9件。Luaソースは1 MiBまで、VMは8 MiB、命令数制限も適用する。`io` / `os` / `require` / `dofile` 等は提供しない。

例外・不正な操作は、before / binding / after / 後続処理をまとめてロールバックする。アプリへの確定・再送も成功後に行う。Lua自身の変数更新と、すでに透過したOSイベントは巻き戻さない。エラーは `kakiume_last_error()` から取得でき、画面にも出る（[誤りの確認](#誤りの確認)）。Lua実行エラーでも結果の `status` は0のままで、捕捉したキーを自動でアプリへ流し直さない。`status = 1` は不正な入力イベントを表す。

## 誤りの確認

| 誤り | 表示 |
| --- | --- |
| 構文の誤り、読み込み時の実行エラー、`trigger`・`passthrough`・`ignore` の値やキー名の誤り | [Kakiume ツール](tool.md#設定ページと版)の「設定」に行と内容。IME は読み込めないと日本語入力が使えず、fcitx5 は通知、Windows はダイアログを出す |
| `keyevent()` などの実行中のエラー（無い関数を呼ぶなど） | 次のキーを押すまで、キャレットの近くに行と内容 |

ツールは、起動時とウィンドウにフォーカスが戻ったときに、IME と同じ Lua で調べる。構文は実行せずに調べ、読み込み時の処理は IME と同じ制限の中で実行する。`keyevent()` などは呼ばない。

起動中の IME は、次の入力の開始でスクリプトを読み直す。読み込めない間は、前の内容のまま動く（[設定変更の反映](configuration.md#windows-と-linux-の違い)）。

