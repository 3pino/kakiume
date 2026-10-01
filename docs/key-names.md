# キー名

`romaji` の連続入力・コード入力と `bindings[].keyname`、マクロの `history` / `held_keys` は同じ正規キー名を使う。**英字は `A`～`Z` のみ。記号は名前で指定し、記号そのものをキー名には使わない。** 名前は大文字・小文字を区別する。

## 連続入力とコード入力

```lua
return {romaji = {
  KA = "か",                 -- K → A の連続入力（先のキーは離してよい）
  CommaA = "ぁ",             -- , → A の連続入力
  W = "す", ["W>N"] = "ず", -- W を保持して N ならコード出力
  ["S>N"] = "じ", ["S>N>C"] = "じゃ",
  ["L+A"] = "ゃ",            -- 順不同の同時押し
  ["S+N+D"] = "ざ",          -- 6通りすべて
  ["Space+E"] = "き",
  ["Ctrl+J"] = "じ",
  Henkan = "あ",
  Question = "？", Plus = "＋", Gt = "＞",
}}
```

- **名前の連結は連続入力**：`KA` は `K`, `A`、`CommaA` は `Comma`, `A`、`ExclamQuestion` は `Exclam`, `Question`。大文字の直前で区切る。数字は1文字ずつ区切り、`A12` は `A`, `1`, `2`。最大8キーで、キー名の文字数では数えない。
- 名前は先頭だけ大文字、それ以外は小文字。`Lbracket` のように書き、`BracketLeft` のような途中に大文字が入る別名は使わない。
- `+` は**順不同のコード**：`S+N+D` は押下順を問わない。
- `>` は**ステージ順のコード**：`S>N+D` は S が最初、`S+N>D` は D が最後。同じステージ内は順不同。
- 区切りのない `GtPlus` は `>` → `+` の連続入力。`Gt+Plus` はその2つの同時押し。記号 `>` / `+` のキー名は必ず `Gt` / `Plus` とする。
- `Space` / `Enter` など非印字キーは単独またはコードで指定する。`EnterA` のような連続入力は使えない。`bindings` は単独キーまたは `+` / `>` のコードを使い、連結した連続入力は指定しない。
- 適用可能なユーザーの変更・追加規則を優先し、その中では最短一致。該当しなければ標準規則で最短一致する。例えば `CommaA` を追加すると標準の `Comma` を拡張でき、単独のカンマの標準表示は残る。変更のない標準規則をコピーしただけでは優先度は増えない。開閉ペアと複合記号候補は従来の専用処理を保つ。

## 英字・数字・修飾キー

- 英字：`A`～`Z`。`a`～`z` はエラー。キー名の大文字は文字入力のShiftを意味しない。
- 数字：`0`～`9`。Luaのテーブルでは `["1"] = "1"` のように文字列のキーとして書く。
- OS修飾キー：`Shift`、`Ctrl`、`Alt`、`Win`。例：`Ctrl+Shift+J`。単独の出力キーや物理キーの順序ステージには使わない。`Shift>Left` ではなく `Shift+Left`。

## 記号名（全一覧）

ASCIIの印字記号はすべて次の名前で指定する。別名や生の記号による指定は受け付けない。

| 文字 | キー名 | 文字 | キー名 |
| --- | --- | --- | --- |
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

`Space`、`Enter`、`Backspace`、`Escape`、`Up`、`Down`、`Left`、`Right`、`Henkan`、`Muhenkan`、`Intlbackslash`。

`Left` / `Right` は矢印キー。Windows の変換／無変換は `VK_CONVERT` / `VK_NONCONVERT`。`Intlbackslash` は配列から文字を取得できない追加キーの互換用コードで、文字としての `Backslash` とは別。

## コードの保留・単独バインド

長いコードがまだ成立し得るなら短いコードを保留する。継続キーで長い規則を採用し、解放・不一致で短い規則を出す。成立しなければ保留キーを通常入力する。同じキーの重複、空のステージ、計8キーを超えるコードはエラー。

単独バインドとコードの両方があるキーは解放時まで単独動作を保留する（Spaceも同じ）。単独バインドは別の保持キーやOS修飾キーがあっても有効で、明示的なコードが成立した場合はそちらを優先する。Enter・Backspaceも通常のキー名で、動作は `bindings` の設定で決まる。ユーザーの `romaji` は同じ単独キーの既定コマンドを上書きし、明示したユーザーの `bindings` があればコマンドを優先する。

## 配列による違い・記号候補

記号名は**入力文字の名前**で、物理位置を固定しない。Windows は現在のキーボード配列から実際に入力される記号を取得する。USのShift+2は `At`、JISのShift+2は `Dquote`。デッドキーやOSが先に奪うキーは使えない場合がある。円記号として返るバックスラッシュはWindows側で正規化し、`Backslash` を使う。

標準の表示・候補は [`examples/romaji.lua`](../examples/romaji.lua) を参照。`ExclamQuestion` / `PeriodPeriodPeriod` / `LbracketRbracket` は連続入力で、`Plus+Minus` の同時押しとは異なる。開閉ペアの候補は両端を一緒に置換する。キーバインドの既定値は [`examples/bindings.lua`](../examples/bindings.lua)。設定反映にはアプリの再起動が必要。fcitx5は未実装。

## 旧設定の移行

旧キー名は受け付けない。`ka` → `KA`、`l>d` → `L>D`、`["?"]` → `Question`、`["[]"]` → `LbracketRbracket`、`BracketLeft` → `Lbracket`、`IntlBackslash` → `Intlbackslash` と変更する。**出力文字列・継続規則の残す入力・マクロの `romaji` 出力は入力文字なので、大文字化しない。**

`romaji` のキーと `bindings[].keyname` を手動で変更する。マクロで履歴のキー名を比較している場合も、新しい正規名へ揃える。旧名のままでは設定エラーになるため、設定を修正してからアプリを再起動する。
