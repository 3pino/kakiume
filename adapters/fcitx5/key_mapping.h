#pragma once
// Pure fcitx5 <-> kakiume key conversion. Depends only on fcitx-utils (no engine state).
#include <cstdint>
#include <fcitx-utils/key.h>
#include <fcitx-utils/keysym.h>
#include "kakiume.h"

// Opaque stable token for one physical key: the X/evdev keycode, which does not
// change with layout, Shift or Caps Lock between a press and its release.
// Virtual keyboards may report no keycode; fall back to the keysym.
static inline uint32_t kakiume_physical_token(const fcitx::Key& key) {
    if (key.code() > 0) return static_cast<uint32_t>(key.code());
    return 0x40000000u | (static_cast<uint32_t>(key.sym()) & 0x3fffffffu);
}

static inline uint32_t kakiume_modifier_bit(fcitx::KeySym sym) {
    switch (sym) {
    case FcitxKey_Shift_L: case FcitxKey_Shift_R: return KAKIUME_MOD_SHIFT;
    case FcitxKey_Control_L: case FcitxKey_Control_R: return KAKIUME_MOD_CTRL;
    case FcitxKey_Alt_L: case FcitxKey_Alt_R: case FcitxKey_Meta_L: case FcitxKey_Meta_R: return KAKIUME_MOD_ALT;
    case FcitxKey_Super_L: case FcitxKey_Super_R: return KAKIUME_MOD_WIN;
    default: return 0;
    }
}

// Maps a layout-resolved keysym to the core's key code. Returns 0 when the key
// has no representation (dead keys, unknown keys); such keys are not handled.
static inline uint32_t kakiume_key_code(fcitx::KeySym sym) {
    const uint32_t s = static_cast<uint32_t>(sym);
    if (s >= 'a' && s <= 'z') return s - 'a' + 'A';
    if (s >= 'A' && s <= 'Z') return s;
    if (s >= '0' && s <= '9') return s;
    if (s >= FcitxKey_KP_0 && s <= FcitxKey_KP_9) return '0' + (s - FcitxKey_KP_0);
    if (s >= FcitxKey_F1 && s <= FcitxKey_F24) return KAKIUME_KEY_F1 + (s - FcitxKey_F1);
    switch (sym) {
    case FcitxKey_space: return ' ';
    case FcitxKey_Return: case FcitxKey_KP_Enter: return KAKIUME_KEY_ENTER;
    case FcitxKey_BackSpace: return KAKIUME_KEY_BACKSPACE;
    case FcitxKey_Escape: return KAKIUME_KEY_ESCAPE;
    case FcitxKey_Up: case FcitxKey_KP_Up: return KAKIUME_KEY_UP_ARROW;
    case FcitxKey_Down: case FcitxKey_KP_Down: return KAKIUME_KEY_DOWN_ARROW;
    case FcitxKey_Left: case FcitxKey_KP_Left: return KAKIUME_KEY_LEFT_ARROW;
    case FcitxKey_Right: case FcitxKey_KP_Right: return KAKIUME_KEY_RIGHT_ARROW;
    case FcitxKey_Muhenkan: return KAKIUME_KEY_MUHENKAN;
    case FcitxKey_Henkan: return KAKIUME_KEY_HENKAN;
    case FcitxKey_Tab: case FcitxKey_ISO_Left_Tab: return KAKIUME_KEY_TAB;
    case FcitxKey_Delete: case FcitxKey_KP_Delete: return KAKIUME_KEY_DELETE;
    case FcitxKey_Home: case FcitxKey_KP_Home: return KAKIUME_KEY_HOME;
    case FcitxKey_End: case FcitxKey_KP_End: return KAKIUME_KEY_END;
    case FcitxKey_Page_Up: case FcitxKey_KP_Page_Up: return KAKIUME_KEY_PAGEUP;
    case FcitxKey_Page_Down: case FcitxKey_KP_Page_Down: return KAKIUME_KEY_PAGEDOWN;
    case FcitxKey_Insert: case FcitxKey_KP_Insert: return KAKIUME_KEY_INSERT;
    case FcitxKey_Zenkaku_Hankaku: case FcitxKey_Zenkaku: case FcitxKey_Hankaku: return KAKIUME_KEY_ZENHAN;
    case FcitxKey_Shift_L: return KAKIUME_KEY_LSHIFT;
    case FcitxKey_Shift_R: return KAKIUME_KEY_RSHIFT;
    case FcitxKey_Control_L: return KAKIUME_KEY_LCTRL;
    case FcitxKey_Control_R: return KAKIUME_KEY_RCTRL;
    case FcitxKey_Alt_L: case FcitxKey_Meta_L: return KAKIUME_KEY_LALT;
    case FcitxKey_Alt_R: case FcitxKey_Meta_R: return KAKIUME_KEY_RALT;
    case FcitxKey_Super_L: return KAKIUME_KEY_LWIN;
    case FcitxKey_Super_R: return KAKIUME_KEY_RWIN;
    case FcitxKey_KP_Add: return '+';
    case FcitxKey_KP_Subtract: return '-';
    case FcitxKey_KP_Multiply: return '*';
    case FcitxKey_KP_Divide: return '/';
    case FcitxKey_KP_Decimal: return '.';
    case FcitxKey_KP_Equal: return '=';
    case FcitxKey_yen: return KAKIUME_KEY_YEN; // The yen key of JIS keyboards; the ro key types a backslash.
    default: break;
    }
    // Remaining printable symbols: the layout-resolved character itself.
    uint32_t ch = fcitx::Key::keySymToUnicode(sym);
    if (ch >= '!' && ch != 0x7f && ch < KAKIUME_KEY_INTL_BACKSLASH) return ch == 0xa5 || ch == 0xffe5 ? KAKIUME_KEY_YEN : ch;
    return 0;
}

