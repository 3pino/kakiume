-- settings.lua: keyevent = "keyevent.lua"
-- 通常の文字変換表は romaji.lua。制御用の関数は入力コンテキストごとに保持される。
bindings = {
    input = {
        Space = "convert", Muhenkan = "ime_off",
        Enter = "commit", Backspace = "delete_char", Escape = "delete_all",
    },
    imeoff = {Henkan = "ime_on"},
    conversion = {
        Space = "candidate_next", Down = "candidate_next", Up = "candidate_prev",
        Henkan = "katakana", Left = "focus_prev", Right = "focus_next",
        ["Shift>Left"] = "segment_shorter", ["Shift>Right"] = "segment_longer",
        Enter = "commit", Escape = "cancel", Backspace = "cancel",
    },
}

function keyevent()
    default()
end

-- 任意のフック。binding_command は実行前に照合した名前（未登録なら nil）。
-- function before_bindings() end
-- function after_bindings() end
--
-- 配送方針は初期値 modifiers_hold、IMEオン／オフとの自動連動なし。
-- imeoff 入力ではLuaフックを呼ばない。配送方針の変更はbindingsでも指定できる。
