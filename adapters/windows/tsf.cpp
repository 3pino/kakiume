// Windows TSF adapter for the shared input and conversion core.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <msctf.h>
#include <wrl/client.h>
#include <string>
#include <list>
#include <new>
#include <utility>
#include <unordered_set>
#include <unordered_map>
#include <vector>
#include <cwchar>
#include <cstring>
#include <cstdio>
#include <cstdarg>
#include "kakiume.h"

using Microsoft::WRL::ComPtr;

// Stable identifiers; do not change after users register the service.
static const CLSID kService = {0x409a49a3, 0xd87c, 0x4712, {0xa1, 0x5a, 0x19, 0x1d, 0x31, 0xf1, 0xd1, 0x30}};
static const GUID kProfile = {0xbb44f392, 0x37db, 0x44e0, {0x87, 0x83, 0xef, 0xb4, 0xe8, 0x80, 0xbd, 0xa5}};
static const GUID kPreeditAttribute = {0xe387b448, 0xa108, 0x4826, {0x90, 0x12, 0x04, 0x68, 0x93, 0x8b, 0x55, 0xa2}};
static const GUID kConversionAttribute = {0xe387b449, 0xa108, 0x4826, {0x90, 0x12, 0x04, 0x68, 0x93, 0x8b, 0x55, 0xa2}};
static HMODULE g_module;
static volatile LONG g_objects = 0;
static volatile LONG g_locks = 0;
static volatile LONG g_config_error_reported = 0;

static void report_config_error();

// Explicit opt-in: KAKIUME_TRACE must be an absolute file path. Never write
// preedit or committed text; virtual keys and codepoints are still sensitive.
static void trace(const char* format, ...) {
    static HANDLE file = [] {
        wchar_t path[MAX_PATH]{};
        DWORD n = GetEnvironmentVariableW(L"KAKIUME_TRACE", path, MAX_PATH);
        if (!n || n >= MAX_PATH || !(path[1] == L':' || (path[0] == L'\\' && path[1] == L'\\')))
            return INVALID_HANDLE_VALUE;
        return CreateFileW(path, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                           OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    }();
    if (file == INVALID_HANDLE_VALUE) return;
    char line[512]{};
    int prefix = std::snprintf(line, sizeof(line), "%llu pid=%lu tid=%lu ",
        static_cast<unsigned long long>(GetTickCount64()), GetCurrentProcessId(), GetCurrentThreadId());
    if (prefix < 0 || prefix >= static_cast<int>(sizeof(line))) return;
    va_list args;
    va_start(args, format);
    int n = std::vsnprintf(line + prefix, sizeof(line) - prefix - 2, format, args);
    va_end(args);
    if (n < 0) return;
    size_t used = static_cast<size_t>(prefix) + static_cast<size_t>(n);
    if (used > sizeof(line) - 2) used = sizeof(line) - 2;
    line[used++] = '\n';
    DWORD written = 0;
    WriteFile(file, line, static_cast<DWORD>(used), &written, nullptr);
}

static std::wstring wide(const char* utf8) {
    if (!utf8 || !*utf8) return {};
    int n = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8, -1, nullptr, 0);
    if (!n) return {};
    std::wstring result(n, L'\0');
    if (!MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, utf8, -1, result.data(), n)) return {};
    result.pop_back();
    return result;
}

static void report_config_error() {
    std::wstring message = L"Failed to load ~/.kakiume/settings.lua:\n" + wide(kakiume_last_error());
    OutputDebugStringW(message.c_str());
    if (InterlockedCompareExchange(&g_config_error_reported, 1, 0) == 0)
        MessageBoxW(nullptr, message.c_str(), L"kakiume configuration error", MB_OK | MB_ICONERROR);
}

