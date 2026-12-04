// The taskbar input mode button without TSF: icons, sink updates, clicks.
#include "../adapters/windows/language_bar.h"
#include <shellapi.h>
#include <cassert>
#include <cstdio>
#include <vector>

static std::vector<DWORD> icon_pixels(HICON icon, int size) {
    ICONINFO parts{};
    assert(GetIconInfo(icon, &parts));
    BITMAPINFO info{};
    info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    info.bmiHeader.biWidth = size;
    info.bmiHeader.biHeight = -size;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    std::vector<DWORD> pixels(size * size);
    HDC dc = CreateCompatibleDC(nullptr);
    assert(GetDIBits(dc, parts.hbmColor, 0, size, pixels.data(), &info, DIB_RGB_COLORS) == size);
    DeleteDC(dc);
    DeleteObject(parts.hbmColor);
    DeleteObject(parts.hbmMask);
    return pixels;
}

struct Sink final : ITfLangBarItemSink {
    LONG refs = 1;
    int updates = 0;
    STDMETHODIMP QueryInterface(REFIID id, void** object) override {
        if (id != IID_IUnknown && id != IID_ITfLangBarItemSink) { *object = nullptr; return E_NOINTERFACE; }
        *object = this; AddRef(); return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return ++refs; }
    STDMETHODIMP_(ULONG) Release() override { return --refs; }
    STDMETHODIMP OnUpdate(DWORD flags) override { assert(flags & TF_LBI_ICON); ++updates; return S_OK; }
};

static bool g_menu_seen = false;
static int g_menu_ticks = 0;
static void CALLBACK close_menu(HWND, UINT, UINT_PTR, DWORD) {
    // Runs inside the menu's modal loop.
    HWND menu = FindWindowW(L"#32768", nullptr);
    if (menu && IsWindowVisible(menu)) g_menu_seen = true;
    if (g_menu_seen || ++g_menu_ticks > 100) EndMenu();
}

