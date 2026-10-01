-- Copy to ~/.kakiume/settings.lua (also copy examples/romaji.lua to this directory).
-- Without settings.lua, the same romaji.lua is embedded as the default at build time.
return {
  romaji = "romaji.lua", -- relative to this settings.lua
  -- romaji = {"romaji.lua", "romaji2.lua", "macros.lua"}, -- later files override earlier ones
  -- bindings = {"bindings.lua", "bindings2.lua"}, -- later files override the same key/context
  -- bindings = "bindings.lua", -- optional; defaults are embedded from examples/bindings.lua
  -- dictionaries = {{format = "kakiume-binary", path = "ipadic.kdict"}}, -- 推奨: CLIでCSVから事前生成
  -- dictionaries = {{format = "mecab-ipadic", path = "ipadic-utf8"}}, -- CSVを直接読む場合
  -- appearance = {
  --   preedit = { foreground = "#202020", background = "#FFF2B3" },
  --   converting = { foreground = "#FFFFFF", background = "#3467B2" },
  -- },
}
