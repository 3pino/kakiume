// No SendInput: validate mapping, replay metadata and message classification
// without sending keys to the user's foreground window or changing keyboard state.
#include "../adapters/windows/key_events.h"
#include <cassert>
#include <cstdio>
#include <initializer_list>
static LRESULT CALLBACK pass_hook(int code, WPARAM removed, LPARAM data) {
    return CallNextHookEx(nullptr, code, removed, data);
}
int main() {
    KakiumePhysicalKeyEvent e{};
    assert(event_for_key(VK_F1,false,&e) && e.codepoint==KAKIUME_KEY_F1);
    assert(event_for_key(VK_F24,false,&e) && e.codepoint==KAKIUME_KEY_F1+23);
    assert(event_for_key(VK_CONTROL,false,&e,0x001d0000) && e.codepoint==KAKIUME_KEY_LCTRL);
    auto left=e.physical;
    assert(event_for_key(VK_CONTROL,false,&e,0x011d0000) && e.codepoint==KAKIUME_KEY_RCTRL);
    assert(e.physical!=left);
    e.kind=KAKIUME_KEY_UP;
    INPUT i=kakiume_replay_input(e);
    assert(i.type==INPUT_KEYBOARD && i.ki.wVk==VK_RCONTROL && i.ki.wScan==0x1d);
    assert(i.ki.dwFlags & KEYEVENTF_KEYUP);
    assert(i.ki.dwFlags & KEYEVENTF_EXTENDEDKEY);
    assert(i.ki.time==0); // System timestamps; identity is the tag only.
    assert(kakiume_is_own_replay(i.ki.dwExtraInfo));
    assert(!kakiume_is_own_replay(0) && !kakiume_is_own_replay(kKakiumeReplayTag+1));
    KakiumeForwardEvent tab{KAKIUME_KEY_DOWN,KAKIUME_KEY_TAB,0,0}; // Virtual key: no physical token.
    i=kakiume_replay_input(tab);
    assert(i.ki.wVk==VK_TAB && !(i.ki.dwFlags & KEYEVENTF_KEYUP) && kakiume_is_own_replay(i.ki.dwExtraInfo));
    tab.codepoint=KAKIUME_KEY_LEFT_ARROW; tab.kind=KAKIUME_KEY_UP;
    i=kakiume_replay_input(tab);
    assert(i.ki.wVk==VK_LEFT && (i.ki.dwFlags & KEYEVENTF_KEYUP) && (i.ki.dwFlags & KEYEVENTF_EXTENDEDKEY));
    assert(event_for_key(VK_SHIFT,false,&e,0x002a0000) && e.codepoint==KAKIUME_KEY_LSHIFT);
    assert(event_for_key(VK_SHIFT,false,&e,0x00360000) && e.codepoint==KAKIUME_KEY_RSHIFT);
    auto physical=e.physical;
    assert(event_for_key(VK_SHIFT,true,&e,static_cast<LPARAM>(0xc0360000u)) && e.physical==physical);
    assert(event_for_key(VK_BACK,false,&e,0x000e0001) && e.codepoint==KAKIUME_KEY_BACKSPACE);
    assert(kakiume_resolve_process_key(VK_PROCESSKEY,0x000e0001)==VK_BACK); // Backspace
    assert(kakiume_resolve_process_key(VK_PROCESSKEY,0x001c0001)==VK_RETURN);
    assert(kakiume_resolve_process_key(VK_PROCESSKEY,0x011c0001)==VK_RETURN); // keypad Enter
    assert(kakiume_resolve_process_key(VK_PROCESSKEY,0)==VK_PROCESSKEY);
    assert(kakiume_resolve_process_key(VK_BACK,0x000e0001)==VK_BACK);
    assert(event_for_key(kakiume_resolve_process_key(VK_PROCESSKEY,0x000e0001),false,&e,0x000e0001) && e.codepoint==KAKIUME_KEY_BACKSPACE);
    assert(e.physical==kakiume_physical_key(VK_BACK,0x000e0001)); // Matches the later key-up.
    assert(kakiume_host_consumed_press(VK_PROCESSKEY,false,false));
    assert(!kakiume_host_consumed_press(VK_PROCESSKEY,false,true));  // Composing: kakiume handles it.
    assert(!kakiume_host_consumed_press(VK_PROCESSKEY,true,false));  // Releases are never host-consumed.
    assert(!kakiume_host_consumed_press(VK_RETURN,false,false));     // Ordinary keys are unaffected.
    {   // A held key's replayed press would be an auto-repeat: it is released first, in front of the batch.
        KakiumeForwardEvent ctrl{KAKIUME_KEY_DOWN,KAKIUME_KEY_LCTRL,0,VK_LCONTROL|(0x1du<<8)};
        KakiumeForwardEvent n_down{KAKIUME_KEY_DOWN,'N',0,'N'|(0x31u<<8)};
        KakiumeForwardEvent n_up=n_down; n_up.kind=KAKIUME_KEY_UP;
        std::vector<INPUT> replay{kakiume_replay_input(ctrl),kakiume_replay_input(n_down),kakiume_replay_input(n_up)};
        auto fresh=kakiume_fresh_press(replay,'N',true);
        assert(fresh.size()==4);
        assert(fresh[0].ki.wVk=='N' && (fresh[0].ki.dwFlags & KEYEVENTF_KEYUP) && kakiume_is_own_replay(fresh[0].ki.dwExtraInfo));
        assert(fresh[1].ki.wVk==VK_LCONTROL && !(fresh[1].ki.dwFlags & KEYEVENTF_KEYUP));
        assert(fresh[2].ki.wVk=='N' && !(fresh[2].ki.dwFlags & KEYEVENTF_KEYUP));
        assert(fresh[3].ki.wVk=='N' && (fresh[3].ki.dwFlags & KEYEVENTF_KEYUP));
        assert(kakiume_fresh_press(replay,'N',false).size()==3);           // Not held: already a new press.
        assert(kakiume_fresh_press(replay,VK_LCONTROL,true).size()==3);    // Modifiers are never released first.
        assert(kakiume_fresh_press(replay,'M',true).size()==3);            // The pressed key is not in the batch.
        assert(kakiume_fresh_press(replay,0,true).size()==3);
    }
    MSG message{}; message.message=WM_KEYDOWN;
    assert(!kakiume_actual_key_message(HC_ACTION,PM_NOREMOVE,message)); // Peeks never execute input.
    assert(!kakiume_actual_key_message(-1,PM_REMOVE,message));
    assert(kakiume_actual_key_message(HC_ACTION,PM_REMOVE,message));
    for (UINT kind : {WM_KEYUP,WM_SYSKEYDOWN,WM_SYSKEYUP}) {
        message.message=kind;
        assert(kakiume_actual_key_message(HC_ACTION,PM_REMOVE,message));
    }
    for (UINT kind : {WM_CHAR,WM_SYSCHAR,WM_NULL,WM_TIMER}) {
        message.message=kind;
        assert(!kakiume_actual_key_message(HC_ACTION,PM_REMOVE,message));
    }
    DWORD process=0;
    kakiume_focused_keyboard_thread(&process); // Read-only query; may be any process.
    assert(kakiume_diag_control_vk(VK_RETURN));
    assert(kakiume_diag_control_vk(VK_SPACE));
    assert(kakiume_diag_control_vk(VK_LSHIFT));
    assert(kakiume_diag_control_vk(VK_PROCESSKEY));
    assert(kakiume_diag_control_vk(0xF3));
    assert(!kakiume_diag_control_vk('A'));
    assert(!kakiume_diag_control_vk('0'));
    assert(kakiume_diag_control_code(' '));
    assert(kakiume_diag_control_code(KAKIUME_KEY_ENTER));
    assert(!kakiume_diag_control_code('A'));
    HHOOK hook=SetWindowsHookExW(WH_GETMESSAGE,pass_hook,GetModuleHandleW(nullptr),GetCurrentThreadId());
    assert(hook && UnhookWindowsHookEx(hook));
    std::puts("PASS: native key identity, tagged replay, PM_REMOVE-only classification and thread hook lifecycle (no injected keys)");
}
