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
    case FcitxKey_Up: return KAKIUME_KEY_UP_ARROW;
    case FcitxKey_Down: return KAKIUME_KEY_DOWN_ARROW;
    case FcitxKey_Left: return KAKIUME_KEY_LEFT_ARROW;
    case FcitxKey_Right: return KAKIUME_KEY_RIGHT_ARROW;
    case FcitxKey_Muhenkan: return KAKIUME_KEY_MUHENKAN;
    case FcitxKey_Henkan: return KAKIUME_KEY_HENKAN;
    case FcitxKey_Tab: case FcitxKey_ISO_Left_Tab: return KAKIUME_KEY_TAB;
    case FcitxKey_Delete: return KAKIUME_KEY_DELETE;
    case FcitxKey_Home: return KAKIUME_KEY_HOME;
    case FcitxKey_End: return KAKIUME_KEY_END;
    case FcitxKey_Page_Up: return KAKIUME_KEY_PAGEUP;
    case FcitxKey_Page_Down: return KAKIUME_KEY_PAGEDOWN;
    case FcitxKey_Insert: return KAKIUME_KEY_INSERT;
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
    case FcitxKey_yen: return '\\'; // Yen sign on JIS layouts is the backslash key.
    default: break;
    }
    // Remaining printable symbols: the layout-resolved character itself.
    uint32_t ch = fcitx::Key::keySymToUnicode(sym);
    if (ch >= '!' && ch != 0x7f && ch < KAKIUME_KEY_INTL_BACKSLASH) return ch == 0xa5 || ch == 0xffe5 ? '\\' : ch;
    return 0;
}

// Fills event; returns false when the key cannot be represented.
static inline bool kakiume_event_for_key(const fcitx::Key& key, bool release, KakiumePhysicalKeyEvent* event) {
    uint32_t code = kakiume_key_code(key.sym());
    if (!code) return false;
    uint32_t mods = 0;
    if (key.states().test(fcitx::KeyState::Shift)) mods |= KAKIUME_MOD_SHIFT;
    if (key.states().test(fcitx::KeyState::Ctrl)) mods |= KAKIUME_MOD_CTRL;
    if (key.states().test(fcitx::KeyState::Alt)) mods |= KAKIUME_MOD_ALT;
    if (key.states().test(fcitx::KeyState::Super)) mods |= KAKIUME_MOD_WIN;
    // X reports modifiers from before the event. Match the Windows adapter, whose
    // state includes a modifier while pressed and excludes it once released.
    if (uint32_t own = kakiume_modifier_bit(key.sym())) mods = release ? (mods & ~own) : (mods | own);
    *event = {static_cast<uint32_t>(release ? KAKIUME_KEY_UP : KAKIUME_KEY_DOWN), code, mods,
              kakiume_physical_token(key)};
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
