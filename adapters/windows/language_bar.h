#pragma once
// Input mode indicator (あ/A) in the taskbar. TSF shows a GUID_LBI_INPUTMODE
// button of the focused thread's text service there: a left click toggles
// Japanese input, a right click opens the menu with the kakiume tool.
#include <windows.h>
#include <msctf.h>
#include <olectl.h>
#include <algorithm>
#include <functional>
#include <new>
#include <string>

// {2C77A81E-41CC-4178-A3A7-5F8A987568E6}; defined here so no import library is needed.
inline constexpr GUID kKakiumeLangBarInputMode = {0x2c77a81e, 0x41cc, 0x4178, {0xa3, 0xa7, 0x5f, 0x8a, 0x98, 0x75, 0x68, 0xe6}};

enum KakiumeMenuCommand : UINT {
    kKakiumeMenuHiragana = 1,
    kKakiumeMenuDirect = 2,
    kKakiumeMenuPauseLearning = 3, // Toggles; shared by every app through the history file.
    kKakiumeMenuHistory = 10,
    kKakiumeMenuDictionary = 11,
    kKakiumeMenuSettings = 12,
    kKakiumeMenuOpen = 100, // Right click: show the menu at the given point.
};

// Whether the taskbar uses the light theme (dark text). Missing value: dark.
inline bool kakiume_light_taskbar() {
    DWORD value = 0, size = sizeof(value);
    return RegGetValueW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
               L"SystemUsesLightTheme", RRF_RT_REG_DWORD, nullptr, &value, &size) == ERROR_SUCCESS &&
        value != 0;
}

// Icon resource ids of kakiume_tsf.dll (adapters/windows/kakiume.rc).
enum KakiumeIconId : WORD {
    kKakiumeIconHiraganaDark = 101,
    kKakiumeIconHiraganaLight = 102,
    kKakiumeIconDirectDark = 103,
    kKakiumeIconDirectLight = 104,
};

// The kakiume logo for the mode (hiragana / direct input), in the size closest to `size`.
// The caller destroys the icon. Null when the module has no such resource.
inline HICON kakiume_mode_logo(HMODULE module, bool enabled, int size, bool light) {
    if (!module || size <= 0 || size > 256) return nullptr;
    const WORD id = enabled ? (light ? kKakiumeIconHiraganaLight : kKakiumeIconHiraganaDark)
                            : (light ? kKakiumeIconDirectLight : kKakiumeIconDirectDark);
    return static_cast<HICON>(LoadImageW(module, MAKEINTRESOURCEW(id), IMAGE_ICON, size, size, LR_DEFAULTCOLOR));
}

// Draws "あ" or "A" as a small icon. GDI text has no alpha, so the glyph is
// drawn white on black and its coverage becomes the alpha of a solid color.
// Used when the DLL has no logo resource.
inline HICON kakiume_mode_text_icon(bool enabled, int size, bool light) {
    if (size <= 0 || size > 256) return nullptr;
    BITMAPINFO info{};
    info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    info.bmiHeader.biWidth = size;
    info.bmiHeader.biHeight = -size;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    HDC dc = CreateCompatibleDC(nullptr);
    void* bits = nullptr;
    HBITMAP color = dc ? CreateDIBSection(dc, &info, DIB_RGB_COLORS, &bits, nullptr, 0) : nullptr;
    HBITMAP mask = CreateBitmap(size, size, 1, 1, nullptr);
    HFONT font = CreateFontW(-size * 7 / 8, 0, 0, 0, enabled ? FW_NORMAL : FW_SEMIBOLD, FALSE, FALSE, FALSE,
        DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, DEFAULT_PITCH, L"Yu Gothic UI");
    HICON icon = nullptr;
    if (dc && color && bits && mask && font) {
        HGDIOBJ old_bitmap = SelectObject(dc, color);
        HGDIOBJ old_font = SelectObject(dc, font);
        auto* pixels = static_cast<DWORD*>(bits);
        std::fill(pixels, pixels + size * size, 0u);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, RGB(255, 255, 255));
        RECT rect{0, 0, size, size};
        DrawTextW(dc, enabled ? L"\u3042" : L"A", -1, &rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        GdiFlush();
        DWORD rgb = light ? 0x202020u : 0xffffffu;
        for (int i = 0; i < size * size; ++i) {
            DWORD p = pixels[i];
            DWORD coverage = (std::max)({p & 0xff, (p >> 8) & 0xff, (p >> 16) & 0xff});
            pixels[i] = coverage ? (coverage << 24) | rgb : 0;
        }
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        // An all-zero AND mask: the color bitmap's alpha decides transparency.
        HDC mask_dc = CreateCompatibleDC(nullptr);
        if (mask_dc) {
            HGDIOBJ old_mask = SelectObject(mask_dc, mask);
            PatBlt(mask_dc, 0, 0, size, size, BLACKNESS);
            SelectObject(mask_dc, old_mask);
            DeleteDC(mask_dc);
        }
        ICONINFO parts{};
        parts.fIcon = TRUE;
        parts.hbmMask = mask;
        parts.hbmColor = color;
        icon = CreateIconIndirect(&parts);
    }
    if (font) DeleteObject(font);
    if (mask) DeleteObject(mask);
    if (color) DeleteObject(color);
    if (dc) DeleteDC(dc);
    return icon;
}

