-- メジロ式（同時押し入力）のキー制御スクリプト。~/.kakiume/mejiro.lua にコピーし、
-- settings.jsonc に "keyevent": "mejiro.lua" を指定する。docs/mejiro.md 参照。
--
-- どれかのキーを離した時点で、押されているキー全部（key + pressed）を1つの和音として読む。
-- 各手は「子音 (S K N T)」「母音 (I A U Y)」「追加音 (n t k)」「長音 (l)」。左右とも同じ表を使う。
-- 出力は 左手 → 右手。各手は「かな → ー → 追加音」。押した順は見ない。
-- l は かなと一緒に押したときだけ「ー」になる（KNAl-TAl → がーたー）。
-- 右手の子音・母音だけの和音は文字入力にしない。そのうち 右手の U 単独（物理 H）は undo。

-- 物理キー名 = 役割（大文字: 子音・母音、小文字: 追加音）。
-- Muhenkan / Henkan は e_ / rb 同時押しでファームウェアが出すキーで、親指2つの同時押しとして読む。
local keys = {
  left = {
    Q = "l",
    Tab = "U", -- 左 U（G）と同じ。どちらか一方でも両方でも U
    W = "T", E = "Y", R = "I",
    L = "S", S = "K", A = "N", T = "A", G = "U",
    B = "n", Escape = "t", Space = "k",
    Muhenkan = "tk",
  },
  right = {
    J = "l",
    Delete = "U", -- 右 U（H）と同じ
    U = "I", I = "Y", D = "T",
    H = "U", N = "A", O = "N", C = "K", Y = "S",
    F = "n", Enter = "k", Backspace = "t",
    Henkan = "tk",
  },
}

-- 押しても何も起きないキー（# と * の mod-tap）。
-- 離したときに他のキーを巻き込まないよう、keyevent ではなくコアが握りつぶす。
ignore = {"Z", "K"}

-- 和音は「どれかのキーを離した時点」で読む。押下時に処理する設定にすると和音が壊れるので、
-- 既定の "release" を明示しておく。
trigger = "release"

-- 矢印はそのままアプリへ。Backspace は和音の親指キー。
passthrough = {"Left", "Right", "Up", "Down"}

-- Space / Enter / Escape / Backspace は和音のキーなので割り当てない。
-- 変換・確定・IME オフはメジロ式の和音（下の particle_exceptions）から command() で呼ぶ。
bindings = {
  imeoff = {Henkan = "ime_on"},
  conversion = {
    Down = "candidate_next", Up = "candidate_prev", Left = "focus_prev", Right = "focus_next",
    ["Shift>Left"] = "segment_shorter", ["Shift>Right"] = "segment_longer",
  },
}

-- 子音の行。a i u e o は あ段〜お段、ya yu yo は や段・ゆ段・よ段。
local rows = {
  [""]  = {a="あ", i="い", u="う", e="え", o="お", ya="や", yu="ゆ", yo="よ"},
  K     = {a="か", i="き", u="く", e="け", o="こ", ya="きゃ", yu="きゅ", yo="きょ"},
  S     = {a="さ", i="し", u="す", e="せ", o="そ", ya="しゃ", yu="しゅ", yo="しょ"},
  T     = {a="た", i="ち", u="つ", e="て", o="と", ya="ちゃ", yu="ちゅ", yo="ちょ"},
  N     = {a="な", i="に", u="ぬ", e="ね", o="の", ya="にゃ", yu="にゅ", yo="にょ"},
  TK    = {a="は", i="ひ", u="ふ", e="へ", o="ほ", ya="ひゃ", yu="ひゅ", yo="ひょ"},
  SKN   = {a="ま", i="み", u="む", e="め", o="も", ya="みゃ", yu="みゅ", yo="みょ"},
  ST    = {a="ら", i="り", u="る", e="れ", o="ろ", ya="りゃ", yu="りゅ", yo="りょ"},
  -- わ行の い段・え段は表に無いので推定（うぃ・うぇ）。必要なら書き換える。
  SK    = {a="わ", i="うぃ", u="う", e="うぇ", o="を", ya="ゐ", yu="いう", yo="ゑ"},
  KN    = {a="が", i="ぎ", u="ぐ", e="げ", o="ご", ya="ぎゃ", yu="ぎゅ", yo="ぎょ"},
  NS    = {a="ざ", i="じ", u="ず", e="ぜ", o="ぞ", ya="じゃ", yu="じゅ", yo="じょ"},
  TN    = {a="だ", i="ぢ", u="づ", e="で", o="ど", ya="ぢゃ", yu="ぢゅ", yo="ぢょ"},
  TKN   = {a="ば", i="び", u="ぶ", e="べ", o="ぼ", ya="びゃ", yu="びゅ", yo="びょ"},
  STK   = {a="ぱ", i="ぴ", u="ぷ", e="ぺ", o="ぽ", ya="ぴゃ", yu="ぴゅ", yo="ぴょ"},
  STKN  = {a="ふぁ", i="ふぃ", u="ヴ", e="ふぇ", o="ふぉ", ya="ふゃ", yu="ふゅ", yo="ふょ"},
  STN   = {a="ぁ", i="ぃ", u="ぅ", e="ぇ", o="ぉ", ya="ゃ", yu="ゅ", yo="ょ"},
}

