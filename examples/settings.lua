-- Copy to ~/.kakiume/settings.lua (also copy examples/romaji.lua to this directory).
-- Without settings.lua, the same romaji.lua is embedded as the default at build time.
return {
  romaji = "romaji.lua", -- relative to this settings.lua
  -- bindings = "bindings.lua", -- optional; defaults are embedded from examples/bindings.lua
  -- dictionaries = {{format = "mecab-ipadic", path = "ipadic-utf8"}},
  -- appearance = {
  --   preedit = { foreground = "#202020", background = "#FFF2B3" },
  --   converting = { foreground = "#FFFFFF", background = "#3467B2" },
  -- },
}