// The logo from the module's resources; the text glyph when they are missing.
inline HICON kakiume_mode_icon(bool enabled, int size, bool light, HMODULE module = nullptr) {
    if (HICON logo = kakiume_mode_logo(module, enabled, size, light)) return logo;
    return kakiume_mode_text_icon(enabled, size, light);
}

inline constexpr wchar_t kKakiumeMenuOwnerClass[] = L"kakiumeMenuOwner";

// The menu shown on a right click; returns the chosen command or 0 (then
// *error holds GetLastError, 0 when the menu was dismissed). `paused` is the
// learning state: 0 learning, 1 paused, anything else: learning disabled.
// The click comes from the taskbar, so the host usually has no focused or
// active window to own a menu: use a hidden window of our own, owned by the
// host's top-level window so that activation returns there afterwards.
inline UINT kakiume_mode_menu(bool enabled, int paused, POINT point, HMODULE module, DWORD* error) {
    *error = 0;
    WNDCLASSW type{};
    type.lpfnWndProc = DefWindowProcW; // No callback into an unloaded DLL.
    type.hInstance = module;
    type.lpszClassName = kKakiumeMenuOwnerClass;
    if (!RegisterClassW(&type) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) { *error = GetLastError(); return 0; }
    HWND host = GetFocus();
    if (!host) host = GetActiveWindow();
    if (!host) host = GetForegroundWindow();
    DWORD process = 0;
    DWORD thread = host ? GetWindowThreadProcessId(host, &process) : 0;
    HWND root = host && thread == GetCurrentThreadId() ? GetAncestor(host, GA_ROOT) : nullptr;
    HWND owner = CreateWindowExW(WS_EX_TOOLWINDOW, kKakiumeMenuOwnerClass, L"", WS_POPUP, point.x, point.y, 0, 0,
        root, nullptr, module, nullptr);
    if (!owner) { *error = GetLastError(); UnregisterClassW(kKakiumeMenuOwnerClass, module); return 0; }
    HMENU menu = CreatePopupMenu();
    UINT chosen = 0;
    if (menu) {
        AppendMenuW(menu, MF_STRING | (enabled ? MF_CHECKED : 0), kKakiumeMenuHiragana, L"\u3072\u3089\u304c\u306a (\u3042)");
        AppendMenuW(menu, MF_STRING | (enabled ? 0 : MF_CHECKED), kKakiumeMenuDirect, L"\u82f1\u6570 (A)");
        AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
        AppendMenuW(menu, MF_STRING | (paused == 1 ? MF_CHECKED : 0) | (paused == 0 || paused == 1 ? 0 : MF_GRAYED),
            kKakiumeMenuPauseLearning, L"\u5b66\u7fd2\u3092\u4e00\u6642\u505c\u6b62"); // 学習を一時停止
        AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
        AppendMenuW(menu, MF_STRING, kKakiumeMenuHistory, L"\u5b66\u7fd2\u5c65\u6b74...");
        AppendMenuW(menu, MF_STRING, kKakiumeMenuDictionary, L"\u30e6\u30fc\u30b6\u30fc\u8f9e\u66f8...");
        AppendMenuW(menu, MF_STRING, kKakiumeMenuSettings, L"\u8a2d\u5b9a...");
        // Keep the menu inside the work area horizontally (multi-monitor taskbars).
        if (HMONITOR monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST)) {
            MONITORINFO area{};
            area.cbSize = sizeof(area);
            if (GetMonitorInfoW(monitor, &area))
                point.x = (std::min)((std::max)(point.x, area.rcWork.left), area.rcWork.right);
        }
        // Without the foreground the menu would not close on an outside click.
        SetForegroundWindow(owner);
        // TPM_NONOTIFY: no menu messages are needed (the window has no procedure).
        SetLastError(0);
        chosen = static_cast<UINT>(TrackPopupMenu(menu, TPM_NONOTIFY | TPM_RETURNCMD | TPM_LEFTALIGN |
            TPM_BOTTOMALIGN | TPM_RIGHTBUTTON, point.x, point.y, 0, owner, nullptr));
        if (!chosen) *error = GetLastError();
        else AllowSetForegroundWindow(ASFW_ANY);
        PostMessageW(owner, WM_NULL, 0, 0);
        DestroyMenu(menu);
    } else {
        *error = GetLastError();
    }
    DestroyWindow(owner);
    UnregisterClassW(kKakiumeMenuOwnerClass, module); // Fails harmlessly while another owner exists.
    return chosen;
}

