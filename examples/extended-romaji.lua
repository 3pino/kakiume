-- 任意の拡張入力例。既定配列は残り、以下のキーだけを上書きする。
-- settings.lua で romaji = "extended-romaji.lua" を指定して利用する。
-- l>d は l を保持したまま d を押す（l を離してから d ではない）。
return {
  romaji = {
    ["l>d"] = {text = "ない", convert = false},
    ["l>k"] = {text = "感じ", reading = "かんじ", convert = false},
    ["l>j"] = {text = "漢字", reading = "かんじ", convert = false},
    -- 連続入力にも同じ形式を使える：
    -- zz = {text = "ない", convert = false},
  },
}
