-- settings.lua で romaji = "macros.lua" を指定。
-- 通常の配列は既定のまま。関数は引数なし、参照用のグローバル変数は自動で用意される。
-- 使える変数と戻り値は docs/macros.md を参照。

return {
  romaji = {
    ["L>D"] = {macro = "negative"},
    ["Y>W|E|R"] = {macro = "negative"}, -- Yの後、W/E/Rの任意の非空部分集合
  },
  macros = {
    negative = function()
      -- 例：末尾の未処理 k を ka に置き換え、固定「ない」を追加。
      -- 完全な動詞活用判定ではなく、API の最小例。
      local previous = history[1]
      if previous and previous.kind == "key"
          and previous.key == "K" and pending_text == "k" then
        return {
          {delete = 1},
          {romaji = "ka"},
          {text = "ない", convert = false},
        }
      end
      return {text = "ない", convert = false}
    end,
  },
}