// Appends one command-line argument, quoted for CommandLineToArgvW and the
// C runtime: backslashes only count in front of a quote.
inline void kakiume_append_argument(std::wstring& command, const std::wstring& argument) {
    command += L" \"";
    size_t backslashes = 0;
    for (wchar_t ch : argument) {
        if (ch == L'\\') { ++backslashes; continue; }
        if (ch == L'"') command.append(backslashes * 2 + 1, L'\\');
        else command.append(backslashes, L'\\');
        command += ch;
        backslashes = 0;
    }
    command.append(backslashes * 2, L'\\');
    command += L'"';
}

// Starts kakiume-tool.exe, from the directory of this DLL, with `arguments`
// (already quoted, each after a space).
inline bool kakiume_start_tool(HMODULE module, const std::wstring& arguments) {
    // Nothing is started while the session ends: the process would fail with a dialog that holds up the
    // sign-out. Not a failure to report: the user is leaving.
    if (GetSystemMetrics(SM_SHUTTINGDOWN)) return true;
    wchar_t path[MAX_PATH];
    DWORD n = GetModuleFileNameW(module, path, MAX_PATH);
    if (!n || n == MAX_PATH) return false;
    std::wstring tool(path, n);
    size_t slash = tool.find_last_of(L"\\/");
    if (slash == std::wstring::npos) return false;
    std::wstring tool_dir = tool.substr(0, slash + 1);
    tool = tool_dir + L"kakiume-tool.exe";
    std::wstring command = L"\"" + tool + L"\"" + arguments;
    if (HWND existing = FindWindowW(L"dev.kakiume.tool-sic", L"dev.kakiume.tool-siw")) {
        DWORD existing_pid = 0;
        GetWindowThreadProcessId(existing, &existing_pid);
        if (existing_pid) AllowSetForegroundWindow(existing_pid);
    }
    STARTUPINFOW startup{};
    startup.cb = sizeof(startup);
    PROCESS_INFORMATION process{};
    if (!CreateProcessW(tool.c_str(), command.data(), nullptr, nullptr, FALSE, CREATE_NEW_PROCESS_GROUP, nullptr,
            tool_dir.c_str(), &startup, &process))
        return false;
    AllowSetForegroundWindow(process.dwProcessId);
    CloseHandle(process.hThread);
    CloseHandle(process.hProcess);
    return true;
}

// Opens a page of the tool: "history", "dictionary" or "settings".
inline bool kakiume_launch_tool(HMODULE module, const wchar_t* page) {
    std::wstring arguments = L" --page ";
    arguments += page;
    return kakiume_start_tool(module, arguments);
}

// Opens the word registration window, with the reading and surface filled in.
inline bool kakiume_launch_registration(HMODULE module, const std::wstring& reading, const std::wstring& surface) {
    std::wstring arguments = L" --register --reading";
    kakiume_append_argument(arguments, reading);
    arguments += L" --surface";
    kakiume_append_argument(arguments, surface);
    return kakiume_start_tool(module, arguments);
}

class KakiumeModeButton final : public ITfLangBarItemButton, public ITfSource {
    static constexpr DWORD kCookie = 0x6b616b69; // 'kaki'
    LONG refs_ = 1;
    TF_LANGBARITEMINFO info_{};
    ITfLangBarItemSink* sink_ = nullptr;
    bool enabled_ = true;
    std::function<void(UINT, POINT)> command_; // Cleared when the service deactivates.
    HMODULE module_ = nullptr; // Holds the logo icons (null: the text glyphs).