// The key without Shift (`3` for the key that types `#`), from the keycode and what Shift made of
// it, for the US and the JIS keyboards; 0 when it is not known (the core then uses the typed key).
// Digits and , . / are the same keys on both; the other symbol keys differ, and the symbol Shift
// gives tells which keyboard it is.
static inline uint32_t kakiume_base_code(const fcitx::Key& key, uint32_t code) {
    if (!key.states().test(fcitx::KeyState::Shift)) return code;
    if (code >= 'A' && code <= 'Z') return code;
    const int keycode = key.code();
    if (keycode >= 10 && keycode <= 18) return '1' + (keycode - 10);
    if (keycode == 19) return '0';
    const fcitx::KeySym sym = key.sym();
    switch (keycode) {
    case 20: return '-';
    case 21: return sym == FcitxKey_asciitilde ? '^' : sym == FcitxKey_plus ? '=' : 0;
    case 34: return sym == FcitxKey_grave ? '@' : sym == FcitxKey_braceleft ? '[' : 0;
    case 35: return sym == FcitxKey_braceleft ? '[' : sym == FcitxKey_braceright ? ']' : 0;
    case 47: return ';';
    case 48: return sym == FcitxKey_asterisk ? ':' : sym == FcitxKey_quotedbl ? '\'' : 0;
    case 49: return '`';
    case 51: return sym == FcitxKey_braceright ? ']' : sym == FcitxKey_bar ? '\\' : 0;
    case 59: return ',';
    case 60: return '.';
    case 61: return '/';
    case 97: return '\\'; // The ro key of JIS keyboards.
    case 132: return KAKIUME_KEY_YEN;
    default: return 0;
    }
}

