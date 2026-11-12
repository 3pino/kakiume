#pragma once
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include "kakiume.h"

// Tag only our own injections; never ignore other applications' synthetic input.
static constexpr ULONG_PTR kKakiumeReplayTag = static_cast<ULONG_PTR>(0x4b554d45u);
static inline uint32_t kakiume_physical_key(WPARAM vk, LPARAM flags) {
    UINT scan = (static_cast<UINT_PTR>(flags) >> 16) & 0xff;
    bool extended = (static_cast<UINT_PTR>(flags) & (1u << 24)) != 0;
    UINT native = static_cast<UINT>(vk);
    if (vk == VK_SHIFT) {
        native = MapVirtualKeyW(scan, MAPVK_VSC_TO_VK_EX);
        if (native != VK_LSHIFT && native != VK_RSHIFT) native = VK_LSHIFT;
    } else if (vk == VK_CONTROL) native = extended ? VK_RCONTROL : VK_LCONTROL;
    else if (vk == VK_MENU) native = extended ? VK_RMENU : VK_LMENU;
    return native | (scan << 8) | (extended ? 1u << 24 : 0);
}
static inline bool event_for_key(WPARAM vk, bool up, KakiumePhysicalKeyEvent* event, LPARAM flags = 0) {
    uint32_t mods = 0;
    if (GetKeyState(VK_SHIFT) < 0) mods |= KAKIUME_MOD_SHIFT;
    if (GetKeyState(VK_CONTROL) < 0) mods |= KAKIUME_MOD_CTRL;
    if (GetKeyState(VK_MENU) < 0) mods |= KAKIUME_MOD_ALT;
    if (GetKeyState(VK_LWIN) < 0 || GetKeyState(VK_RWIN) < 0) mods |= KAKIUME_MOD_WIN;
    uint32_t physical = kakiume_physical_key(vk, flags);
    UINT native = physical & 0xff;
    uint32_t key = 0;
    bool layout_only = false;
    if (vk == VK_SPACE || (vk >= 'A' && vk <= 'Z') || (vk >= '0' && vk <= '9')) key = static_cast<uint32_t>(vk);
    else if (vk >= VK_F1 && vk <= VK_F24) key = KAKIUME_KEY_F1 + static_cast<uint32_t>(vk - VK_F1);
    else switch (native) {
        case VK_RETURN: key = KAKIUME_KEY_ENTER; break;
        case VK_BACK: key = KAKIUME_KEY_BACKSPACE; break;
        case VK_ESCAPE: key = KAKIUME_KEY_ESCAPE; break;
        case VK_UP: key = KAKIUME_KEY_UP_ARROW; break;
        case VK_DOWN: key = KAKIUME_KEY_DOWN_ARROW; break;
        case VK_LEFT: key = KAKIUME_KEY_LEFT_ARROW; break;
        case VK_RIGHT: key = KAKIUME_KEY_RIGHT_ARROW; break;
        case VK_NONCONVERT: key = KAKIUME_KEY_MUHENKAN; break;
        case VK_CONVERT: key = KAKIUME_KEY_HENKAN; break;
        case VK_TAB: key = KAKIUME_KEY_TAB; break;
        case VK_DELETE: key = KAKIUME_KEY_DELETE; break;
        case VK_HOME: key = KAKIUME_KEY_HOME; break;
        case VK_END: key = KAKIUME_KEY_END; break;
        case VK_PRIOR: key = KAKIUME_KEY_PAGEUP; break;
        case VK_NEXT: key = KAKIUME_KEY_PAGEDOWN; break;
        case VK_INSERT: key = KAKIUME_KEY_INSERT; break;
        case VK_LSHIFT: key = KAKIUME_KEY_LSHIFT; break;
        case VK_RSHIFT: key = KAKIUME_KEY_RSHIFT; break;
        case VK_LCONTROL: key = KAKIUME_KEY_LCTRL; break;
        case VK_RCONTROL: key = KAKIUME_KEY_RCTRL; break;
        case VK_LMENU: key = KAKIUME_KEY_LALT; break;
        case VK_RMENU: key = KAKIUME_KEY_RALT; break;
        case VK_LWIN: key = KAKIUME_KEY_LWIN; break;
        case VK_RWIN: key = KAKIUME_KEY_RWIN; break;
        case VK_OEM_MINUS: key = '-'; break;
        case VK_OEM_PLUS: key = '='; break;
        case VK_OEM_COMMA: key = ','; break;
        case VK_OEM_PERIOD: key = '.'; break;
        case VK_OEM_1: key = ';'; break;
        case VK_OEM_2: key = '/'; break;
        case VK_OEM_3: key = '`'; break;
        case VK_OEM_4: key = '['; break;
        case VK_OEM_5: key = '\\'; break;
        case VK_OEM_6: key = ']'; break;
        case VK_OEM_7: key = '\''; break;
        case VK_OEM_102: key = KAKIUME_KEY_INTL_BACKSLASH; break;
        default: layout_only = true; break;
    }
    if (layout_only || (vk >= '0' && vk <= '9') || (vk >= VK_OEM_1 && vk <= VK_OEM_8)
        || vk == VK_OEM_102 || vk == VK_OEM_PLUS || vk == VK_OEM_MINUS || vk == VK_OEM_COMMA || vk == VK_OEM_PERIOD) {
        BYTE state[256]{};
        if (GetKeyboardState(state)) {
            state[vk] |= 0x80;
            HKL layout = GetKeyboardLayout(0);
            wchar_t text[8]{};
            int count = ToUnicodeEx(static_cast<UINT>(vk), MapVirtualKeyExW(static_cast<UINT>(vk), MAPVK_VK_TO_VSC, layout),
                state, text, 8, 4, layout);
            if (count == 1 && text[0] >= L'!' && text[0] != 0x7f &&
                !(vk >= '0' && vk <= '9' && text[0] >= L'0' && text[0] <= L'9'))
                key = (text[0] == L'\u00A5' || text[0] == L'\uFFE5') ? static_cast<uint32_t>('\\') : static_cast<uint32_t>(text[0]);
        }
    }
    *event = {static_cast<uint32_t>(up ? KAKIUME_KEY_UP : KAKIUME_KEY_DOWN), key, mods, physical};
    return !(layout_only && !key);
}
// IMM-based hosts (Everything, WezTerm, ...) receive some key presses while a
// composition exists as VK_PROCESSKEY. The scan code still identifies the key.
static inline WPARAM kakiume_resolve_process_key(WPARAM vk, LPARAM flags) {
    if (vk != VK_PROCESSKEY) return vk;
    UINT scan = (static_cast<UINT_PTR>(flags) >> 16) & 0xff;
    if (static_cast<UINT_PTR>(flags) & (1u << 24)) scan |= 0xe000;
    UINT real = scan ? MapVirtualKeyW(scan, MAPVK_VSC_TO_VK_EX) : 0;
    return real ? real : vk;
}
// A VK_PROCESSKEY press while kakiume has no composition: the host's IMM layer
// already completed the composition (e.g. Enter commits the shown text). The key
// was consumed as IME input, so it must not reach the application as a new key.
static inline bool kakiume_host_consumed_press(WPARAM raw_vk, bool up, bool composing) {
    return raw_vk == VK_PROCESSKEY && !up && !composing;
}
// Keys the core makes up itself (chord layouts' Enter/Tab) carry no physical token.
static inline bool kakiume_virtual_key(uint32_t code, WORD* vk, bool* extended) {
    *extended = false;
    if (code == ' ') { *vk = VK_SPACE; return true; }
    if ((code >= 'A' && code <= 'Z') || (code >= '0' && code <= '9')) { *vk = static_cast<WORD>(code); return true; }
    if (code >= KAKIUME_KEY_F1 && code < KAKIUME_KEY_F1 + 24) { *vk = static_cast<WORD>(VK_F1 + (code - KAKIUME_KEY_F1)); return true; }
    switch (code) {
    case KAKIUME_KEY_ENTER: *vk = VK_RETURN; return true;
    case KAKIUME_KEY_BACKSPACE: *vk = VK_BACK; return true;
    case KAKIUME_KEY_ESCAPE: *vk = VK_ESCAPE; return true;
    case KAKIUME_KEY_TAB: *vk = VK_TAB; return true;
    case KAKIUME_KEY_MUHENKAN: *vk = VK_NONCONVERT; return true;
    case KAKIUME_KEY_HENKAN: *vk = VK_CONVERT; return true;
    case KAKIUME_KEY_UP_ARROW: *vk = VK_UP; *extended = true; return true;
    case KAKIUME_KEY_DOWN_ARROW: *vk = VK_DOWN; *extended = true; return true;
    case KAKIUME_KEY_LEFT_ARROW: *vk = VK_LEFT; *extended = true; return true;
    case KAKIUME_KEY_RIGHT_ARROW: *vk = VK_RIGHT; *extended = true; return true;
    case KAKIUME_KEY_DELETE: *vk = VK_DELETE; *extended = true; return true;
    case KAKIUME_KEY_HOME: *vk = VK_HOME; *extended = true; return true;
    case KAKIUME_KEY_END: *vk = VK_END; *extended = true; return true;
    case KAKIUME_KEY_PAGEUP: *vk = VK_PRIOR; *extended = true; return true;
    case KAKIUME_KEY_PAGEDOWN: *vk = VK_NEXT; *extended = true; return true;
    case KAKIUME_KEY_INSERT: *vk = VK_INSERT; *extended = true; return true;
    default: return false;
    }
}
static inline INPUT kakiume_replay_input(const KakiumeForwardEvent& event) {
    INPUT input{};
    input.type = INPUT_KEYBOARD;
    if (event.physical == 0) {
        WORD vk = 0;
        bool extended = false;
        if (kakiume_virtual_key(event.codepoint, &vk, &extended)) {
            input.ki.wVk = vk;
            input.ki.wScan = static_cast<WORD>(MapVirtualKeyW(vk, MAPVK_VK_TO_VSC));
            input.ki.dwFlags = (event.kind == KAKIUME_KEY_UP ? KEYEVENTF_KEYUP : 0) | (extended ? KEYEVENTF_EXTENDEDKEY : 0);
            input.ki.dwExtraInfo = kKakiumeReplayTag;
            return input;
        }
    }
    input.ki.wVk = static_cast<WORD>(event.physical & 0xff);
    input.ki.wScan = static_cast<WORD>((event.physical >> 8) & 0xff);
    input.ki.dwFlags = event.kind == KAKIUME_KEY_UP ? KEYEVENTF_KEYUP : 0;
    if (event.physical & (1u << 24)) input.ki.dwFlags |= KEYEVENTF_EXTENDEDKEY;
    input.ki.dwExtraInfo = kKakiumeReplayTag;
    return input;
}

// Only an actual retrieval (PM_REMOVE) is one keyboard input. Peeks and TSF
// test callbacks may repeat and never execute logical input.
static inline bool kakiume_actual_key_message(int code, WPARAM removed, const MSG& message) {
    return code >= 0 && removed == PM_REMOVE && (message.message == WM_KEYDOWN || message.message == WM_KEYUP ||
        message.message == WM_SYSKEYDOWN || message.message == WM_SYSKEYUP);
}
// The queue's extra information is assigned when the system accepts a hardware
// message, after WH_KEYBOARD and before WH_GETMESSAGE. During WH_GETMESSAGE it
// belongs to exactly this message; it is never inferred from timing or order.
static inline bool kakiume_is_own_replay(ULONG_PTR extra) { return extra == kKakiumeReplayTag; }

static inline DWORD kakiume_focused_keyboard_thread(DWORD* process) {
    DWORD thread = GetWindowThreadProcessId(GetForegroundWindow(), process);
    GUITHREADINFO gui{}; gui.cbSize = sizeof(gui);
    if (thread && GetGUIThreadInfo(thread, &gui) && gui.hwndFocus)
        return GetWindowThreadProcessId(gui.hwndFocus, process);
    return thread;
}