    void notify() { if (sink_) sink_->OnUpdate(TF_LBI_ICON | TF_LBI_TEXT | TF_LBI_TOOLTIP); }
    const wchar_t* text() const { return enabled_ ? L"\u3072\u3089\u304c\u306a (\u3042)" : L"\u82f1\u6570 (A)"; }
public:
    KakiumeModeButton(const CLSID& service, std::function<void(UINT, POINT)> command, HMODULE module = nullptr)
        : command_(std::move(command)), module_(module) {
        info_.clsidService = service;
        info_.guidItem = kKakiumeLangBarInputMode;
        // SHOWNINTRAY makes the item visible in the taskbar indicator.
        info_.dwStyle = TF_LBI_STYLE_BTN_BUTTON | TF_LBI_STYLE_SHOWNINTRAY;
        info_.ulSort = 0;
        lstrcpynW(info_.szDescription, L"Kakiume", TF_LBI_DESC_MAXLEN);
    }
    ~KakiumeModeButton() { if (sink_) sink_->Release(); }
    bool enabled() const { return enabled_; }
    void set_enabled(bool enabled) {
        if (enabled == enabled_) return;
        enabled_ = enabled;
        notify();
    }
    void detach() { command_ = nullptr; }

    STDMETHODIMP QueryInterface(REFIID id, void** object) override {
        if (!object) return E_POINTER;
        *object = nullptr;
        if (id == IID_IUnknown || id == IID_ITfLangBarItem || id == IID_ITfLangBarItemButton)
            *object = static_cast<ITfLangBarItemButton*>(this);
        else if (id == IID_ITfSource) *object = static_cast<ITfSource*>(this);
        else return E_NOINTERFACE;
        AddRef();
        return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
    STDMETHODIMP_(ULONG) Release() override { ULONG n = InterlockedDecrement(&refs_); if (!n) delete this; return n; }

    STDMETHODIMP GetInfo(TF_LANGBARITEMINFO* info) override { if (!info) return E_INVALIDARG; *info = info_; return S_OK; }
    STDMETHODIMP GetStatus(DWORD* status) override { if (!status) return E_INVALIDARG; *status = 0; return S_OK; }
    STDMETHODIMP Show(BOOL) override { return E_NOTIMPL; }
    STDMETHODIMP GetTooltipString(BSTR* tooltip) override {
        if (!tooltip) return E_INVALIDARG;
        std::wstring text = std::wstring(L"kakiume: ") + this->text();
        *tooltip = SysAllocString(text.c_str());
        return *tooltip ? S_OK : E_OUTOFMEMORY;
    }
    STDMETHODIMP OnClick(TfLBIClick click, POINT point, const RECT*) override {
        if (!command_) return S_OK;
        auto command = command_; // The callback may deactivate the service.
        command(click == TF_LBI_CLK_LEFT ? (enabled_ ? kKakiumeMenuDirect : kKakiumeMenuHiragana) : kKakiumeMenuOpen, point);
        return S_OK;
    }
    STDMETHODIMP InitMenu(ITfMenu*) override { return S_OK; }
    STDMETHODIMP OnMenuSelect(UINT) override { return S_OK; }
    STDMETHODIMP GetIcon(HICON* icon) override {
        if (!icon) return E_INVALIDARG;
        // The caller destroys the icon.
        *icon = kakiume_mode_icon(enabled_, GetSystemMetrics(SM_CXSMICON), kakiume_light_taskbar(), module_);
        return *icon ? S_OK : E_FAIL;
    }
    STDMETHODIMP GetText(BSTR* text) override {
        if (!text) return E_INVALIDARG;
        *text = SysAllocString(this->text());
        return *text ? S_OK : E_OUTOFMEMORY;
    }

    STDMETHODIMP AdviseSink(REFIID id, IUnknown* unknown, DWORD* cookie) override {
        if (!unknown || !cookie) return E_INVALIDARG;
        if (id != IID_ITfLangBarItemSink) return CONNECT_E_CANNOTCONNECT;
        if (sink_) return CONNECT_E_ADVISELIMIT;
        if (FAILED(unknown->QueryInterface(IID_ITfLangBarItemSink, reinterpret_cast<void**>(&sink_)))) {
            sink_ = nullptr;
            return E_NOINTERFACE;
        }
        *cookie = kCookie;
        return S_OK;
    }
    STDMETHODIMP UnadviseSink(DWORD cookie) override {
        if (cookie != kCookie) return E_INVALIDARG;
        if (!sink_) return CONNECT_E_NOCONNECTION;
        sink_->Release();
        sink_ = nullptr;
        return S_OK;
    }
};
