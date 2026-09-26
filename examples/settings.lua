-- Copy to ~/.kakiume/settings.lua (also copy examples/romaji.lua to this directory).
-- Without settings.lua, the same romaji.lua is embedded as the default at build time.
return {
  romaji = "romaji.lua", -- relative to this settings.lua
  -- dictionaries = {}, -- MeCab IPADIC support is planned, not implemented yet.
}
