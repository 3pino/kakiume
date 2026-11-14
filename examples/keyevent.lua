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
        ["Ctrl>Delete"] = "forget_candidate",
    },
}

-- キーを押した時点で処理する（既定は離した時点）。体感の遅延が減る。ほかのキーと組み合わせて使うキー
-- （bindings に修飾キーや同時押しとして書いたキー）と、それらを押している間のキーは、従来どおり
-- 離した時点で判定する。修飾キー・同時押しの判定を書き換える独自スクリプトでは "release" のままにする。
trigger = "press"

-- 入力中でも、アプリへそのまま渡すキー（IMEオフ中と同じ扱い）。修飾キーの有無を問わず、
-- 入力中の bindings に一致しない押下だけが対象で、keyevent() 等のフックは呼ばない。
-- 押した時点でアプリへ渡るので、OSのリピートで長押しできる。
passthrough = {"Left", "Right", "Up", "Down", "Backspace"}

function keyevent()
    default()
end

-- 任意のフック。binding_command は実行前に照合した名前（未登録なら nil）。
-- function before_bindings() end
-- function after_bindings() end
--
-- 配送方針は初期値 modifiers_hold、IMEオン／オフとの自動連動なし。
-- imeoff 入力ではLuaフックを呼ばない。配送方針の変更はbindingsでも指定できる。
