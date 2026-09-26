-- 標準キーバインド。settings.lua の bindings で同じ三つ組を上書きできる。
return { bindings = {
  {keyname = "Space",     context = "input",      command = "convert"},
  {keyname = "Space",     context = "conversion", command = "next_candidate"},
  {keyname = "Down",      context = "conversion", command = "next_candidate"},
  {keyname = "Up",        context = "conversion", command = "prev_candidate"},
  {keyname = "Henkan",    context = "conversion", command = "katakana"},
  {keyname = "Henkan",    context = "input",      command = "ime_on"},
  {keyname = "Muhenkan",  context = "input",      command = "ime_off"},
  {keyname = "Ctrl+Left", context = "conversion", command = "segment_shorter"},
  {keyname = "Ctrl+Right",context = "conversion", command = "segment_longer"},
  {keyname = "Enter",     context = "input",      command = "commit"},
  {keyname = "Backspace", context = "input",      command = "delete_char"},
  {keyname = "Escape",    context = "input",      command = "delete_all"},
  {keyname = "Enter",     context = "conversion", command = "commit"},
  {keyname = "Escape",    context = "conversion", command = "cancel"},
  {keyname = "Backspace", context = "conversion", command = "cancel"},
} }
