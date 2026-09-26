# キー名

`romaji` の同時押し規則と `bindings[].keyname` は**同じキー名**を使う。`romaji` の小文字列（`ka` 等）は従来どおり連続入力、`l+a` は **l を押したまま a** を押す規則。修飾キーにするキーは押した時点では入力せず、組み合わせが成立しなければ単独キーとして処理する（l を離してから a を押せば通常の `la`）。同時押しの非OS修飾キーは1つまで。

```lua
return { romaji = {
  ka = "か",                   -- 連続入力
  ["l+a"] = "ゃ",           -- l を押したまま a
  ["Space+E"] = "き",
  ["Ctrl+J"] = "じ",
  Henkan = "あ",              -- 特殊キーも出力に使える
  ["?"] = "？", ["+"] = "＋", -- 入力された記号
} }
-- bindings = {{keyname="a", context="input", command="delete_char"}}
```

- 文字キーは `a`～`z`、`A`～`Z`、`0`～`9` と記号（`?`、`@`、`[` 等）。`bindings` の `a` と `A` は同じキー。Lua で `+` を文字として使う場合は `romaji["+"]`、同時押しのキー名には `Plus` を使う。Lua の予約語や記号は `["..."]` で囲む。
- OS 修飾キーは `Shift`、`Ctrl`、`Alt`、`Win`（例：`Ctrl+Shift+J`）。通常のキーも1つ同時押しの修飾キーにできる（例：`Henkan+a`、`l+?`）。順序は問わないが、同じキーの重複はエラー。
- 特殊キー：`Space`、`Enter`、`Backspace`、`Escape`、`Up`、`Down`、`Left`、`Right`、`Henkan`、`Muhenkan`。`Left` / `Right` は矢印キー。Windows では変換／無変換は `VK_CONVERT` / `VK_NONCONVERT`。
- 記号名は `Minus` (`-`)、`Equal` (`=`)、`Plus` (`+`)、`Comma` (`,`)、`Period` (`.`)、`Slash` (`/`)、`Semicolon` (`;`)、`Quote` (`'`)、`BracketLeft` (`[`)、`BracketRight` (`]`)、`Backslash` (`\\`)、`Backquote` (`` ` ``)。`IntlBackslash` は配列から文字を取得できない場合の互換用コード。記号名は**文字の別名**であり、物理キー位置を固定しない。

Windows アダプターは現在の配列から **実際に入力される記号**を取得する（Shift や AltGr で入力した記号も対象）。例えば US の Shift+2 は `@`、JIS の Shift+2 は `"` なので、対応する記号名を設定する。`Shift+2` のような物理位置依存の指定より、`["@"]` / `["\""]` のような文字指定を推奨する。デッドキーやOSが先に奪うキーは使えない場合がある。

既定の句読点と括弧は `examples/romaji.lua` の `[","] = "、"`、`["."] = "。"`、`["["] = "「"`、`["]"] = "」"`。既定のコマンドは `examples/bindings.lua` を参照。ユーザーが `romaji` で単独キー（例：`Henkan`）を上書きした場合、同じキーの**既定の**コマンドより優先する。ユーザーが `bindings` でも明示した場合はコマンドを優先する。

fcitx5 アダプターは未実装。設定変更の反映にはアプリの再起動が必要。
