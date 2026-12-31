// Pure checks of the fcitx5 key/preedit conversion. No fcitx5 instance is started.
#undef NDEBUG
#include <cassert>
#include <cstring>
#include "key_mapping.h"
#include "preedit_text.h"

using fcitx::Key;
using fcitx::KeyState;
using fcitx::KeyStates;

static KakiumePhysicalKeyEvent map(Key key, bool release = false) {
    KakiumePhysicalKeyEvent e{};
    assert(kakiume_event_for_key(key, release, &e));
    return e;
}

int main() {
    // Letters are uppercase regardless of Shift/CapsLock; the token is the keycode.
    auto a = map(Key(FcitxKey_a, KeyStates(), 38));
    assert(a.kind == KAKIUME_KEY_DOWN && a.codepoint == 'A' && a.modifiers == 0 && a.physical == 38);
    auto sa = map(Key(FcitxKey_A, KeyStates(KeyState::Shift), 38), true);
    assert(sa.kind == KAKIUME_KEY_UP && sa.codepoint == 'A' && sa.modifiers == KAKIUME_MOD_SHIFT && sa.physical == 38);

    // Space, digits, layout-resolved symbols (US Shift+2 is '@', JIS is '"').
    assert(map(Key(FcitxKey_space, KeyStates(), 65)).codepoint == ' ');
    assert(map(Key(FcitxKey_5, KeyStates(), 14)).codepoint == '5');
    assert(map(Key(FcitxKey_KP_7, KeyStates(), 79)).codepoint == '7');
    assert(map(Key(FcitxKey_at, KeyStates(KeyState::Shift), 11)).codepoint == '@');
    assert(map(Key(FcitxKey_quotedbl, KeyStates(KeyState::Shift), 11)).codepoint == '"');
    assert(map(Key(FcitxKey_minus, KeyStates(), 20)).codepoint == '-');
    // The yen key and the backslash key (ro on JIS keyboards) are two keys.
    assert(map(Key(FcitxKey_yen, KeyStates(), 132)).codepoint == KAKIUME_KEY_YEN);
    assert(map(Key(FcitxKey_backslash, KeyStates(), 97)).codepoint == '\\');
    assert(map(Key(FcitxKey_backslash, KeyStates(), 51)).codepoint == '\\');
    // The common Japanese layout types a backslash with the yen key.
    assert(map(Key(FcitxKey_backslash, KeyStates(), 132)).codepoint == KAKIUME_KEY_YEN);

    // The key without Shift: digits by keycode, symbols by the keycode and what Shift typed.
    auto base = [](Key key) { return map(key).base; };
    assert(base(Key(FcitxKey_numbersign, KeyStates(KeyState::Shift), 12)) == '3');
    assert(base(Key(FcitxKey_parenright, KeyStates(KeyState::Shift), 19)) == '0');
    assert(base(Key(FcitxKey_braceleft, KeyStates(KeyState::Shift), 35)) == '['); // JIS
    assert(base(Key(FcitxKey_braceleft, KeyStates(KeyState::Shift), 34)) == '['); // US
    assert(base(Key(FcitxKey_braceright, KeyStates(KeyState::Shift), 51)) == ']'); // JIS
    assert(base(Key(FcitxKey_bar, KeyStates(KeyState::Shift), 51)) == '\\'); // US
    assert(base(Key(FcitxKey_less, KeyStates(KeyState::Shift), 59)) == ',');
    assert(base(Key(FcitxKey_question, KeyStates(KeyState::Shift), 61)) == '/');
    assert(base(Key(FcitxKey_asciitilde, KeyStates(KeyState::Shift), 21)) == '^'); // JIS
    assert(base(Key(FcitxKey_bar, KeyStates(KeyState::Shift), 132)) == KAKIUME_KEY_YEN);
    assert(base(Key(FcitxKey_underscore, KeyStates(KeyState::Shift), 97)) == '\\');
    assert(base(Key(FcitxKey_A, KeyStates(KeyState::Shift), 38)) == 'A');
    assert(base(Key(FcitxKey_a, KeyStates(), 38)) == 'A');
    assert(base(Key(FcitxKey_exclam, KeyStates(KeyState::Shift), 200)) == 0); // An unknown key
    assert(map(Key(FcitxKey_KP_Add, KeyStates(), 86)).codepoint == '+');

    // Named keys.
    assert(map(Key(FcitxKey_Return, KeyStates(), 36)).codepoint == KAKIUME_KEY_ENTER);
    assert(map(Key(FcitxKey_KP_Enter, KeyStates(), 104)).codepoint == KAKIUME_KEY_ENTER);
    assert(map(Key(FcitxKey_BackSpace, KeyStates(), 22)).codepoint == KAKIUME_KEY_BACKSPACE);
    assert(map(Key(FcitxKey_Escape, KeyStates(), 9)).codepoint == KAKIUME_KEY_ESCAPE);
    assert(map(Key(FcitxKey_Left, KeyStates(), 113)).codepoint == KAKIUME_KEY_LEFT_ARROW);
    assert(map(Key(FcitxKey_Muhenkan, KeyStates(), 102)).codepoint == KAKIUME_KEY_MUHENKAN);
    assert(map(Key(FcitxKey_Henkan, KeyStates(), 100)).codepoint == KAKIUME_KEY_HENKAN);
    assert(map(Key(FcitxKey_ISO_Left_Tab, KeyStates(KeyState::Shift), 23)).codepoint == KAKIUME_KEY_TAB);
    assert(map(Key(FcitxKey_Delete, KeyStates(KeyState::Ctrl), 119)).codepoint == KAKIUME_KEY_DELETE);
    assert(map(Key(FcitxKey_KP_Delete, KeyStates(KeyState::Ctrl), 91)).codepoint == KAKIUME_KEY_DELETE);
    assert(map(Key(FcitxKey_Page_Down, KeyStates(), 117)).codepoint == KAKIUME_KEY_PAGEDOWN);
    assert(map(Key(FcitxKey_KP_Page_Down, KeyStates(), 89)).codepoint == KAKIUME_KEY_PAGEDOWN);
    assert(map(Key(FcitxKey_F1, KeyStates(), 67)).codepoint == KAKIUME_KEY_F1);
    assert(map(Key(FcitxKey_F12, KeyStates(), 96)).codepoint == KAKIUME_KEY_F1 + 11);

    // Modifier keys: own modifier is present while pressed and gone once released.
    auto shift_down = map(Key(FcitxKey_Shift_L, KeyStates(), 50));
    assert(shift_down.codepoint == KAKIUME_KEY_LSHIFT && shift_down.modifiers == KAKIUME_MOD_SHIFT);
    auto shift_up = map(Key(FcitxKey_Shift_L, KeyStates(KeyState::Shift), 50), true);
    assert(shift_up.codepoint == KAKIUME_KEY_LSHIFT && shift_up.modifiers == 0);
    assert(map(Key(FcitxKey_Control_R, KeyStates(), 105)).codepoint == KAKIUME_KEY_RCTRL);
    auto ctrl_c = map(Key(FcitxKey_c, KeyStates(KeyState::Ctrl) | KeyState::Alt | KeyState::Super, 54));
    assert(ctrl_c.modifiers == (KAKIUME_MOD_CTRL | KAKIUME_MOD_ALT | KAKIUME_MOD_WIN));
    // Lock states are not modifiers for the core.
    assert(map(Key(FcitxKey_a, KeyStates(KeyState::CapsLock) | KeyState::NumLock, 38)).modifiers == 0);

    // Virtual keys made up by the core (no physical token) become real fcitx5 keys.
    auto tab = kakiume_virtual_key(KAKIUME_KEY_TAB, 0);
    assert(tab.isValid() && tab.sym() == FcitxKey_Tab && tab.code() == 23);
    auto enter = kakiume_virtual_key(KAKIUME_KEY_ENTER, KAKIUME_MOD_SHIFT);
    assert(enter.sym() == FcitxKey_Return && enter.states().test(KeyState::Shift));
    assert(kakiume_virtual_key('Q', 0).sym() == FcitxKey_q);
    assert(!kakiume_virtual_key(KAKIUME_KEY_LSHIFT, 0).isValid());

    // Keys with no representation are rejected instead of being delivered as code 0.
    KakiumePhysicalKeyEvent e{};
    assert(!kakiume_event_for_key(Key(FcitxKey_dead_acute, KeyStates(), 24), false, &e));
    assert(!kakiume_event_for_key(Key(FcitxKey_Caps_Lock, KeyStates(), 66), false, &e));

    // Virtual keyboards without keycodes still get a stable token.
    assert(map(Key(FcitxKey_a, KeyStates(), 0)).physical == (0x40000000u | FcitxKey_a));

    // Round trip of modifiers for replayed keys.
    assert(kakiume_key_states(KAKIUME_MOD_SHIFT | KAKIUME_MOD_CTRL) == (KeyStates(KeyState::Shift) | KeyState::Ctrl));

    // Preedit: focused segment is highlighted by byte range; the cursor is at the end while typing.
    char preedit[] = "きょうは";
    KakiumeResult r{};
    r.preedit = preedit;
    fcitx::Text plain = kakiume_preedit_text(r);
    assert(plain.size() == 1 && plain.toString() == "きょうは" && plain.cursor() == (int)strlen(preedit));
    assert(plain.formatAt(0).test(fcitx::TextFormatFlag::Underline) && !plain.formatAt(0).test(fcitx::TextFormatFlag::HighLight));
    r.focus_start = 3; r.focus_len = 6; // "ょう" is bytes 3..9? use character boundaries below
    r.focus_start = 3; r.focus_len = 3;
    fcitx::Text seg = kakiume_preedit_text(r);
    assert(seg.size() == 3 && seg.stringAt(0) == "き" && seg.stringAt(1) == "ょ" && seg.stringAt(2) == "うは");
    assert(!seg.formatAt(0).test(fcitx::TextFormatFlag::HighLight));
    assert(seg.formatAt(1).test(fcitx::TextFormatFlag::HighLight) && seg.formatAt(1).test(fcitx::TextFormatFlag::Underline));
    assert(!seg.formatAt(2).test(fcitx::TextFormatFlag::HighLight));
    assert(seg.cursor() == 3); // The candidate window follows the focused segment.
    r.focus_start = 100; // Out of range: ignored, never reads past the string.
    assert(kakiume_preedit_text(r).size() == 1 && kakiume_preedit_text(r).cursor() == (int)strlen(preedit));
    char empty[] = "";
    r.preedit = empty; r.focus_start = 0; r.focus_len = 0;
    assert(kakiume_preedit_text(r).size() == 0);
    return 0;
}
