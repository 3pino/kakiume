-- settings.jsonc: "keyevent": "keyevent.lua"
-- 通常の文字変換表は romaji.tsv。制御用の関数は入力コンテキストごとに保持される。
bindings = {
    input = {
        Space = "convert", Muhenkan = "ime_off", Zenhan = "ime_toggle",
        Enter = "commit", Backspace = "delete_char", Escape = "delete_all",
        -- 直前に学習した確定を、確認のうえ削除する。
        ["Ctrl>Delete"] = "forget_last",
        -- ユーザー辞書への登録画面を開く（入力中の読みを入れておく）。
        ["Ctrl>F7"] = "register_word",
        -- 入力中も、読みの表記を切り替える（入力全体を固定表記にする）。
        F6 = "hiragana", F7 = "katakana", F8 = "half_katakana", F9 = "alphabet", F10 = "half_alphabet",
    },
    imeoff = {Henkan = "ime_on", Zenhan = "ime_toggle"},
    conversion = {
        Space = "candidate_next", Down = "candidate_next", Up = "candidate_prev",
        Henkan = "katakana", Zenhan = "ime_toggle", Left = "focus_prev", Right = "focus_next",
        ["Shift>Left"] = "segment_shorter", ["Shift>Right"] = "segment_longer",
        Enter = "commit", Escape = "cancel", Backspace = "cancel",
        ["Ctrl>Delete"] = "forget_candidate",
        -- ユーザー辞書への登録画面を開く（フォーカス中の文節の読みと表記を入れておく）。
        ["Ctrl>F7"] = "register_word",
        -- 読みの表記を切り替える。F9/F10 は続けて押すと小文字 → 大文字 → 先頭だけ大文字。
        F6 = "hiragana", F7 = "katakana", F8 = "half_katakana", F9 = "alphabet", F10 = "half_alphabet",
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