// Fills event; returns false when the key cannot be represented.
static inline bool kakiume_event_for_key(const fcitx::Key& key, bool release, KakiumePhysicalKeyEvent* event) {
    uint32_t code = kakiume_key_code(key.sym());
    if (!code) return false;
    // The common Japanese layout (106 keys) gives a backslash on the yen key: it is still the yen
    // key, told from the ro key by its keycode.
    if (code == '\\' && key.code() == 132) code = KAKIUME_KEY_YEN;
    uint32_t mods = 0;
    if (key.states().test(fcitx::KeyState::Shift)) mods |= KAKIUME_MOD_SHIFT;
    if (key.states().test(fcitx::KeyState::Ctrl)) mods |= KAKIUME_MOD_CTRL;
    if (key.states().test(fcitx::KeyState::Alt)) mods |= KAKIUME_MOD_ALT;
    if (key.states().test(fcitx::KeyState::Super)) mods |= KAKIUME_MOD_WIN;
    // X reports modifiers from before the event. Match the Windows adapter, whose
    // state includes a modifier while pressed and excludes it once released.
    if (uint32_t own = kakiume_modifier_bit(key.sym())) mods = release ? (mods & ~own) : (mods | own);
    *event = {static_cast<uint32_t>(release ? KAKIUME_KEY_UP : KAKIUME_KEY_DOWN), code, mods,
              kakiume_physical_token(key), kakiume_base_code(key, code)};
    return true;
}

static inline fcitx::KeyStates kakiume_key_states(uint32_t mods) {
    fcitx::KeyStates states;
    if (mods & KAKIUME_MOD_SHIFT) states |= fcitx::KeyState::Shift;
    if (mods & KAKIUME_MOD_CTRL) states |= fcitx::KeyState::Ctrl;
    if (mods & KAKIUME_MOD_ALT) states |= fcitx::KeyState::Alt;
    if (mods & KAKIUME_MOD_WIN) states |= fcitx::KeyState::Super;
    return states;
}

// Keys the core makes up itself (chord layouts' Enter/Tab) carry no physical token.
// Returns an invalid key when the code has no standard evdev/X key. Keycodes are the
// usual xkb ones so that frontends that need a keycode can forward the key.
static inline fcitx::Key kakiume_virtual_key(uint32_t code, uint32_t mods) {
    fcitx::KeySym sym = FcitxKey_None;
    int keycode = 0;
    if (code == ' ') { sym = FcitxKey_space; keycode = 65; }
    else if (code >= 'A' && code <= 'Z') sym = static_cast<fcitx::KeySym>(code - 'A' + 'a');
    else if (code >= '0' && code <= '9') sym = static_cast<fcitx::KeySym>(code);
    else switch (code) {
    case KAKIUME_KEY_ENTER: sym = FcitxKey_Return; keycode = 36; break;
    case KAKIUME_KEY_BACKSPACE: sym = FcitxKey_BackSpace; keycode = 22; break;
    case KAKIUME_KEY_ESCAPE: sym = FcitxKey_Escape; keycode = 9; break;
    case KAKIUME_KEY_TAB: sym = FcitxKey_Tab; keycode = 23; break;
    case KAKIUME_KEY_DELETE: sym = FcitxKey_Delete; keycode = 119; break;
    case KAKIUME_KEY_UP_ARROW: sym = FcitxKey_Up; keycode = 111; break;
    case KAKIUME_KEY_DOWN_ARROW: sym = FcitxKey_Down; keycode = 116; break;
    case KAKIUME_KEY_LEFT_ARROW: sym = FcitxKey_Left; keycode = 113; break;
    case KAKIUME_KEY_RIGHT_ARROW: sym = FcitxKey_Right; keycode = 114; break;
    case KAKIUME_KEY_HOME: sym = FcitxKey_Home; keycode = 110; break;
    case KAKIUME_KEY_END: sym = FcitxKey_End; keycode = 115; break;
    case KAKIUME_KEY_PAGEUP: sym = FcitxKey_Page_Up; keycode = 112; break;
    case KAKIUME_KEY_PAGEDOWN: sym = FcitxKey_Page_Down; keycode = 117; break;
    case KAKIUME_KEY_INSERT: sym = FcitxKey_Insert; keycode = 118; break;
    case KAKIUME_KEY_ZENHAN: sym = FcitxKey_Zenkaku_Hankaku; keycode = 49; break;
    default:
        if (code >= KAKIUME_KEY_F1 && code < KAKIUME_KEY_F1 + 24)
            sym = static_cast<fcitx::KeySym>(FcitxKey_F1 + (code - KAKIUME_KEY_F1));
        break;
    }
    if (sym == FcitxKey_None) return fcitx::Key();
    return fcitx::Key(sym, kakiume_key_states(mods), keycode);
}