int main() {
    // A console test process has no focused or active window, like a host
    // whose taskbar icon was clicked: the menu must still appear.
    UINT_PTR timer = SetTimer(nullptr, 0, 20, close_menu);
    DWORD error = 0;
    assert(timer && kakiume_mode_menu(true, 1, POINT{200, 200}, GetModuleHandleW(nullptr), &error) == 0);
    KillTimer(nullptr, timer);
    assert(g_menu_seen && error == 0);

    for (int size : {16, 20, 24, 32}) {
        for (bool light : {false, true}) {
            HICON on = kakiume_mode_icon(true, size, light);
            HICON off = kakiume_mode_icon(false, size, light);
            assert(on && off);
            auto a = icon_pixels(on, size), b = icon_pixels(off, size);
            size_t opaque = 0;
            for (DWORD p : a) {
                if (p >> 24) {
                    ++opaque;
                    assert((p & 0xffffff) == (light ? 0x202020u : 0xffffffu)); // One solid color.
                }
            }
            assert(opaque > 0 && opaque < a.size() / 2 && a != b); // A glyph on a transparent ground.
            DestroyIcon(on);
            DestroyIcon(off);
        }
    }
    assert(!kakiume_mode_icon(true, 0, false));

    // The logos come from the resources (this test links kakiume.res like the DLL does): all four
    // are different, in every size, and the module-less call still falls back to the text glyph.
    HMODULE self = GetModuleHandleW(nullptr);
    for (int size : {16, 20, 24, 32, 48}) {
        std::vector<std::vector<DWORD>> logos;
        for (bool enabled : {false, true}) {
            for (bool light : {false, true}) {
                HICON logo = kakiume_mode_logo(self, enabled, size, light);
                assert(logo);
                logos.push_back(icon_pixels(logo, size));
                DestroyIcon(logo);
                // Not blank. (How the alpha reads back depends on the session's display, so it is not checked.)
                size_t drawn = 0;
                for (DWORD p : logos.back()) drawn += p != 0;
                assert(drawn > 0);
            }
        }
        for (size_t i = 0; i < logos.size(); ++i)
            for (size_t j = i + 1; j < logos.size(); ++j) assert(logos[i] != logos[j]);
        HICON through = kakiume_mode_icon(true, size, false, self);
        assert(through && icon_pixels(through, size) == logos[2]);
        DestroyIcon(through);
    }
    assert(!kakiume_mode_logo(nullptr, true, 16, false));
    // The profile icon is the DLL's first icon.
    HICON profile = static_cast<HICON>(LoadImageW(self, MAKEINTRESOURCEW(1), IMAGE_ICON, 32, 32, LR_DEFAULTCOLOR));
    assert(profile);
    DestroyIcon(profile);

    std::vector<UINT> commands;
    auto* button = new KakiumeModeButton(CLSID{}, [&](UINT command, POINT) { commands.push_back(command); });
    ITfSource* source = nullptr;
    assert(SUCCEEDED(button->QueryInterface(IID_ITfSource, reinterpret_cast<void**>(&source))));
    ITfLangBarItemButton* item = nullptr;
    assert(SUCCEEDED(source->QueryInterface(IID_ITfLangBarItemButton, reinterpret_cast<void**>(&item))));
    TF_LANGBARITEMINFO info{};
    assert(SUCCEEDED(item->GetInfo(&info)));
    assert(info.guidItem == kKakiumeLangBarInputMode && (info.dwStyle & TF_LBI_STYLE_SHOWNINTRAY));
    Sink sink;
    DWORD cookie = 0;
    assert(SUCCEEDED(source->AdviseSink(IID_ITfLangBarItemSink, &sink, &cookie)));
    assert(source->AdviseSink(IID_ITfLangBarItemSink, &sink, &cookie) == CONNECT_E_ADVISELIMIT);
    button->set_enabled(true); // Unchanged: no redraw.
    assert(sink.updates == 0);
    button->set_enabled(false);
    assert(sink.updates == 1);
    BSTR text = nullptr;
    assert(SUCCEEDED(item->GetText(&text)) && text[0] == L'\u82f1'); // 英数
    SysFreeString(text);
    HICON icon = nullptr;
    assert(SUCCEEDED(item->GetIcon(&icon)) && icon);
    DestroyIcon(icon);
    // A left click toggles to the other mode.
    assert(SUCCEEDED(item->OnClick(TF_LBI_CLK_LEFT, POINT{}, nullptr)));
    button->set_enabled(true);
    assert(SUCCEEDED(item->OnClick(TF_LBI_CLK_LEFT, POINT{}, nullptr)));
    // A right click asks the service for the menu (it owns the menu window).
    assert(SUCCEEDED(item->OnClick(TF_LBI_CLK_RIGHT, POINT{10, 10}, nullptr)));
    assert((commands == std::vector<UINT>{kKakiumeMenuHiragana, kKakiumeMenuDirect, kKakiumeMenuOpen}));
    button->detach(); // After deactivation clicks do nothing.
    assert(SUCCEEDED(item->OnClick(TF_LBI_CLK_LEFT, POINT{}, nullptr)) && commands.size() == 3);
    assert(SUCCEEDED(source->UnadviseSink(cookie)) && sink.refs == 1);
    item->Release();
    source->Release();
    assert(button->Release() == 0);
    std::puts("PASS: kana/A icons for both taskbar themes, menu without a host window, single-sink updates, click toggling and detach");
    // Arguments of the registration window survive the command line, quotes and backslashes included.
    auto parse = [](const std::wstring& command) {
        int count = 0;
        LPWSTR* items = CommandLineToArgvW((L"tool.exe" + command).c_str(), &count);
        assert(items);
        std::vector<std::wstring> result(items + 1, items + count);
        LocalFree(items);
        return result;
    };
    for (const wchar_t* text : {L"", L"\u3057\u3093\u305e\u3046", L"a b", L"say \"hi\"", L"dir\\", L"dir\\\"x", L"\\\\server\\share\\", L"--surface"}) {
        std::wstring command = L" --reading";
        kakiume_append_argument(command, text);
        command += L" --surface";
        kakiume_append_argument(command, text);
        assert((parse(command) == std::vector<std::wstring>{L"--reading", text, L"--surface", text}));
    }
    std::puts("PASS: registration window arguments keep spaces, quotes and trailing backslashes");
    return 0;
}
