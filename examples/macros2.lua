-- 独自制御のサンプル。任意のファイル名で指定できる。
-- 通常はキー解放時に論理入力を判定し、bindings未登録ならkeyevent()を呼ぶ。
-- ルール1: モディファイア扱いされるキーは対象外。
-- A↓ B↓ C↓ C↑ で key="C", modifiers={A=true,B=true} として発動する。
-- 修飾に使ったAとBは、自身の解放では発動しない。
-- settings.jsonc: "keyevent": "macros2.lua" （romaji.tsv とは別に指定）。
-- ルール2: modifierslr は左右を区別する。LShift を押しながら A を押すと、
-- key = "A", modifiers.Shift = true, modifierslr.LShift = true となる。
-- ルール3: bindingsを照合後、before_bindings → 適用可否確認・実行 → after_bindings。
-- 実行できれば終了。登録済みだが適用不可ならdefault、未登録ならkeyeventを呼ぶ。
bindings = {
  input = {
    Space = "convert",
    Muhenkan = "ime_off",
    Enter = "commit",
    Backspace = "delete_char",
    Escape = "delete_all",
  },
  imeoff = {Henkan = "ime_on"},
  conversion = {
    Space = "candidate_next",
    Down = "candidate_next",
    Up = "candidate_prev",
    Henkan = "katakana",
    Left = "focus_prev",
    Right = "focus_next",
    ["Shift>Left"] = "segment_shorter",
    ["Shift>Right"] = "segment_longer",
    Enter = "commit",
    Escape = "cancel",
    Backspace = "cancel",
  },
}

local mode_ja = "" -- この入力コンテキストの関数から参照・更新できる。

-- F1 キーで速記モードに入るサンプル
-- history は要らなくなる。その機能はこのように自前で持たせられるようになるため。
function keyevent()
  if context == "input" then
    if mode_ja == "" then
      if key == "F1" then
        mode_ja = "sokki_p"
      else
        default()
      end
    elseif mode_ja == "sokki_p" then
      if key == "P" then
        insert {text = "たい", convert = false}
      else
        mode_ja = ""
        default()
      end
    else
      return
    end
  else
    return
  end
end


