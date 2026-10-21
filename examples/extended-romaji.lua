-- 拡張入力だけを持つ文字変換表の例。
-- settings.lua で romaji = "extended-romaji.lua" を指定する。
-- 通常のローマ字入力も使う場合は、その規則全体をこの表へ記述する。
-- L>D はLを保持し、Dを押して先に離す。
return {
  romaji = {
    ["L>D"] = {text = "ない", convert = false},
    ["L>K"] = {text = "感じ", reading = "かんじ", convert = false},
    ["L>J"] = {text = "漢字", reading = "かんじ", convert = false},
    ["L>R"] = {alternatives = {"かえりたい", "かえたい"}},
    ["L>T"] = {text = "ないといけない", reading = "ないといけない", restruct = true},
    ZZ = {text = "ない", convert = false},
    EnterA = "あ",
    F12 = "十二",
    F1N2 = "一と二",
  },
}
