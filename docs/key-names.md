# `romaji.lua` のキー名

同じ `romaji` テーブルに、連続入力のローマ字規則と修飾キー付き／Space シフトの規則を書ける。`+` を含む Lua のキーには `[...]` が必要。

```lua
return {
  romaji = {
    ka = "か",                 -- 連続した文字入力
    ["Ctrl+J"] = "じ",        -- Ctrl を押しながら J
    ["Shift+J"] = "ぢ",
    ["Space+E"] = "き",       -- Space を押しながら E
    ["Space+Shift+E"] = "ぎ",
    ["Ctrl+Space"] = "　",   -- OS に横取りされる環境では利用不可
    ["Space+Minus"] = "〜", -- Minus の物理キーを Space シフト
    [","] = "、", ["."] = "。", ["["] = "「", ["]"] = "」", -- 標準の句読点・括弧
  },
}
```

## 対応する名前

- キー本体（`+` の右端）：**`A`～`Z`、`0`～`9`、`Space`**、下記の記号名。英字は大文字で指定する。
- 通常の修飾キー：`Ctrl`、`Shift`、`Alt`、`Win`。大文字・小文字を区別する。左／右は区別しない。順序は任意（`Ctrl+Shift+J` と `Shift+Ctrl+J` は同じ規則）。同じ修飾キーの重複はエラー。
- `Space` を左側に置くと、押し続けている間のシフトキーとして扱う。`Space+E` の場合、Space を離す前に E を押す。`Space+Space` は指定できない。
- `Backspace`・`Enter`・矢印・変換／無変換キーは**コマンド用**で、`romaji` の割り当て先には指定できない。通常のローマ字キーは従来どおり小文字（例：`ka`）。

### 記号キー

修飾付き規則には次のキー名を使う。
| 名前 | 意味 |
| --- | --- |
| `Minus` | `-` |
| `Equal` | `=` |
| `Comma` | `,` |
| `Period` | `.` |
| `Slash` | `/` |
| `Semicolon` | `;` |
| `Quote` | `'` |
| `BracketLeft` | `[` |
|`BracketRight` | `]` |
| `Backslash` | `\\` |
| `Backquote` | `` ` `` |
| `IntlBackslash` | 専用コード |


**修飾なし**のローマ字表では記号をそのまま書く。標準配列には `[","] = "、"`、`["."] = "。"`、`["["] = "「"`、`["]"] = "」"`、`["-"] = "ー"` がある。
Windows の `VK_OEM_*` は配列によって刻印・入力文字・配置が異なる。上記は**キーイベントの識別名**で、JIS/US 配列間で同じ印字文字を保証するものではない。Shift を押しても記号キー名は変わらず、例えば `Shift+Minus` は `_` ではなく Shift を押した Minus キーとして判定する。

`Space+...` の規則を一つでも定義すると、Space 単独のコマンドは**Space のキー解放時**に実行される。入力中なら変換、未入力なら半角スペースになる。Space を押してから割り当てのない英字を押した場合は、先に半角スペースを確定してから英字を処理する。同時押しの出力は未確定文字列に追加される。コマンドのキー名では `Enter`、`Backspace`、`Escape`、`Up`、`Down`、`Left`、`Right`、`Henkan`（変換キー）、`Muhenkan`（無変換キー）も使用できる。`Left` / `Right` は左右の**矢印キー**で、Shift/Ctrl等の修飾キーと区別する（例：`Ctrl+Left`）。Windowsではそれぞれ `VK_LEFT` / `VK_RIGHT`、`Henkan` / `Muhenkan` は `VK_CONVERT` / `VK_NONCONVERT` に対応する。IME内の操作は `docs/configuration.md` を参照。

fcitx5 アダプターは未実装。設定の反映にはアプリの再起動が必要。