-- 母音キー。文字列はその行のセル、{セル, 接尾} は セル+接尾。
local vowels = {
  A = "a", I = "i", U = "u", IA = "e", AU = "o",
  YA = "ya", YU = "yu", YAU = "yo",
  Y = {"a", "い"}, YIA = {"e", "い"}, IU = {"u", "い"},
  YI = {"yo", "う"}, YIU = {"yu", "う"}, IAU = {"o", "う"}, YIAU = {"u", "う"},
}

-- 例外かな。行 → 母音キー → かな。通常の合成と同じ結果のものも明示している。
local exceptions = {
  STKN = {U = "ヴ", YA = "ふゃ", YU = "ふゅ", YAU = "ふょ", IU = "てゅ", YIU = "ヴゅ"},
  SK   = {U = "ゎ", YA = "ゐ", YU = "いう", YAU = "ゑ", IU = "うい", YIU = "うう"},
  TN   = {U = "づ", YA = "てぃ", YU = "でゅ", YAU = "でぃ", IU = "とぅ", YIU = "どぅ"},
}

-- 追加音。かなと一緒に押したとき、その手のかなの後ろに付く。
local extras = {n = "ん", t = "つ", k = "く", nt = "ち", tk = "き", ntk = "っ"}

-- 追加音だけを押したとき（子音・母音が左右どちらにも無いとき）の助詞。
local particles = {
  left  = {t = "に", k = "の", tk = "で", nt = "と", ntk = "を"},
  right = {t = "は", k = "の", tk = "も", nt = "か", ntk = "へ"},
}
-- 左→右の順に出す。右がこの助詞で左が違うときだけ、これを先に出す（t-k → のに）。
local first_particle = "の"

-- 追加音だけの特別な組み合わせ。"左-右"。{key = キー名} はそのキーを押した扱い。
local particle_exceptions = {
  ["-k"] = "が", ["k-k"] = "のが", ["nt-nt"] = "や",
  ["n-"] = {key = "Space"}, ["-n"] = {key = "Enter"}, ["n-n"] = {key = "Tab"},
  ["n-t"] = "。", ["n-k"] = "、", ["n-nt"] = "？", ["n-tk"] = "！",
  ["ntk-n"] = {key = "Muhenkan"}, -- IME OFF
}

-- ---- ここから下は表を読む処理 ----

