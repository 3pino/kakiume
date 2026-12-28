# キー名

最終更新: v0.11.17-beta.2

`romaji.tsv`、`bindings.tsv`、制御スクリプトの `key` / `modifiers` は同じ正規キー名を使う。大文字・小文字を区別する。

## 連続入力と組み合わせ

```tsv
# romaji.tsv: 文字変換のデータ（キー　出力）
KA	か
CommaA	ぁ
L>D	ない	@fixed
Question	？
Plus	＋
Gt	＞
```

- 名前の連結はキーの連続入力。`KA` は K、A。`CommaA` はカンマ、A。数字は `N0`～`N9`。`F12` はF12、`F1N2` はF1と数字2。長さの上限はない。
- `+` は順不同の組み合わせ、`>` は段階順。`S>N+D` はSを先に、NとDは順不同で押す。
- `>`・`+` は、名前の連結より先につながる。`Ctrl>KCtrl>S` は `Ctrl>K` のあと `Ctrl>S`、`Space>FS` は Space を押しながら F、離して S。
- 左右の修飾キー（`LShift` など）は、それだけの割り当てか `>`・`+` の隣でのみ 1 つの名前。`LShiftA` は `L`・`Shift`・`A`。
- **物理的な組み合わせは解放時に判定する。** A↓B↓A↑B↑はA単押し、B単押し。A↓B↓B↑A↑はA修飾のBとなる。`+` 指定でもこの解放時モデルを変更しない。ただし標準スクリプトは `trigger = "press"` で、他のキーと組み合わさる可能性のないキーだけ押下時に処理する（[詳細](keyevent.md#実行のタイミング-trigger)）。
- 主キーを押す前から押され、解放時にも残っているキーだけが修飾候補。使った修飾キーは自身の解放で発火しない。
- 同じキーの重複と空の段階はエラー。キー数の上限はない。

状態依存の速記は [keyevent.md](keyevent.md) の `keyevent()` で記述する。bindings は `keyevent()` / romaji表に優先し、修飾付きの入力に単独バインドを無条件に適用しない。ただしShiftで生成した記号は、`At` 等の記号名だけでも照合する（[詳細](keyevent.md#bindings-と前後フック)）。

## 英字・数字・修飾キー

- 英字：`A`～`Z`。名前の大文字はShift入力を意味しない。
- 数字：`N0`～`N9`。
- OS修飾キー：`Shift`、`Ctrl`、`Alt`、`Win`。単独指定も可能。組み合わせは `Shift>Left`、`Ctrl>Shift>J` のように押下順で書く。順を問わないときは `Ctrl+Shift>J` のように `+` で書く。
- 左右の区別: `LShift` / `RShift`、`LCtrl` / `RCtrl`、`LAlt` / `RAlt`、`LWin` / `RWin`。`LShift>Left` 等のbindingsでは左右を区別して照合する。
- `key` と `modifiers` では標準修飾キーを統合し、`modifierslr` では左右を区別する。集合の参照例は `modifiers.Shift`、`modifierslr.LShift`。

## 記号名

記号は次の名前で指定する。

| 文字 | キー名 | 文字 | キー名 |
|---|---|---|---|
| `!` | `Exclam` | `"` | `Dquote` |
| `#` | `Hash` | `$` | `Dollar` |
| `%` | `Percent` | `&` | `Ampersand` |
| `'` | `Quote` | `(` | `Lparen` |
| `)` | `Rparen` | `*` | `Asterisk` |
| `+` | `Plus` | `,` | `Comma` |
| `-` | `Minus` | `.` | `Period` |
| `/` | `Slash` | `:` | `Colon` |
| `;` | `Semicolon` | `<` | `Lt` |
| `=` | `Equal` | `>` | `Gt` |
| `?` | `Question` | `@` | `At` |
| `[` | `Lbracket` | `\` | `Backslash` |
| `]` | `Rbracket` | `^` | `Caret` |
| `_` | `Underscore` | `` ` `` | `Backquote` |
| `{` | `Lbrace` | `\|` | `Pipe` |
| `}` | `Rbrace` | `~` | `Tilde` |

## 特殊キー

`Space`、`Enter`、`Backspace`、`Escape`、`Up`、`Down`、`Left`、`Right`、`Henkan`、`Muhenkan`、`Zenhan`、`Intlbackslash`、`Yen`、`Tab`、`Delete`、`Home`、`End`、`Pageup`、`Pagedown`、`Insert`、`F1`～`F24`。

単独Enterのbindingを外すと、Enterの解放後に次のキーを待てる。待機中の特殊キーは未確定文字列には表示されず、一致しないキーが続いた場合はEnterをアプリへ渡してから次のキーを処理する。`Intlbackslash` は配列から文字を得られない追加キーを表すコード。`Yen` は JIS 配列の「¥」キー。

## 配列と配送

記号名は配列に応じた入力文字を表す。USのShift+2は `At`、JISでは `Dquote`。Windowsは押下時の物理トークンと文字を保持し、Shiftや配列が変わっても同じ押下の解放を追跡する。「¥」キーは `Yen`（「ろ」キーは `Backslash` で、両者は区別される）。

標準の文字表は [`examples/romaji.tsv`](../examples/romaji.tsv)（`romaji.tsv` では英小文字と1桁の数字をそのまま書ける。`ka` = `KA`、`1` = `N1`。[romaji.md](romaji.md#書き方)）、キー制御は [`examples/keyevent.lua`](../examples/keyevent.lua)。`LbracketRbracket` のようにキー名を連ねると、そのキーの連続を表す。記号の変換候補（`[[candidates]]`）や組み合わせ（`[[pairs]]`）は、キーではなく表記で書く（[symbols.md](symbols.md)）。

配送は `modifiers_pass` / `modifiers_hold` で一括制御する。リピートはコマンド固有の例外。[keyevent.md](keyevent.md) を参照。OS予約キー・デッドキー・入力先が通知しないイベントは利用できない場合がある。fcitx5アダプタのキー変換は [fcitx5.md](fcitx5.md)。

出力文字列や `romaji("ka")` の引数には入力文字列を指定する。
