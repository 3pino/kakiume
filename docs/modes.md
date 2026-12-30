# 辞書のモード

最終更新: v0.11.23

指定した辞書のみで変換するモードです。ギリシャ文字や記号を読みで入力できます。専門用語の辞書のみで変換することもできます。

## 使い始める

1. [Kakiume ツール](tool.md#モード)の「モード」で、付属の表 `greek_math` を追加します。ギリシャ文字と数学の記号の表です。
2. 「キー割り当て」で、モードに入るキーを決めます。

`bindings.tsv` で書くと、次のようになります。

```bindings
input	Ctrl>Semicolon	mode_once:greek_math
imeoff	Ctrl>Semicolon	mode_once:greek_math
input	Ctrl>Quote	mode:greek_math
conversion	Ctrl>Quote	mode:greek_math
imeoff	Ctrl>Quote	mode:greek_math
```

標準の割り当てはありません。`bindings.tsv` は、標準の割り当ても含めた表全体です（[書き方](keyevent.md#bindings-の書き方)）。

## モードに入る・出る

| コマンド | 動き |
|---|---|
| `mode:名前` | モードに入ります。そのモードの中では、出ます |
| `mode_once:名前` | `mode:名前` と同じです。1 回確定すると出ます |
| `mode_off` | モードを出ます |

- 打ちかけの文字は、確定してから移ります。
- 日本語入力がオフのままでも入れます。出るとオフのままです。
- `ime_off` は打ちかけを捨ててモードを出ます。`ime_on` は確定してモードを出て、日本語入力をオンにします。
- `mode_once:` のモードは、何も打っていないときの `delete_all`・`cancel` でも出ます。入力欄を離れても出ます。
- `mode:` のモードは、Linux は入力欄ごと、Windows はアプリごとに続きます。

## 表

`settings.jsonc` と同じフォルダの `user/special-characters/名前.tsv` が、モード `名前` になります。1 行は `読み<TAB>文字` です。TAB の無い行は、最初の空白で区切ります。`#` で始まる行はコメントです。

```mode
# 読み	文字
alpha	α
Alpha	Α
->	→
```

`math` という名前の表や指定が無いときは、`mode:math`・`mode_once:math` は `greek_math` のモードに入ります。

## 表のモードの入力

- 打った読みがちょうど一致すると、入力欄に文字が出ます。一致しないときは、打ったままです。
- 候補は、ちょうど一致、前方一致の順です。それぞれ、使った回数の多い順、同じ回数なら表の順に並びます。
- `commit` は、候補の一覧で選ばれている文字を確定します。打っている間は先頭の候補が選ばれるので、`Del` まで打って確定すると `Δ` です。候補が無いときは、打ったままの文字を確定します。
- `delete_char` は 1 文字、`delete_all` はすべて消します。
- `convert` で候補の一覧に入ります。一覧の中で次の文字を打つと、選んでいる候補を確定します。
- 打ったままの読みは、候補に出ません。表に、読みと同じ文字を候補として書くと出ます。
- 打っている間に候補が出ているときは、`conversion` の `candidate_next`・`candidate_prev` のキー（標準は ↓・↑）でも一覧に入ります。選ばれている候補の次・前に移ります。
- このキーは、[`passthrough`](keyevent.md#入力中にアプリへそのまま渡すキー) に指定していても候補の移動になります。`input` に割り当てのあるキーと、文字になるキーは除きます。
- どの読みの先頭にもならない文字は、そのまま入ります。

## 設定

```json
{
  "mode_options": { "auto_commit": false, "case": "exact" },
  "modes": {
    "greek_math": { "auto_commit": true },
    "units": { "files": ["special-characters/units.tsv", "special-characters/greek_math.tsv"] },
    "医学用語": { "files": ["dictionaries/medical.kdict"] }
  }
}
```

`mode_options` はすべてのモードの既定値、`modes` はモードごとの指定です。ツールの「モード」でも変えられます。

| 項目 | 内容 | 既定 |
|---|---|---|
| `auto_commit` | 候補が 1 つになった時点で確定する | `false` |
| `case` | 大文字と小文字の扱い | `"exact"` |
| `files` | 使う表と辞書。`settings.jsonc` からの相対パス | `special-characters/名前.tsv` |

| `case` | 扱い | `alpha` の候補 | `Alpha` の候補 |
|---|---|---|---|
| `"ignore"` | 区別しない | α・Α | α・Α |
| `"upper"` | 大文字のみ絞り込み | α・Α | Α |
| `"exact"` | 区別する | α | Α |

大文字は Shift を押しながら打ちます。

`auto_commit` で確定すると、続けて打った読みの残りは入力されません。`al` で `α` に確定した後の `pha` がこれに当たります。残りと違う文字は、そのまま入力されます。

モード名に、空白と `< > : " / \ | ? * #` は使えません。名前の先頭に `.` は使えません。

## 専門用語の辞書

`.kdict` や、かなの読みの表を指定したモードは、ローマ字でかなを打ち、普段と同じように変換します。使うのは `files` の辞書のみです。zenz、普段の辞書、ユーザー辞書、`symbols.tsv` は使いません。

打ったかなが候補に出るのは、辞書に語として書いてあるときと、一致する語が無いときです。かなにするには、`hiragana`（標準は F6）を使います。

## 学習

モードの中の確定は、`settings.jsonc` と同じフォルダの `app/mode_learning.tsv` に記録します。普段の変換の学習とは別です。パスワードの欄と、学習の一時停止中は記録しません。

## キー操作のスクリプト

```lua
-- Space を押しながら打つと greek_math
function keyevent()
    if modifiers.Space then
        default {mode = "greek_math"}
    else
        default()
    end
end
```

- `default {mode = "名前"}` は、このキーをモードで打ちます。次にこの指定の無いキーを打つと、確定してモードを出ます。
- `command("mode:名前")` でも切り替えられます。
- `mode_name` はいまのモード名です。モードでないときは `nil` です。