-- 文字の並びは順不同なので、表のキーを並べ替えた形にそろえる（TK も KT も同じ）。
local function sorted(s)
  local t = {}
  for c in s:gmatch(".") do t[#t + 1] = c end
  table.sort(t)
  return table.concat(t)
end
local function normalized(map)
  local out = {}
  for k, v in pairs(map) do out[sorted(k)] = v end
  return out
end
rows, vowels, extras = normalized(rows), normalized(vowels), normalized(extras)
particles.left, particles.right = normalized(particles.left), normalized(particles.right)
for row, map in pairs(exceptions) do exceptions[row] = normalized(map) end
exceptions = normalized(exceptions)
do
  local out = {}
  for k, v in pairs(particle_exceptions) do
    local left, right = k:match("^(.-)%-(.-)$")
    out[sorted(left) .. "-" .. sorted(right)] = v
  end
  particle_exceptions = out
end

local sides = {"left", "right"}

-- 押されているキー名から、手ごとの子音 C・母音 V・追加音 E の文字集合を作る。
local function hands_of(names)
  local hands = {
    left = {C = "", V = "", E = "", L = ""},
    right = {C = "", V = "", E = "", L = ""},
  }
  for _, name in ipairs(names) do
    for _, side in ipairs(sides) do
      local roles = keys[side][name]
      if roles then
        for r in roles:gmatch(".") do
          local kind = r:match("[SKNT]") and "C"
            or (r:match("[IAUY]") and "V" or (r == "l" and "L" or "E"))
          local hand = hands[side]
          if not hand[kind]:find(r, 1, true) then hand[kind] = hand[kind] .. r end
        end
      end
    end
  end
  for _, side in ipairs(sides) do
    for _, kind in ipairs({"C", "V", "E", "L"}) do
      hands[side][kind] = sorted(hands[side][kind])
    end
  end
  return hands
end

local function kana(c, v)
  if v == "" then return nil end -- 子音だけの手は無視する
  local exception = exceptions[c]
  if exception and exception[v] then return exception[v] end
  local row, spec = rows[c], vowels[v]
  if not row or not spec then return nil end
  if type(spec) == "string" then return row[spec] end
  local base = row[spec[1]]
  return base and (base .. spec[2])
end

-- 和音を、文字列か {key = キー名} か {undo = true} の並びにする。
local function compose(names)
  local hands = hands_of(names)
  local l, r = hands.left, hands.right
  -- 右手の子音・母音だけ（ほかのキーなし）は文字入力にしない。U 単独だけ undo。
  if l.C .. l.V .. l.E .. l.L == "" and r.E .. r.L == "" then
    if r.C == "" and r.V == "U" then return {{undo = true}} end
    return {}
  end
  local out = {}
  local any_kana = false
  for _, side in ipairs(sides) do
    local hand = hands[side]
    if hand.C ~= "" or hand.V ~= "" then any_kana = true end
  end
  if any_kana then
    for _, side in ipairs(sides) do
      local hand = hands[side]
      local dropped = false
      if hand.C ~= "" or hand.V ~= "" then
        local text = kana(hand.C, hand.V)
        if text then
          out[#out + 1] = hand.L ~= "" and text .. "ー" or text
        else
          dropped = true
        end
      end
      if not dropped and hand.E ~= "" and extras[hand.E] then out[#out + 1] = extras[hand.E] end
    end
    return out
  end
  local le, re = l.E, r.E
  local special = particle_exceptions[le .. "-" .. re]
  if special then return {special} end
  local lt = le ~= "" and (particles.left[le] or extras[le]) or nil
  local rt = re ~= "" and (particles.right[re] or extras[re]) or nil
  if rt and rt == first_particle and lt ~= first_particle then lt, rt = rt, lt end
  local out = {}
  if lt then out[#out + 1] = lt end
  if rt then out[#out + 1] = rt end
  return out
end

-- Space / Enter は bindings を通さず、状態を見て command() か press() を呼ぶ。
local function send(item)
  if type(item) == "string" then
    insert(item)
  elseif item.key == "Space" then
    if context == "conversion" then command("candidate_next")
    elseif preedit_text ~= "" then command("convert")
    else press("Space") end
  elseif item.key == "Enter" then
    if preedit_text ~= "" then command("commit") else press("Enter") end
  elseif item.key == "Muhenkan" then
    command("ime_off")
  else
    press(item.key)
  end
end

-- 和音ごとに入れた読み（かな）。undo で後ろから消す。確定・変換・ほかのキーで捨てる。
-- preedit_text はライブ変換で漢字になるので、読みの照合には使わず、自分で持つ。
local history = {}

local function length(s) return select(2, s:gsub("[^\128-\191]", "")) end

local function undo()
  local last = history[#history]
  if not last or context ~= "input" or length(last) > 30 then
    history = {}
    return
  end
  history[#history] = nil
  for _ = 1, length(last) do command("delete_char") end
end

function keyevent()
  if not (keys.left[key] or keys.right[key]) then
    history = {}
    default()
    return
  end
  if preedit_text == "" or context ~= "input" then history = {} end
  local names = {key}
  for name in pairs(pressed) do names[#names + 1] = name end
  local typed, cut = "", false
  for _, item in ipairs(compose(names)) do
    if type(item) == "string" then
      send(item)
      typed = typed .. item
    elseif item.undo then
      undo()
    else
      -- Space / Enter などは入力の流れを切る。
      send(item)
      cut = true
    end
  end
  if cut then
    history = {}
  elseif typed ~= "" then
    history[#history + 1] = typed
    if #history > 50 then table.remove(history, 1) end
  end
  -- 残りのキーを離しても、もう一度発火しない。新しいキーを押すと再び和音に加わる。
  ignore_keyevent_pressed()
end
