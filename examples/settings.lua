-- Copy to ~/.kakiume/settings.lua (also copy examples/romaji.tsv, final.tsv and symbols.tsv to this directory).
-- Define the entire romaji table in romaji.tsv. It is required.
return {
  romaji = "romaji.tsv", -- relative to this settings.lua
  final = "final.tsv", -- rules for the end of the input (a trailing n is ん)
  symbols = "symbols.tsv", -- symbol and bracket candidates
  -- keyevent = "keyevent.lua", -- copy examples/keyevent.lua or examples/macros2.lua
  -- Without keyevent, the bundled standard script is used.
  -- dictionaries = {{format = "kakiume-binary", path = "ipadic.kdict"}}, -- 推奨: CLIでCSVから事前生成
  -- dictionaries = {{format = "mecab-ipadic", path = "ipadic-utf8"}}, -- CSVを直接読む場合
  -- zenz is the default backend. Install the GGUF model and a dictionary (above).
  -- Missing/unavailable models fall back to the dictionary; no automatic downloads.
  conversion = {
    backend = "zenz", -- "dictionary" for dictionary-only live conversion
    -- Space waits for the latest live result, then enters segment editing.
    model = "models/zenz-v3-small-Q5_K_M.gguf", -- relative to settings.lua
    -- model_version = "v3", -- use "v3.2" only for a model trained with right context
    -- threads = 2,
    -- gpu_layers = 0, -- CPU by default; GPU also requires a cuda/vulkan build
    -- inference_limit = 2, -- prefix-repair rounds during explicit conversion
    -- candidates = 0, -- candidates listed per clause (1..10000); 0 lists all that the search finds
    -- english = true,  -- false: the dictionary offers no words written with Latin letters ("PC", "3D")
    -- numbers = true,  -- false: the dictionary offers no words written with digits ("5回", "1")
  },
  -- learning = {
  --   enabled = true,          -- 確定した変換を learning.tsv に記録して優先する（既定で有効）
  --   path = "learning.tsv",   -- relative to this settings.lua
  --   zenz_margin = 2.0,       -- 学習した表記を zenz が上書きするのに必要な確信度
  -- },
  -- user_dictionary = {
  --   enabled = true,                 -- kakiume ツールで登録した語を変換に使う（既定で有効）
  --   path = "user_dictionary.tsv",   -- relative to this settings.lua
  -- },
  -- appearance = {
  --   preedit = { foreground = "#202020", background = "#FFF2B3", underline = "solid" },
  --   converting = { foreground = "#FFFFFF", background = "#3467B2", underline = "bold" },
  --   -- underline: solid / dotted / bold / wavy / bold_wavy / none
  --   -- Underlines work without foreground/background; host support varies.
  -- },
}
