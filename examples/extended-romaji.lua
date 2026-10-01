-- 任意の拡張入力例。既定配列は残り、以下のキーだけを上書きする。
-- settings.lua で romaji = "extended-romaji.lua" を指定して利用する。
-- l>d は l を保持したまま d を押す（l を離してから d ではない）。
return {
  romaji = {
    ["L>D"] = {text = "ない", convert = false},
    ["L>K"] = {text = "感じ", reading = "かんじ", convert = false},
    ["L>J"] = {text = "漢字", reading = "かんじ", convert = false},
    ["L>R"] = {alternatives = {"かえりたい", "かえたい"}},
    ["L>T"] = {
      parts = {
        {alternatives = {"かえり", "かえ"}},
        {text = "たい", convert = false},
      },
    },
    -- 連続入力にも同じ形式を使える：
    -- ZZ = {text = "ない", convert = false},
  },
}