static bool event_for_key(WPARAM vk, bool up, KakiumeKeyEvent* event) {
    uint32_t mods = 0;
    if (GetKeyState(VK_SHIFT) < 0) mods |= KAKIUME_MOD_SHIFT;
    if (GetKeyState(VK_CONTROL) < 0) mods |= KAKIUME_MOD_CTRL;
    if (GetKeyState(VK_MENU) < 0) mods |= KAKIUME_MOD_ALT;
    if (GetKeyState(VK_LWIN) < 0 || GetKeyState(VK_RWIN) < 0) mods |= KAKIUME_MOD_WIN;
    // Route special keys through the same configurable (keyname, context, command) table.
    // OEM keys are logical Windows VKs: actual key labels vary with the keyboard layout.
    uint32_t key = 0;
    bool layout_only = false;
    if (vk == VK_SPACE || (vk >= 'A' && vk <= 'Z') || (vk >= '0' && vk <= '9'))
        key = static_cast<uint32_t>(vk);
    else switch (vk) {
        case VK_RETURN: key = KAKIUME_KEY_ENTER; break;
        case VK_BACK: key = KAKIUME_KEY_BACKSPACE; break;
        case VK_ESCAPE: key = KAKIUME_KEY_ESCAPE; break;
        case VK_UP: key = KAKIUME_KEY_UP_ARROW; break;
        case VK_DOWN: key = KAKIUME_KEY_DOWN_ARROW; break;
        case VK_LEFT: key = KAKIUME_KEY_LEFT_ARROW; break;
        case VK_RIGHT: key = KAKIUME_KEY_RIGHT_ARROW; break;
        case VK_NONCONVERT: key = KAKIUME_KEY_MUHENKAN; break;
        case VK_CONVERT: key = KAKIUME_KEY_HENKAN; break;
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
    // Resolve printable symbols using the active keyboard layout instead of assuming
    // US OEM key positions (e.g. Shift+2 is @ on US, " on JIS). Flag 4 avoids
    // mutating the layout's dead-key state on supported Windows 10/11 versions.
    if (layout_only || (vk >= '0' && vk <= '9') || (vk >= VK_OEM_1 && vk <= VK_OEM_8)
        || vk == VK_OEM_102 || vk == VK_OEM_PLUS || vk == VK_OEM_MINUS
        || vk == VK_OEM_COMMA || vk == VK_OEM_PERIOD) {
        BYTE state[256]{};
        if (GetKeyboardState(state)) {
            state[vk] |= 0x80;
            HKL layout = GetKeyboardLayout(0);
            wchar_t text[8]{};
            int count = ToUnicodeEx(static_cast<UINT>(vk), MapVirtualKeyExW(static_cast<UINT>(vk), MAPVK_VK_TO_VSC, layout),
                                    state, text, 8, 4, layout);
            if (count == 1 && text[0] >= L'!' && text[0] != 0x7f &&
                !(vk >= '0' && vk <= '9' && text[0] >= L'0' && text[0] <= L'9'))
                // Japanese layouts may report the yen glyph for the backslash key.
                key = (text[0] == L'\u00A5' || text[0] == L'\uFFE5')
                    ? static_cast<uint32_t>('\\') : static_cast<uint32_t>(text[0]);
        }
    }
    if (layout_only && !key) return false;
    *event = {static_cast<uint32_t>(up ? KAKIUME_KEY_UP : KAKIUME_KEY_DOWN), key, mods};
    return true;
}

class DisplayInfo final : public ITfDisplayAttributeInfo {
    LONG refs_ = 1;
    bool converting_;
public:
    explicit DisplayInfo(bool converting) : converting_(converting) { InterlockedIncrement(&g_objects); }
    ~DisplayInfo() { InterlockedDecrement(&g_objects); }
    STDMETHODIMP QueryInterface(REFIID id, void** object) override {
        if (!object) return E_POINTER;
        *object = nullptr;
        if (id != IID_IUnknown && id != IID_ITfDisplayAttributeInfo) return E_NOINTERFACE;
        *object = static_cast<ITfDisplayAttributeInfo*>(this); AddRef(); return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
    STDMETHODIMP_(ULONG) Release() override { ULONG n = InterlockedDecrement(&refs_); if (!n) delete this; return n; }
    STDMETHODIMP GetGUID(GUID* guid) override { if (!guid) return E_POINTER; *guid = converting_ ? kConversionAttribute : kPreeditAttribute; return S_OK; }
    STDMETHODIMP GetDescription(BSTR* description) override {
        if (!description) return E_POINTER;
        *description = SysAllocString(converting_ ? L"kakiume conversion" : L"kakiume preedit");
        return *description ? S_OK : E_OUTOFMEMORY;
    }
    STDMETHODIMP GetAttributeInfo(TF_DISPLAYATTRIBUTE* attribute) override {
        if (!attribute) return E_POINTER;
        *attribute = TF_DISPLAYATTRIBUTE{};
        attribute->bAttr = converting_ ? TF_ATTR_TARGET_CONVERTED : TF_ATTR_INPUT;
        attribute->lsStyle = TF_LS_NONE;
        KakiumeContext* context = kakiume_context_create();
        if (!context) return E_FAIL;
        KakiumeStyle style = kakiume_get_style(context, converting_ ? 1 : 0);
        kakiume_context_destroy(context);
        auto set_color = [](TF_DA_COLOR& target, uint32_t value) {
            target.type = TF_CT_COLORREF;
            target.cr = RGB((value >> 16) & 255, (value >> 8) & 255, value & 255);
        };
        if (style.has_foreground) set_color(attribute->crText, style.foreground);
        if (style.has_background) set_color(attribute->crBk, style.background);
        return S_OK;
    }
    STDMETHODIMP SetAttributeInfo(const TF_DISPLAYATTRIBUTE*) override { return E_NOTIMPL; }
    STDMETHODIMP Reset() override { return S_OK; }
};

class DisplayEnum final : public IEnumTfDisplayAttributeInfo {
    LONG refs_ = 1;
    ULONG index_ = 0;
public:
    explicit DisplayEnum(ULONG index = 0) : index_(index) { InterlockedIncrement(&g_objects); }
    ~DisplayEnum() { InterlockedDecrement(&g_objects); }
    STDMETHODIMP QueryInterface(REFIID id, void** object) override {
        if (!object) return E_POINTER;
        *object = nullptr;
        if (id != IID_IUnknown && id != IID_IEnumTfDisplayAttributeInfo) return E_NOINTERFACE;
        *object = static_cast<IEnumTfDisplayAttributeInfo*>(this); AddRef(); return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
    STDMETHODIMP_(ULONG) Release() override { ULONG n = InterlockedDecrement(&refs_); if (!n) delete this; return n; }
    STDMETHODIMP Next(ULONG count, ITfDisplayAttributeInfo** info, ULONG* fetched) override {
        if (!info || (count > 1 && !fetched)) return E_POINTER;
        ULONG n = 0;
        while (n < count && index_ < 2) {
            info[n] = new (std::nothrow) DisplayInfo(index_ == 1);
            if (!info[n]) return E_OUTOFMEMORY;
            ++n; ++index_;
        }
        if (fetched) *fetched = n;
        return n == count ? S_OK : S_FALSE;
    }
    STDMETHODIMP Skip(ULONG count) override {
        ULONG remaining = 2 - index_;
        index_ += count < remaining ? count : remaining;
        return count <= remaining ? S_OK : S_FALSE;
    }
    STDMETHODIMP Reset() override { index_ = 0; return S_OK; }
    STDMETHODIMP Clone(IEnumTfDisplayAttributeInfo** result) override {
        if (!result) return E_POINTER;
        *result = new (std::nothrow) DisplayEnum(index_);
        return *result ? S_OK : E_OUTOFMEMORY;
    }
};

class Service final : public ITfTextInputProcessor, public ITfKeyEventSink, public ITfCompositionSink, public ITfDisplayAttributeProvider, public ITfThreadMgrEventSink {
    LONG refs_ = 1;
    ComPtr<ITfThreadMgr> manager_;
    TfClientId client_ = TF_CLIENTID_NULL;
    TfGuidAtom preedit_atom_ = 0;
    TfGuidAtom conversion_atom_ = 0;
    DWORD thread_sink_cookie_ = TF_INVALID_COOKIE;
    unsigned key_dispatch_depth_ = 0;
    HWND candidates_window_ = nullptr;
    struct Session {
        ComPtr<ITfContext> context;
        KakiumeContext* core;
        ComPtr<ITfComposition> composition;
        bool ending = false; // Our own EndComposition must not discard the core state.
        bool retired = false; // OnPopContext can be called inside an edit session.
        std::unordered_set<WPARAM> captured_keys; // Consume matching key-up events too.
        std::unordered_map<WPARAM, uint32_t> captured_codes; // Stable identity if Shift changes before release.
    };
    std::list<Session> sessions_; // Keep pointers stable during reentrant TSF callbacks.

    void prune_sessions() {
        if (key_dispatch_depth_) return;
        for (auto it = sessions_.begin(); it != sessions_.end();) {
            if (!it->retired) { ++it; continue; }
            kakiume_context_destroy(it->core);
            it = sessions_.erase(it);
        }
    }

    void abort_edit(Session* current, TfEditCookie cookie) {
        trace("abort session=%p composition=%d", current, current->composition ? 1 : 0);
        hide_candidates();
        if (current->composition) {
            ComPtr<ITfRange> range;
            if (SUCCEEDED(current->composition->GetRange(&range))) range->SetText(cookie, 0, L"", 0);
            current->ending = true;
            current->composition->EndComposition(cookie); // Best effort if the host rejected this edit.
            current->ending = false;
            current->composition.Reset();
        }
        kakiume_context_destroy(current->core);
        current->core = nullptr; // Recreate on the next key; never reuse partially advanced state.
        current->captured_keys.clear();
        current->captured_codes.clear();
    }

    Session* session(ITfContext* context) {
        for (auto& item : sessions_) if (item.context.Get() == context) {
            if (!item.core) item.core = kakiume_context_create();
            return item.core ? &item : nullptr;
        }
        Session item{};
        item.context = context;
        item.core = kakiume_context_create();
        if (!item.core) return nullptr;
        sessions_.push_back(std::move(item));
        return &sessions_.back();
    }

    class Edit final : public ITfEditSession {
        LONG refs_ = 1;
        Service* service_;
        ComPtr<ITfContext> context_;
        KakiumeKeyEvent event_;

        HRESULT move_caret_to_end(TfEditCookie cookie, ITfRange* range) {
            ComPtr<ITfRange> caret;
            HRESULT hr = range->Clone(&caret); // Do not collapse the composition range itself.
            if (SUCCEEDED(hr)) hr = caret->Collapse(cookie, TF_ANCHOR_END);
            if (SUCCEEDED(hr)) {
                TF_SELECTION selection{};
                selection.range = caret.Get();
                selection.style.ase = TF_AE_END;
                selection.style.fInterimChar = FALSE;
                hr = context_->SetSelection(cookie, 1, &selection);
            }
            return hr;
        }
    public:
        bool consumed = false;
        Edit(Service* service, ITfContext* context, KakiumeKeyEvent event)
            : service_(service), context_(context), event_(event) { service_->AddRef(); }
        ~Edit() { service_->Release(); }
        STDMETHODIMP QueryInterface(REFIID id, void** object) override {
            if (!object) return E_POINTER;
            *object = nullptr;
            if (id == IID_IUnknown || id == IID_ITfEditSession) *object = static_cast<ITfEditSession*>(this);
            else return E_NOINTERFACE;
            AddRef(); return S_OK;
        }
        STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
        STDMETHODIMP_(ULONG) Release() override { ULONG n = InterlockedDecrement(&refs_); if (!n) delete this; return n; }
        STDMETHODIMP DoEditSession(TfEditCookie cookie) override {
            ULONGLONG started = GetTickCount64();
            Session* current = service_->session(context_.Get());
            if (!current) return E_OUTOFMEMORY;
            KakiumeResult* output = kakiume_handle_key(current->core, &event_);
            if (!output) { service_->abort_edit(current, cookie); return E_FAIL; }
            trace("core session=%p kind=%u code=%u mods=%u status=%u consumed=%u preedit_bytes=%zu commit_bytes=%zu choices=%zu composition=%d",
                current, event_.kind, event_.codepoint, event_.modifiers, output->status, output->consumed,
                std::strlen(output->preedit), std::strlen(output->commit), output->candidate_count, current->composition ? 1 : 0);
            HRESULT hr = S_OK;
            bool host_changed = false;
            consumed = output->consumed != 0;
            std::wstring commit = wide(output->commit);
            std::wstring preedit = wide(output->preedit);
            if (output->status) { consumed = false; hr = E_INVALIDARG; }
            if (SUCCEEDED(hr) && !commit.empty()) {
                if (current->composition) {
                    ComPtr<ITfRange> range;
                    hr = current->composition->GetRange(&range);
                    if (SUCCEEDED(hr)) hr = range->SetText(cookie, 0, commit.c_str(), static_cast<LONG>(commit.size()));
                    if (SUCCEEDED(hr)) { host_changed = true;
                        ComPtr<ITfProperty> property;
                        if (SUCCEEDED(context_->GetProperty(GUID_PROP_ATTRIBUTE, &property)))
                            property->Clear(cookie, range.Get());
                    }
                    if (SUCCEEDED(hr)) hr = move_caret_to_end(cookie, range.Get());
                    if (SUCCEEDED(hr)) {
                        current->ending = true;
                        hr = current->composition->EndComposition(cookie);
                        current->ending = false;
                    }
                    current->composition.Reset();
                } else {
                    ComPtr<ITfInsertAtSelection> inserter;
                    hr = context_.As(&inserter);
                    ComPtr<ITfRange> inserted;
                    if (SUCCEEDED(hr)) hr = inserter->InsertTextAtSelection(cookie, 0, commit.c_str(), static_cast<LONG>(commit.size()), &inserted);
                    if (SUCCEEDED(hr)) { host_changed = true; hr = move_caret_to_end(cookie, inserted.Get()); }
                }
            }
            if (SUCCEEDED(hr) && !preedit.empty()) {
                if (!current->composition) {
                    TF_SELECTION selection{};
                    ULONG count = 0;
                    hr = context_->GetSelection(cookie, TF_DEFAULT_SELECTION, 1, &selection, &count);
                    if (SUCCEEDED(hr) && count == 1) {
                        ComPtr<ITfContextComposition> compositor;
                        hr = context_.As(&compositor);
                        if (SUCCEEDED(hr)) hr = compositor->StartComposition(cookie, selection.range, service_, &current->composition);
                        selection.range->Release();
                    } else if (SUCCEEDED(hr)) hr = E_FAIL;
                }
                if (SUCCEEDED(hr)) {
                    ComPtr<ITfRange> range;
                    hr = current->composition->GetRange(&range);
                    // Query the previous layout before SetText invalidates it for this edit session.
                    if (SUCCEEDED(hr) && output->candidate_count)
                        service_->show_candidates(context_.Get(), cookie, range.Get(), output);
                    if (SUCCEEDED(hr)) hr = range->SetText(cookie, 0, preedit.c_str(), static_cast<LONG>(preedit.size()));
                    if (SUCCEEDED(hr)) host_changed = true;
                    if (SUCCEEDED(hr)) hr = service_->apply_focused_style(context_.Get(), cookie, range.Get(), current->core, output, preedit);
                    if (SUCCEEDED(hr)) hr = move_caret_to_end(cookie, range.Get());
                }
            } else if (SUCCEEDED(hr) && current->composition) {
                // Backspace cleared the composition.
                ComPtr<ITfRange> range;
                hr = current->composition->GetRange(&range);
                if (SUCCEEDED(hr)) hr = range->SetText(cookie, 0, L"", 0);
                if (SUCCEEDED(hr)) { host_changed = true;
                    current->ending = true;
                    hr = current->composition->EndComposition(cookie);
                    current->ending = false;
                }
                current->composition.Reset();
            }
            if (FAILED(hr) || output->candidate_count == 0 || preedit.empty()) service_->hide_candidates();
            kakiume_result_destroy(output);
            if (FAILED(hr)) {
                trace("edit_failed session=%p hr=%08lx host_changed=%d ms=%llu", current,
                    static_cast<unsigned long>(hr), host_changed ? 1 : 0,
                    static_cast<unsigned long long>(GetTickCount64() - started));
                service_->abort_edit(current, cookie);
                consumed = host_changed; // A partially written key must not also reach the host.
            } else {
                trace("edit_done session=%p consumed=%d host_changed=%d ms=%llu", current,
                    consumed ? 1 : 0, host_changed ? 1 : 0,
                    static_cast<unsigned long long>(GetTickCount64() - started));
            }
            return hr;
        }
    };

public:
    Service() { InterlockedIncrement(&g_objects); }
    ~Service() {
        if (manager_) Deactivate();
        for (auto& item : sessions_) kakiume_context_destroy(item.core);
        InterlockedDecrement(&g_objects);
    }
    STDMETHODIMP QueryInterface(REFIID id, void** object) override {
        if (!object) return E_POINTER;
        *object = nullptr;
        if (id == IID_IUnknown || id == IID_ITfTextInputProcessor) *object = static_cast<ITfTextInputProcessor*>(this);
        else if (id == IID_ITfKeyEventSink) *object = static_cast<ITfKeyEventSink*>(this);
        else if (id == IID_ITfCompositionSink) *object = static_cast<ITfCompositionSink*>(this);
        else if (id == IID_ITfDisplayAttributeProvider) *object = static_cast<ITfDisplayAttributeProvider*>(this);
        else if (id == IID_ITfThreadMgrEventSink) *object = static_cast<ITfThreadMgrEventSink*>(this);
        else return E_NOINTERFACE;
        AddRef(); return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
    STDMETHODIMP_(ULONG) Release() override { ULONG n = InterlockedDecrement(&refs_); if (!n) delete this; return n; }
    STDMETHODIMP EnumDisplayAttributeInfo(IEnumTfDisplayAttributeInfo** result) override {
        if (!result) return E_POINTER;
        *result = new (std::nothrow) DisplayEnum();
        return *result ? S_OK : E_OUTOFMEMORY;
    }
    STDMETHODIMP GetDisplayAttributeInfo(REFGUID id, ITfDisplayAttributeInfo** result) override {
        if (!result) return E_POINTER;
        *result = nullptr;
        if (id != kPreeditAttribute && id != kConversionAttribute) return E_INVALIDARG;
        *result = new (std::nothrow) DisplayInfo(id == kConversionAttribute);
        return *result ? S_OK : E_OUTOFMEMORY;
    }
    HRESULT apply_style(ITfContext* context, TfEditCookie cookie, ITfRange* range, KakiumeContext* core, bool converting) {
        KakiumeStyle style = kakiume_get_style(core, converting ? 1 : 0);
        ComPtr<ITfProperty> property;
        HRESULT hr = context->GetProperty(GUID_PROP_ATTRIBUTE, &property);
        if (FAILED(hr)) return S_OK; // Some applications do not support display attributes.
        if (!style.has_foreground && !style.has_background) {
            property->Clear(cookie, range);
        } else {
            VARIANT value{}; value.vt = VT_I4;
            value.lVal = static_cast<LONG>(converting ? conversion_atom_ : preedit_atom_);
            if (value.lVal) property->SetValue(cookie, range, &value);
        }
        return S_OK; // Styling is best-effort; never drop a keystroke on a UI failure.
    }
    HRESULT apply_focused_style(ITfContext* context, TfEditCookie cookie, ITfRange* range,
                                KakiumeContext* core, const KakiumeResult* output, const std::wstring& preedit) {
        apply_style(context, cookie, range, core, false); // Unfocused segments use the input/preedit style.
        if (!output->candidate_count) return S_OK;
        std::string utf8(output->preedit);
        if (output->focus_start > utf8.size() || output->focus_len > utf8.size() - output->focus_start)
            return S_OK;
        std::wstring before = wide(utf8.substr(0, output->focus_start).c_str());
        std::wstring focused_text = wide(utf8.substr(output->focus_start, output->focus_len).c_str());
        if (focused_text.empty() || before.size() + focused_text.size() > preedit.size()) return S_OK;
        ComPtr<ITfRange> focused_range;
        if (FAILED(range->Clone(&focused_range))) return S_OK;
        LONG shifted = 0;
        LONG prefix = static_cast<LONG>(before.size());
        LONG suffix = static_cast<LONG>(preedit.size() - before.size() - focused_text.size());
        if (prefix && (FAILED(focused_range->ShiftStart(cookie, prefix, &shifted, nullptr)) || shifted != prefix))
            return S_OK;
        if (suffix && (FAILED(focused_range->ShiftEnd(cookie, -suffix, &shifted, nullptr)) || shifted != -suffix))
            return S_OK;
        return apply_style(context, cookie, focused_range.Get(), core, true);
    }
    void hide_candidates() { if (candidates_window_) ShowWindow(candidates_window_, SW_HIDE); }
    void show_candidates(ITfContext* context, TfEditCookie cookie, ITfRange* range, KakiumeResult* output) {
        if (!output->candidate_count) { hide_candidates(); return; }
        ComPtr<ITfContextView> view;
        RECT rect{}; BOOL clipped = FALSE;
        if (FAILED(context->GetActiveView(&view)) || FAILED(view->GetTextExt(cookie, range, &rect, &clipped))) {
            hide_candidates(); return;
        }
        std::wstring text;
        for (uintptr_t i = 0; i < output->candidate_count; ++i) {
            if (i) text += L"\r\n";
            text += i == output->selected ? L"> " : L"  ";
            text += wide(output->candidates[i]);
        }
        if (!candidates_window_) {
            candidates_window_ = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                L"STATIC", L"", WS_POPUP | WS_BORDER | SS_LEFT, rect.left, rect.bottom, 180, 60,
                nullptr, nullptr, g_module, nullptr);
        }
        if (!candidates_window_) return;
        SetWindowTextW(candidates_window_, text.c_str());
        SetWindowPos(candidates_window_, HWND_TOPMOST, rect.left, rect.bottom + 2, 250,
            static_cast<int>(output->candidate_count * 22 + 8), SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    STDMETHODIMP Activate(ITfThreadMgr* manager, TfClientId client) override {
        if (!manager) return E_INVALIDARG;
        // Validate before taking a TSF edit lock; never display a dialog inside DoEditSession.
        KakiumeContext* check = kakiume_context_create();
        if (!check) { report_config_error(); return E_FAIL; }
        kakiume_context_destroy(check);
        manager_ = manager;
        client_ = client;
        trace("activate service=%p", this);
        ComPtr<ITfCategoryMgr> category;
        if (SUCCEEDED(CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&category)))) {
            // Also migrate installations updated via -Update (which skips DllRegisterServer).
            category->RegisterCategory(kService, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER, kService);
            category->RegisterGUID(kPreeditAttribute, &preedit_atom_);
            category->RegisterGUID(kConversionAttribute, &conversion_atom_);
        }
        ComPtr<ITfKeystrokeMgr> keys;
        HRESULT hr = manager_.As(&keys);
        if (SUCCEEDED(hr)) hr = keys->AdviseKeyEventSink(client_, this, TRUE);
        if (SUCCEEDED(hr)) {
            ComPtr<ITfSource> source;
            hr = manager_.As(&source);
            if (SUCCEEDED(hr)) hr = source->AdviseSink(IID_ITfThreadMgrEventSink,
                static_cast<ITfThreadMgrEventSink*>(this), &thread_sink_cookie_);
            if (FAILED(hr)) keys->UnadviseKeyEventSink(client_);
        }
        if (FAILED(hr)) { manager_.Reset(); client_ = TF_CLIENTID_NULL; }
        return hr;
    }
    STDMETHODIMP Deactivate() override {
        trace("deactivate service=%p", this);
        if (candidates_window_) { DestroyWindow(candidates_window_); candidates_window_ = nullptr; }
        if (manager_) {
            if (thread_sink_cookie_ != TF_INVALID_COOKIE) {
                ComPtr<ITfSource> source;
                if (SUCCEEDED(manager_.As(&source))) source->UnadviseSink(thread_sink_cookie_);
                thread_sink_cookie_ = TF_INVALID_COOKIE;
            }
            ComPtr<ITfKeystrokeMgr> keys;
            if (SUCCEEDED(manager_.As(&keys))) keys->UnadviseKeyEventSink(client_);
            manager_.Reset();
            client_ = TF_CLIENTID_NULL;
        }
        // TSF may cancel compositions during shutdown. Release our references.
        for (auto& item : sessions_) {
            item.composition.Reset();
            kakiume_context_destroy(item.core);
            item.core = nullptr;
        }
        sessions_.clear();
        return S_OK;
    }
    STDMETHODIMP OnInitDocumentMgr(ITfDocumentMgr*) override { return S_OK; }
    STDMETHODIMP OnUninitDocumentMgr(ITfDocumentMgr*) override { return S_OK; }
    STDMETHODIMP OnSetFocus(ITfDocumentMgr*, ITfDocumentMgr*) override { return S_OK; }
    STDMETHODIMP OnPushContext(ITfContext*) override { return S_OK; }
    STDMETHODIMP OnPopContext(ITfContext* context) override {
        trace("pop_context context=%p", context);
        for (auto& item : sessions_) if (item.context.Get() == context) item.retired = true;
        prune_sessions();
        return S_OK;
    }
    STDMETHODIMP OnSetFocus(BOOL foreground) override {
        trace("key_focus foreground=%d", foreground ? 1 : 0);
        if (!foreground) hide_candidates();
        return S_OK;
    }
    // A layout-only key may no longer translate after Shift is released. For an
    // intercepted key-up, use the identity recorded on key-down regardless of
    // the current layout/modifier state.
    bool captured_event(Session* current, WPARAM vk, bool up, KakiumeKeyEvent* event) {
        if (up && current) {
            auto it = current->captured_codes.find(vk);
            if (it != current->captured_codes.end()) {
                *event = {KAKIUME_KEY_UP, it->second, 0};
                return true;
            }
        }
        return event_for_key(vk, up, event);
    }
    HRESULT test_key(ITfContext* context, WPARAM vk, bool up, BOOL* eaten) {
        if (!eaten) return E_POINTER;
        *eaten = FALSE;
        KakiumeKeyEvent event{};
        SHORT physical = 0;
        if (context && (event_for_key(vk, up, &event) || up)) {
            Session* current = session(context);
            if (current && captured_event(current, vk, up, &event) &&
                (kakiume_would_consume(current->core, &event) ||
                 (up && current->captured_keys.count(vk)))) *eaten = TRUE;
            if (up && current && current->captured_keys.count(vk)) {
                physical = GetAsyncKeyState(static_cast<int>(vk));
                // Some hosts (notably WezTerm) call OnTestKeyUp but never
                // OnKeyUp. Only settle a captured key when it is physically up;
                // if OnKeyUp follows, handling it again is a no-op.
                if (!(physical & 0x8000)) {
                    BOOL released = FALSE;
                    handle_key(context, vk, true, &released);
                    *eaten = TRUE;
                }
            }
        }
        trace("test up=%d vk=%lu context=%p code=%u mods=%u eaten=%d physical=%04x", up ? 1 : 0,
            static_cast<unsigned long>(vk), context, event.codepoint, event.modifiers, *eaten ? 1 : 0,
            static_cast<unsigned>(static_cast<unsigned short>(physical)));
        return S_OK;
    }
    HRESULT handle_key(ITfContext* context, WPARAM vk, bool up, BOOL* eaten, LPARAM flags = 0) {
        if (!eaten) return E_POINTER;
        *eaten = FALSE;
        trace("dispatch up=%d vk=%lu flags=%08llx context=%p", up ? 1 : 0,
            static_cast<unsigned long>(vk), static_cast<unsigned long long>(flags), context);
        if (!context) return S_OK;
        if (!up) {
            // TSF can miss a key-up (focus switches and intercepted shortcuts).
            // Reconcile *all* previously captured keys before interpreting the
            // next press. Bit 30 distinguishes a fresh press of the same key
            // from autorepeat, for which the physical key is still down.
            Session* pending = session(context);
            if (!pending) return S_OK;
            std::vector<WPARAM> released;
            for (const auto& entry : pending->captured_codes) {
                SHORT physical = GetAsyncKeyState(static_cast<int>(entry.first));
                bool fresh = entry.first == vk && !(flags & (1LL << 30));
                trace("held_check session=%p vk=%lu code=%u physical=%04x fresh=%d",
                    pending, static_cast<unsigned long>(entry.first), entry.second,
                    static_cast<unsigned>(static_cast<unsigned short>(physical)), fresh ? 1 : 0);
                if (fresh || !(physical & 0x8000)) released.push_back(entry.first);
            }
            for (WPARAM key : released) {
                trace("synth_release context=%p vk=%lu", context, static_cast<unsigned long>(key));
                BOOL ignored = FALSE;
                handle_key(context, key, true, &ignored);
            }
        }
        Session* current = session(context);
        KakiumeKeyEvent event{};
        if (!current || !captured_event(current, vk, up, &event)) {
            trace("unmapped up=%d vk=%lu context=%p", up ? 1 : 0, static_cast<unsigned long>(vk), context);
            return S_OK;
        }
        if (!kakiume_would_consume(current->core, &event)) {
            trace("pass session=%p up=%d vk=%lu code=%u mods=%u", current, up ? 1 : 0,
                static_cast<unsigned long>(vk), event.codepoint, event.modifiers);
            if (up && current->captured_keys.erase(vk)) *eaten = TRUE;
            if (up) current->captured_codes.erase(vk);
            return S_OK;
        }
        trace("request session=%p up=%d vk=%lu code=%u mods=%u", current, up ? 1 : 0,
            static_cast<unsigned long>(vk), event.codepoint, event.modifiers);
        Edit* edit = new (std::nothrow) Edit(this, context, event);
        if (!edit) return E_OUTOFMEMORY;
        HRESULT session_hr = E_FAIL;
        ++key_dispatch_depth_;
        ULONGLONG requested = GetTickCount64();
        HRESULT hr = context->RequestEditSession(client_, edit, TF_ES_SYNC | TF_ES_READWRITE, &session_hr);
        if (SUCCEEDED(hr) && (SUCCEEDED(session_hr) || edit->consumed)) *eaten = edit->consumed ? TRUE : FALSE;
        if (up) {
            if (current->captured_keys.count(vk)) *eaten = TRUE;
            // Keep tracking the press if the host denied the edit lock. The
            // next key-down will retry its release rather than leaving it held.
            if (SUCCEEDED(hr) && SUCCEEDED(session_hr)) {
                current->captured_keys.erase(vk);
                current->captured_codes.erase(vk);
            }
        } else if (*eaten) {
            current->captured_keys.insert(vk);
            current->captured_codes[vk] = event.codepoint;
        }
        trace("request_done session=%p up=%d vk=%lu hr=%08lx edit_hr=%08lx consumed=%d eaten=%d request_ms=%llu",
            current, up ? 1 : 0, static_cast<unsigned long>(vk), static_cast<unsigned long>(hr),
            static_cast<unsigned long>(session_hr), edit->consumed ? 1 : 0, *eaten ? 1 : 0,
            static_cast<unsigned long long>(GetTickCount64() - requested));
        edit->Release();
        --key_dispatch_depth_;
        prune_sessions();
        return S_OK; // A lock failure leaves the key to the application.
    }
    STDMETHODIMP OnTestKeyDown(ITfContext* context, WPARAM vk, LPARAM, BOOL* eaten) override { return test_key(context, vk, false, eaten); }
    STDMETHODIMP OnKeyDown(ITfContext* context, WPARAM vk, LPARAM flags, BOOL* eaten) override { return handle_key(context, vk, false, eaten, flags); }
    STDMETHODIMP OnTestKeyUp(ITfContext* context, WPARAM vk, LPARAM, BOOL* eaten) override { return test_key(context, vk, true, eaten); }
    STDMETHODIMP OnKeyUp(ITfContext* context, WPARAM vk, LPARAM, BOOL* eaten) override { return handle_key(context, vk, true, eaten); }
    STDMETHODIMP OnPreservedKey(ITfContext*, REFGUID, BOOL* eaten) override { if (!eaten) return E_POINTER; *eaten = FALSE; return S_OK; }
    STDMETHODIMP OnCompositionTerminated(TfEditCookie, ITfComposition* composition) override {
        trace("composition_terminated composition=%p", composition);
        hide_candidates();
        for (auto& item : sessions_) if (item.composition.Get() == composition) {
            if (!item.ending) {
                item.composition.Reset();
                kakiume_context_destroy(item.core);
                item.core = nullptr; // External cancellation starts a fresh context.
            }
            break;
        }
        return S_OK;
    }
};

class Factory final : public IClassFactory {
    LONG refs_ = 1;
public:
    Factory() { InterlockedIncrement(&g_objects); }
    ~Factory() { InterlockedDecrement(&g_objects); }
    STDMETHODIMP QueryInterface(REFIID id, void** object) override {
        if (!object) return E_POINTER;
        *object = nullptr;
        if (id != IID_IUnknown && id != IID_IClassFactory) return E_NOINTERFACE;
        *object = static_cast<IClassFactory*>(this); AddRef(); return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
    STDMETHODIMP_(ULONG) Release() override { ULONG n = InterlockedDecrement(&refs_); if (!n) delete this; return n; }
    STDMETHODIMP CreateInstance(IUnknown* outer, REFIID id, void** object) override {
        if (outer) return CLASS_E_NOAGGREGATION;
        Service* service = new (std::nothrow) Service();
        if (!service) return E_OUTOFMEMORY;
        HRESULT hr = service->QueryInterface(id, object);
        service->Release();
        return hr;
    }
    STDMETHODIMP LockServer(BOOL lock) override { if (lock) InterlockedIncrement(&g_locks); else InterlockedDecrement(&g_locks); return S_OK; }
};

extern "C" BOOL WINAPI DllMain(HINSTANCE module, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) { g_module = module; DisableThreadLibraryCalls(module); }
    return TRUE;
}
STDAPI DllCanUnloadNow() {
    return (g_objects == 0 && g_locks == 0) ? S_OK : S_FALSE;
}
STDAPI DllGetClassObject(REFCLSID clsid, REFIID id, void** object) {
    if (clsid != kService) return CLASS_E_CLASSNOTAVAILABLE;
    Factory* factory = new (std::nothrow) Factory();
    if (!factory) return E_OUTOFMEMORY;
    HRESULT hr = factory->QueryInterface(id, object);
    factory->Release();
    return hr;
}

struct ComInit {
    HRESULT hr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
    ~ComInit() { if (SUCCEEDED(hr)) CoUninitialize(); }
    bool ready() const { return SUCCEEDED(hr) || hr == RPC_E_CHANGED_MODE; }
};

static std::wstring registry_key() {
    wchar_t guid[40];
    StringFromGUID2(kService, guid, 40);
    return std::wstring(L"Software\\Classes\\CLSID\\") + guid;
}
STDAPI DllRegisterServer() {
    ComInit com;
    if (!com.ready()) return com.hr;
    wchar_t path[MAX_PATH];
    DWORD n = GetModuleFileNameW(g_module, path, MAX_PATH);
    if (!n || n == MAX_PATH) return HRESULT_FROM_WIN32(GetLastError());
    std::wstring key = registry_key();
    HKEY handle = nullptr;
    LONG err = RegCreateKeyExW(HKEY_CURRENT_USER, (key + L"\\InprocServer32").c_str(), 0, nullptr, 0, KEY_SET_VALUE, nullptr, &handle, nullptr);
    if (err != ERROR_SUCCESS) return HRESULT_FROM_WIN32(err);
    err = RegSetValueExW(handle, nullptr, 0, REG_SZ, reinterpret_cast<const BYTE*>(path), (n + 1) * sizeof(wchar_t));
    static constexpr wchar_t model[] = L"Apartment";
    if (err == ERROR_SUCCESS) err = RegSetValueExW(handle, L"ThreadingModel", 0, REG_SZ, reinterpret_cast<const BYTE*>(model), sizeof(model));
    RegCloseKey(handle);
    if (err != ERROR_SUCCESS) return HRESULT_FROM_WIN32(err);
    ComPtr<ITfInputProcessorProfileMgr> profiles;
    HRESULT hr = CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&profiles));
    if (FAILED(hr)) { std::fprintf(stderr, "ProfileMgr activation: %08lx\n", (unsigned long)hr); return hr; }
    const wchar_t name[] = L"kakiume (prototype)";
    hr = profiles->RegisterProfile(kService, MAKELANGID(LANG_JAPANESE, SUBLANG_JAPANESE_JAPAN), kProfile,
                                   name, static_cast<ULONG>(wcslen(name)), path, n, 0, nullptr, 0, TRUE, 0);
    if (FAILED(hr)) { std::fprintf(stderr, "RegisterProfile: %08lx\n", (unsigned long)hr); return hr; }
    ComPtr<ITfCategoryMgr> category;
    hr = CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&category));
    if (FAILED(hr)) { std::fprintf(stderr, "CategoryMgr activation: %08lx\n", (unsigned long)hr); return hr; }
    hr = category->RegisterCategory(kService, GUID_TFCAT_TIP_KEYBOARD, kService);
    if (SUCCEEDED(hr)) hr = category->RegisterCategory(kService, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER, kService);
    if (FAILED(hr)) std::fprintf(stderr, "RegisterCategory: %08lx\n", (unsigned long)hr);
    return hr;
}
STDAPI DllUnregisterServer() {
    ComInit com;
    if (!com.ready()) return com.hr;
    ComPtr<ITfCategoryMgr> category;
    if (SUCCEEDED(CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&category))))
        category->UnregisterCategory(kService, GUID_TFCAT_TIP_KEYBOARD, kService);
    if (category) category->UnregisterCategory(kService, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER, kService);
    ComPtr<ITfInputProcessorProfileMgr> profiles;
    if (SUCCEEDED(CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&profiles))))
        profiles->UnregisterProfile(kService, MAKELANGID(LANG_JAPANESE, SUBLANG_JAPANESE_JAPAN), kProfile, 0);
    LONG err = RegDeleteTreeW(HKEY_CURRENT_USER, registry_key().c_str());
    return (err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND) ? S_OK : HRESULT_FROM_WIN32(err);
}
