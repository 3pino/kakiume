// Windows TSF adapter for the shared input and conversion core.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <msctf.h>
#include <InputScope.h>
#include <wrl/client.h>
#include <string>
#include <list>
#include <new>
#include <utility>
#include <unordered_map>
#include <vector>
#include <cwchar>
#include <cstring>
#include <cstdio>
#include <cstdarg>
#include "kakiume.h"
#include "display_attributes.h"
#include "key_events.h"
#include <algorithm>
#include "candidate_window.h"
#include "composition_text.h"
#include "language_bar.h"

using Microsoft::WRL::ComPtr;

// Stable identifiers; do not change after users register the service.
static const CLSID kService = {0x409a49a3, 0xd87c, 0x4712, {0xa1, 0x5a, 0x19, 0x1d, 0x31, 0xf1, 0xd1, 0x30}};
static const GUID kProfile = {0xbb44f392, 0x37db, 0x44e0, {0x87, 0x83, 0xef, 0xb4, 0xe8, 0x80, 0xbd, 0xa5}};
static const GUID kPreeditAttribute = {0xe387b448, 0xa108, 0x4826, {0x90, 0x12, 0x04, 0x68, 0x93, 0x8b, 0x55, 0xa2}};
static const GUID kConversionAttribute = {0xe387b449, 0xa108, 0x4826, {0x90, 0x12, 0x04, 0x68, 0x93, 0x8b, 0x55, 0xa2}};
// InputScope.h only declares this GUID (no import library defines it).
static const GUID kInputScopeProperty = {0x1713dd5a, 0x68e7, 0x4a5b, {0x9a, 0xf6, 0x59, 0x2a, 0x59, 0x5c, 0x77, 0x8d}};
static HMODULE g_module;
static volatile LONG g_objects = 0;
static volatile LONG g_locks = 0;
static volatile LONG g_config_error_reported = 0;

static void report_config_error();

// Explicit opt-in: KAKIUME_TRACE must be an absolute file path for full raw traces.
// Always-on logs go to ~/.3pino-works/kakiume/app/logs via kakiume_diag_log and mask printable
// character keys so typed prose and passwords are never written to them.
static HANDLE trace_file() {
    static HANDLE file = [] {
        wchar_t path[MAX_PATH]{};
        DWORD n = GetEnvironmentVariableW(L"KAKIUME_TRACE", path, MAX_PATH);
        if (!n || n >= MAX_PATH || !(path[1] == L':' || (path[0] == L'\\' && path[1] == L'\\')))
            return INVALID_HANDLE_VALUE;
        return CreateFileW(path, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                           OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
    }();
    return file;
}
static bool explicit_trace_enabled() { return trace_file() != INVALID_HANDLE_VALUE; }
static void trace_level(uint32_t level, const char* format, ...) {
    char msg[512]{};
    va_list args;
    va_start(args, format);
    int mn = std::vsnprintf(msg, sizeof(msg), format, args);
    va_end(args);
    if (mn < 0) return;
    HANDLE file = trace_file();
    // While the raw trace is on, `msg` holds unmasked keys: it goes to the trace file only,
    // never to the diagnostic log (which the report sends).
    if (file == INVALID_HANDLE_VALUE) {
        kakiume_diag_log(level, msg);
        return;
    }
    char line[600]{};
    int n = std::snprintf(line, sizeof(line), "%llu pid=%lu tid=%lu %s\n",
        static_cast<unsigned long long>(GetTickCount64()), GetCurrentProcessId(), GetCurrentThreadId(), msg);
    if (n <= 0) return;
    size_t used = static_cast<size_t>(n);
    if (used >= sizeof(line)) used = sizeof(line) - 1;
    DWORD written = 0;
    WriteFile(file, line, static_cast<DWORD>(used), &written, nullptr);
}
#define trace(...) trace_level(KAKIUME_LOG_INFO, __VA_ARGS__)
#define trace_warn(...) trace_level(KAKIUME_LOG_WARN, __VA_ARGS__)
#define trace_err(...) trace_level(KAKIUME_LOG_ERROR, __VA_ARGS__)

static const char* diag_vk(WPARAM vk, char (&buf)[24]) {
    if (explicit_trace_enabled() || kakiume_diag_control_vk(vk)) {
        std::snprintf(buf, sizeof(buf), "%u", static_cast<unsigned>(vk));
        return buf;
    }
    return "char";
}
static unsigned long long diag_lparam(WPARAM vk, LPARAM lparam) {
    if (explicit_trace_enabled()) return static_cast<unsigned long long>(lparam) & 0xffffffffull;
    return kakiume_diag_lparam(vk, lparam);
}
static const char* diag_code(uint32_t code, char (&buf)[24]) {
    if (explicit_trace_enabled() || kakiume_diag_control_code(code)) {
        std::snprintf(buf, sizeof(buf), "%u", static_cast<unsigned>(code));
        return buf;
    }
    return "char";
}
static const char* diag_physical(uint32_t physical, uint32_t code, char (&buf)[24]) {
    if (explicit_trace_enabled() || kakiume_diag_control_code(code)) {
        std::snprintf(buf, sizeof(buf), "%u", static_cast<unsigned>(physical));
        return buf;
    }
    return "char";
}

class Service;

// Password, PIN and private (e.g. InPrivate browsing) fields. The core then
// commits without recording conversion history. Unknown scopes are not sensitive.
static bool kakiume_sensitive_field(ITfContext* context, TfEditCookie cookie) {
    TF_SELECTION selection{};
    ULONG fetched = 0;
    if (FAILED(context->GetSelection(cookie, TF_DEFAULT_SELECTION, 1, &selection, &fetched)) || !fetched ||
        !selection.range)
        return false;
    ComPtr<ITfRange> range;
    range.Attach(selection.range);
    ComPtr<ITfProperty> property;
    if (FAILED(context->GetProperty(kInputScopeProperty, &property)) || !property) return false;
    VARIANT value;
    VariantInit(&value);
    bool sensitive = false;
    if (SUCCEEDED(property->GetValue(cookie, range.Get(), &value)) && value.vt == VT_UNKNOWN && value.punkVal) {
        ComPtr<ITfInputScope> scope;
        InputScope* scopes = nullptr;
        UINT count = 0;
        if (SUCCEEDED(value.punkVal->QueryInterface(IID_PPV_ARGS(&scope))) &&
            SUCCEEDED(scope->GetInputScopes(&scopes, &count)) && scopes) {
            for (UINT i = 0; i < count; ++i) {
                switch (scopes[i]) {
                case IS_PASSWORD: case IS_PRIVATE: case IS_NUMERIC_PASSWORD:
                case IS_NUMERIC_PIN: case IS_ALPHANUMERIC_PIN: case IS_ALPHANUMERIC_PIN_SET:
                    sensitive = true;
                    break;
                default:
                    break;
                }
            }
            CoTaskMemFree(scopes);
        }
    }
    VariantClear(&value);
    return sensitive;
}
static thread_local std::vector<Service*> g_input_services;
static LRESULT CALLBACK input_message_proc(int code,WPARAM removed,LPARAM data);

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
    // The reason can quote the user's files: it is shown on screen, not written to the debug output.
    std::wstring message = L"Failed to load settings.jsonc:\n" + wide(kakiume_last_error());
    OutputDebugStringW(L"kakiume: failed to load settings.jsonc\n");
    if (InterlockedCompareExchange(&g_config_error_reported, 1, 0) == 0)
        MessageBoxW(nullptr, message.c_str(), L"Kakiume configuration error", MB_OK | MB_ICONERROR);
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
        *description = SysAllocString(converting_ ? L"Kakiume conversion" : L"Kakiume preedit");
        return *description ? S_OK : E_OUTOFMEMORY;
    }
    STDMETHODIMP GetAttributeInfo(TF_DISPLAYATTRIBUTE* attribute) override {
        if (!attribute) return E_POINTER;
        *attribute = TF_DISPLAYATTRIBUTE{};
        KakiumeContext* context = kakiume_context_create();
        if (!context) return E_FAIL;
        KakiumeStyle style = kakiume_get_style(context, converting_ ? 1 : 0);
        kakiume_context_destroy(context);
        *attribute = kakiume_display_attribute(style, converting_);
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
    KakiumeCandidateWindow candidates_window_;
    KakiumeCandidateFonts candidates_fonts_;
    KakiumeCandidateFrame candidates_frame_;
    HHOOK input_message_hook_ = nullptr;
    KakiumeModeButton* mode_button_ = nullptr; // あ/A in the taskbar indicator.
    KakiumeContext* keepalive_ = nullptr; // Keeps the shared inference worker loaded across sessions.
    uint64_t settings_generation_ = 0;    // Of the settings the idle cores were last brought to.
    bool updates_timer_ = false;
    HWND updates_window_ = nullptr;
    std::wstring updates_class_;
    bool foreground_ = true;
    unsigned long long next_session_ = 0;
    // The input mode belongs to this thread, not to a document context: contexts
    // are recreated (focus changes, popped contexts, aborted edits) and a new one
    // must not silently switch Japanese input back on. A thread starts with it off;
    // the user turns it on (Henkan, the indicator).
    bool ime_on_ = false;
    std::string mode_; // The dictionary mode that stays on; also the thread's.
    struct Session {
        ComPtr<ITfContext> context;
        KakiumeContext* core;
        // The core of a composition the host ended on its own, kept until the key
        // that ended it is known: Enter taken by an IMM-based host is a commit.
        KakiumeContext* terminated = nullptr;
        ComPtr<ITfComposition> composition;
        bool ending = false; // Our own EndComposition must not discard the core state.
        bool retired = false; // OnPopContext can be called inside an edit session.
        bool update_queued = false;
        unsigned long long serial = 0;
        std::unordered_map<uint32_t, uint32_t> captured_codes; // All observed physical tokens, including pass-through.
        std::string shown; // Display state last written to this composition; no host reads.
    };
    std::list<Session> sessions_; // Keep pointers stable during reentrant TSF callbacks.

    void prune_sessions() {
        if (key_dispatch_depth_) return;
        for (auto it = sessions_.begin(); it != sessions_.end();) {
            if (!it->retired) { ++it; continue; }
            kakiume_context_destroy(it->core);
            kakiume_context_destroy(it->terminated);
            it = sessions_.erase(it);
        }
    }

    void abort_edit(Session* current, TfEditCookie cookie) {
        trace_warn("abort session=%p composition=%d", current, current->composition ? 1 : 0);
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
        current->serial = ++next_session_;
        current->update_queued = false;
        current->captured_codes.clear();
        current->shown.clear();
    }

    // Changed settings were read: the cores in which nothing is typed take them too, so that none keeps a
    // replaced dictionary or model. The others do at their next input.
    void follow_settings() {
        uint64_t generation = kakiume_settings_generation();
        if (generation == settings_generation_ || key_dispatch_depth_) return;
        settings_generation_ = generation;
        if (!keepalive_) keepalive_ = kakiume_context_create(); // Activated while the settings could not be read.
        kakiume_context_follow(keepalive_);
        for (auto& item : sessions_) if (!item.retired) kakiume_context_follow(item.core);
        ComPtr<ITfDisplayAttributeMgr> attributes; // `appearance` may differ now.
        if (SUCCEEDED(CoCreateInstance(CLSID_TF_DisplayAttributeMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&attributes))))
            attributes->OnUpdateInfo();
    }

    // Gives a fresh or idle core the thread's mode: Japanese input on or off, and
    // the dictionary mode.
    void adopt_mode(KakiumeContext* core) {
        if (!core) return;
        if ((kakiume_ime_enabled(core) != 0) != ime_on_) {
            if (KakiumeResult* result = kakiume_set_ime_enabled(core, ime_on_ ? 1 : 0)) kakiume_result_destroy(result);
        }
        if (mode_ != kakiume_current_mode(core) && !kakiume_set_mode(core, mode_.c_str())) mode_.clear();
    }
    void remember_mode(KakiumeContext* core) {
        if (!core) return;
        ime_on_ = kakiume_ime_enabled(core) != 0;
        mode_ = kakiume_current_mode(core);
    }

    Session* session(ITfContext* context) {
        for (auto& item : sessions_) if (item.context.Get() == context) {
            if (item.retired) return nullptr;
            if (!item.core) { item.core = kakiume_context_create(); item.serial = ++next_session_; adopt_mode(item.core); }
            return item.core ? &item : nullptr;
        }
        Session item{};
        item.context = context;
        item.core = kakiume_context_create();
        item.serial = ++next_session_;
        if (!item.core) return nullptr;
        adopt_mode(item.core);
        sessions_.push_back(std::move(item));
        return &sessions_.back();
    }

    class Edit final : public ITfEditSession {
        LONG refs_ = 1;
        Service* service_;
        ComPtr<ITfContext> context_;
        KakiumePhysicalKeyEvent event_;
        bool polling_;
        bool sensitive_ = false; // Last input-scope check, for the trace.
        unsigned long long serial_;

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
        int toggle = -1; // 0/1: switch Japanese input off/on instead of a key.
        std::vector<INPUT> replay; // Deliver only after the edit lock is released.
        Edit(Service* service, ITfContext* context, KakiumePhysicalKeyEvent event, bool polling = false, unsigned long long serial = 0)
            : service_(service), context_(context), event_(event), polling_(polling), serial_(serial) { service_->AddRef(); }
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
            struct DispatchGuard {
                Service* service;
                explicit DispatchGuard(Service* value) : service(value) { ++service->key_dispatch_depth_; }
                ~DispatchGuard() { --service->key_dispatch_depth_; service->prune_sessions(); }
            } guard(service_);
            ULONGLONG started = GetTickCount64();
            bool focused=service_->is_focused(context_.Get());
            Session* current = nullptr;
            if (polling_) {
                // A queued edit must never recreate a popped/cancelled session.
                for (auto& item : service_->sessions_)
                    if (!item.retired && item.context.Get() == context_.Get() && item.serial == serial_) { current = &item; break; }
                if (!current) return S_FALSE;
                current->update_queued = false;
                if (!current->core || !current->composition || !focused) return S_FALSE;
            } else {
                if (!focused) return S_FALSE;
                for (auto& item:service_->sessions_)
                    if (!item.retired && item.context.Get()==context_.Get() && item.serial==serial_ && item.core) { current=&item; break; }
                if (!current) return S_FALSE;
            }
            if (!current) return E_OUTOFMEMORY;
            if (!polling_) {
                sensitive_ = kakiume_sensitive_field(context_.Get(), cookie);
                kakiume_set_sensitive(current->core, sensitive_ ? 1 : 0);
            }
            KakiumeResult* output = toggle >= 0 ? kakiume_set_ime_enabled(current->core, static_cast<uint8_t>(toggle))
                : polling_ ? kakiume_poll(current->core) : kakiume_handle_physical_key(current->core, &event_);
            service_->remember_mode(current->core);
            if (toggle >= 0) service_->refresh_mode();
            if (!output && polling_) return S_OK;
            if (!output) { service_->abort_edit(current, cookie); return E_FAIL; }
            char code_buf[24]{};
            trace("core session=%p ime=%d kind=%u code=%s mods=%u status=%u consumed=%u preedit_bytes=%zu commit_bytes=%zu choices=%zu composition=%d sensitive=%d core_ms=%llu",
                current, service_->ime_on_ ? 1 : 0, event_.kind, diag_code(event_.codepoint, code_buf), event_.modifiers,
                output->status, output->consumed,
                std::strlen(output->preedit), std::strlen(output->commit), output->candidate_count, current->composition ? 1 : 0,
                sensitive_ ? 1 : 0,
                static_cast<unsigned long long>(GetTickCount64() - started));
            HRESULT hr = S_OK;
            bool host_changed = false;
            consumed = output->consumed != 0;
            std::wstring commit = wide(output->commit);
            std::wstring preedit = wide(output->preedit);
            if (output->status) { consumed = false; hr = E_INVALIDARG; }
            std::string shown = output->preedit;
            shown += '\x1f';
            shown += std::to_string(output->focus_start) + ',' + std::to_string(output->focus_len) + ',' +
                std::to_string(output->selected) + ',' + output->reading;
            for (uintptr_t i = 0; i < output->candidate_count; ++i) {
                for (const char* part : {output->candidates[i], output->notes[i], output->keys[i]}) { shown += '\x1f'; shown += part; }
            }
            // A key that does not change the display (e.g. a press recognized at
            // release) must not rewrite the host composition, attributes or caret.
            bool unchanged = SUCCEEDED(hr) && commit.empty() && shown == current->shown &&
                (preedit.empty() ? !current->composition : current->composition != nullptr);
            if (unchanged) {
            } else if (SUCCEEDED(hr) && !commit.empty()) {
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
            if (unchanged) {
            } else if (SUCCEEDED(hr) && !preedit.empty()) {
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
                        service_->show_candidates(context_.Get(), cookie, range.Get(), current->core, output);
                    if (SUCCEEDED(hr)) {
                        hr = kakiume_write_composition_text(range.Get(), cookie, preedit);
                        if (SUCCEEDED(hr)) host_changed = true;
                        if (SUCCEEDED(hr) && explicit_trace_enabled()) {
                            // Diagnostic only (reads the host synchronously; text is never recorded).
                            wchar_t back[512]{};
                            ULONG got = 0;
                            HRESULT read = range->GetText(cookie, 0, back, 511, &got);
                            trace("composition_readback hr=%08lx expected=%zu actual=%lu match=%d",
                                static_cast<unsigned long>(read), preedit.size(), got,
                                SUCCEEDED(read) && std::wstring(back, got) == preedit ? 1 : 0);
                        }
                    }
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
            if (!unchanged && (FAILED(hr) || output->candidate_count == 0 || preedit.empty())) service_->hide_candidates();
            if (SUCCEEDED(hr)) service_->update_notice(context_.Get(), cookie, current->core, current->composition.Get(),
                output->candidate_count != 0 && !preedit.empty());
            service_->open_registration(current->core);
            kakiume_result_destroy(output);
            if (FAILED(hr)) {
                trace_err("edit_failed session=%p hr=%08lx host_changed=%d ms=%llu", current,
                    static_cast<unsigned long>(hr), host_changed ? 1 : 0,
                    static_cast<unsigned long long>(GetTickCount64() - started));
                service_->abort_edit(current, cookie);
                consumed = host_changed; // A partially written key must not also reach the host.
            } else {
                current->shown = std::move(shown);
                KakiumeForwardEvent forward{};
                while (kakiume_take_forward_event(current->core, &forward))
                    replay.push_back(kakiume_replay_input(forward));
                trace("edit_done session=%p consumed=%d host_changed=%d ms=%llu", current,
                    consumed ? 1 : 0, host_changed ? 1 : 0,
                    static_cast<unsigned long long>(GetTickCount64() - started));
            }
            return hr;
        }
    };

    bool is_focused(ITfContext* context) {
        if (!manager_ || !foreground_) return false;
        ComPtr<ITfDocumentMgr> document;
        ComPtr<ITfContext> top;
        return SUCCEEDED(manager_->GetFocus(&document)) && document &&
            SUCCEEDED(document->GetTop(&top)) && top.Get() == context;
    }

    void poll_updates() {
        if (key_dispatch_depth_ || !manager_) return;
        for (auto& item : sessions_) {
            if (item.retired || !item.core || !item.composition || item.update_queued ||
                !is_focused(item.context.Get()) || !kakiume_has_pending(item.core)) continue;
            Edit* edit = new (std::nothrow) Edit(this, item.context.Get(), {}, true, item.serial);
            if (!edit) return;
            item.update_queued = true;
            HRESULT edit_hr = E_FAIL;
            ++key_dispatch_depth_;
            HRESULT hr = item.context->RequestEditSession(client_, edit, TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &edit_hr);
            if (FAILED(hr) || FAILED(edit_hr)) item.update_queued = false;
            edit->Release();
            --key_dispatch_depth_;
            break; // Callbacks may have retired sessions; prune outside iteration.
        }
        prune_sessions();
        schedule_updates();
    }

    // Poll only while a focused composition awaits inference; idle services never wake.
    void schedule_updates() {
        if (!updates_window_) return;
        bool waiting = false;
        if (manager_ && foreground_) for (auto& item : sessions_)
            if (!item.retired && item.core && item.composition && kakiume_has_pending(item.core) &&
                is_focused(item.context.Get())) { waiting = true; break; }
        if (waiting && !updates_timer_) updates_timer_ = SetTimer(updates_window_, 1, 16, nullptr) != 0;
        else if (!waiting && updates_timer_) { KillTimer(updates_window_, 1); updates_timer_ = false; }
    }

    static LRESULT CALLBACK updates_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
        if (message == WM_NCCREATE) {
            auto create = reinterpret_cast<CREATESTRUCTW*>(lparam);
            SetWindowLongPtrW(window, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(create->lpCreateParams));
        }
        auto service = reinterpret_cast<Service*>(GetWindowLongPtrW(window, GWLP_USERDATA));
        if (message == WM_TIMER && service) {
            service->AddRef();
            service->poll_updates();
            service->Release();
            return 0;
        }
        if (message == WM_NCDESTROY) SetWindowLongPtrW(window, GWLP_USERDATA, 0);
        return DefWindowProcW(window, message, wparam, lparam);
    }

    // The focused session, without creating one.
    Session* focused_session() {
        if (!manager_) return nullptr;
        ComPtr<ITfDocumentMgr> document;
        ComPtr<ITfContext> top;
        if (FAILED(manager_->GetFocus(&document)) || !document || FAILED(document->GetTop(&top)) || !top) return nullptr;
        for (auto& item : sessions_)
            if (!item.retired && item.context.Get() == top.Get()) return &item;
        return nullptr;
    }

    // Any live core of this thread: the learning pause is shared state.
    KakiumeContext* any_core() {
        if (Session* current = focused_session(); current && current->core) return current->core;
        for (auto& item : sessions_)
            if (!item.retired && item.core) return item.core;
        return nullptr;
    }

    // Japanese input on or off, from the language bar or the system's key.
    void set_input_mode(ITfContext* context, bool on) {
        Session* current = session(context);
        if (!current) return;
        Edit* edit = new (std::nothrow) Edit(this, context, {}, false, current->serial);
        if (!edit) return;
        edit->toggle = on ? 1 : 0;
        HRESULT edit_hr = E_FAIL;
        // Outside key handling TSF may only grant an asynchronous edit session.
        context->RequestEditSession(client_, edit, TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, &edit_hr);
        edit->Release();
    }

    void mode_command(UINT command, POINT point) {
        trace("langbar_command %u", command);
        switch (command) {
        case kKakiumeMenuOpen: {
            DWORD error = 0;
            KakiumeContext* core = any_core();
            int paused = core ? kakiume_learning_paused(core) : 2;
            UINT chosen = kakiume_mode_menu(!mode_button_ || mode_button_->enabled(), paused, point, g_module, &error);
            trace("langbar_menu chosen=%u error=%lu", chosen, static_cast<unsigned long>(error));
            if (chosen) mode_command(chosen, point);
            break;
        }
        case kKakiumeMenuHiragana: case kKakiumeMenuDirect: {
            if (!manager_) return;
            ComPtr<ITfDocumentMgr> document;
            ComPtr<ITfContext> context;
            if (FAILED(manager_->GetFocus(&document)) || !document || FAILED(document->GetTop(&context)) || !context) return;
            set_input_mode(context.Get(), command == kKakiumeMenuHiragana);
            break;
        }
        case kKakiumeMenuPauseLearning: {
            KakiumeContext* core = any_core();
            if (!core) break;
            uint8_t paused = kakiume_learning_paused(core);
            if (paused > 1) break;
            if (!kakiume_set_learning_paused(core, paused ? 0 : 1))
                MessageBoxW(nullptr, L"\u5b66\u7fd2\u306e\u8a2d\u5b9a\u3092\u66f8\u304d\u8fbc\u3081\u307e\u305b\u3093\u3067\u3057\u305f\u3002",
                    L"Kakiume", MB_OK | MB_ICONERROR); // 学習の設定を書き込めませんでした。
            break;
        }
        case kKakiumeMenuHistory: case kKakiumeMenuDictionary: case kKakiumeMenuSettings: {
            const wchar_t* page = command == kKakiumeMenuHistory ? L"history"
                : command == kKakiumeMenuDictionary ? L"dictionary" : L"settings";
            if (!kakiume_launch_tool(g_module, page))
                MessageBoxW(nullptr, L"kakiume-tool.exe を起動できませんでした。",
                    L"Kakiume", MB_OK | MB_ICONERROR);
            break;
        }
        default:
            break;
        }
    }

    void suspend_updates() {
        hide_candidates();
        for (auto& item : sessions_) if (item.core) kakiume_suspend(item.core);
        schedule_updates();
    }

public:
    // Shows the focused session's input mode; a new session starts on.
    void refresh_mode() {
        if (!mode_button_) return;
        Session* current = focused_session();
        mode_button_->set_enabled(ime_on_);
    }
    Service() { InterlockedIncrement(&g_objects); }
    ~Service() {
        if (manager_) Deactivate();
        for (auto& item : sessions_) { kakiume_context_destroy(item.core); kakiume_context_destroy(item.terminated); }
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
        if (!kakiume_has_display_style(style)) {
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
    void hide_candidates() { notice_visible_ = false; kakiume_hide_candidate_window(candidates_window_); }
    bool notice_visible_ = false;
    // The register_word command (Ctrl>F7): the core hands over the reading and
    // surface, and the tool's small window takes it from there.
    void open_registration(KakiumeContext* core) {
        const char* reading = nullptr;
        const char* surface = nullptr;
        if (!kakiume_take_registration(core, &reading, &surface)) return;
        if (!kakiume_launch_registration(g_module, wide(reading), wide(surface)))
            trace_err("register_word_launch_failed error=%lu", GetLastError());
    }
    // A question from the core (the forget_last confirmation) is shown like the
    // candidates, beside the composition or the caret, and hidden once answered.
    // So is the name of a dictionary mode, unless the candidate list carries it.
    void update_notice(ITfContext* context, TfEditCookie cookie, KakiumeContext* core, ITfComposition* composition,
                       bool listed) {
        KakiumeCandidateView shown;
        shown.style = kakiume_candidate_style(kakiume_shared_theme(core));
        if (const char* question = kakiume_notice_question(core); question && *question) {
            shown.message = wide(question);
            shown.question = true;
        } else if (const char* label = kakiume_mode_label(core); !listed && label && *label) {
            shown.failed = kakiume_mode_failed(core) != 0;
            shown.mode = !shown.failed;
            (shown.failed ? shown.message : shown.title) = wide(label);
        } else {
            if (notice_visible_) hide_candidates();
            return;
        }
        ComPtr<ITfContextView> view;
        ComPtr<ITfRange> range;
        if (FAILED(context->GetActiveView(&view))) return;
        if (composition) composition->GetRange(&range);
        if (!range) {
            TF_SELECTION selection{};
            ULONG count = 0;
            if (FAILED(context->GetSelection(cookie, TF_DEFAULT_SELECTION, 1, &selection, &count)) || count != 1) return;
            range.Attach(selection.range);
        }
        RECT rect{};
        BOOL clipped = FALSE;
        if (FAILED(view->GetTextExt(cookie, range.Get(), &rect, &clipped))) return;
        if (present(rect, shown)) notice_visible_ = true;
    }
    // Shows `view` in the candidate window below (or above) `rect`.
    bool present(RECT rect, const KakiumeCandidateView& view) {
        if (!kakiume_candidate_window(candidates_window_, g_module)) return false;
        UINT dpi = GetDpiForWindow(GetForegroundWindow());
        if (!dpi) dpi = 96;
        if (!kakiume_candidate_fonts(candidates_fonts_, dpi, view.style.face)
            || !kakiume_present_candidates_near(candidates_window_, candidates_fonts_, rect, view, candidates_frame_)) {
            hide_candidates();
            return false;
        }
        return true;
    }
    // `range` still holds the previous text: its layout is the only one this
    // edit session can query. The text before the focused clause is the same
    // in both, so the clause starts at the same offset in the old text.
    void show_candidates(ITfContext* context, TfEditCookie cookie, ITfRange* range, KakiumeContext* core,
                         KakiumeResult* output) {
        if (!output->candidate_count) { hide_candidates(); return; }
        notice_visible_ = false; // The list replaces a message shown in the same window.
        ComPtr<ITfContextView> view;
        RECT rect{}; BOOL clipped = FALSE;
        if (FAILED(context->GetActiveView(&view))) { hide_candidates(); return; }
        ComPtr<ITfRange> focused;
        RECT focused_rect{};
        bool positioned = false;
        std::string utf8(output->preedit);
        if (output->focus_start <= utf8.size() && SUCCEEDED(range->Clone(&focused))) {
            LONG prefix = static_cast<LONG>(wide(utf8.substr(0, output->focus_start).c_str()).size());
            LONG shifted = 0;
            // The first character of the focused clause (or the end of the old text).
            if (SUCCEEDED(focused->ShiftStart(cookie, prefix, &shifted, nullptr))
                && SUCCEEDED(focused->Collapse(cookie, TF_ANCHOR_START))
                && SUCCEEDED(focused->ShiftEnd(cookie, 1, &shifted, nullptr))
                && SUCCEEDED(view->GetTextExt(cookie, focused.Get(), &focused_rect, &clipped))
                && focused_rect.bottom > focused_rect.top)
                positioned = true;
        }
        if (FAILED(view->GetTextExt(cookie, range, &rect, &clipped))) {
            if (!positioned) { hide_candidates(); return; }
            rect = focused_rect;
        }
        if (positioned) { rect.left = focused_rect.left; rect.top = focused_rect.top; rect.bottom = focused_rect.bottom; }
        // A long list shows the page of the selection (the one candidate_1.. count in), with its position.
        const uintptr_t total = output->candidate_count;
        const uintptr_t first = output->selected / KAKIUME_CANDIDATE_PAGE * KAKIUME_CANDIDATE_PAGE;
        const uintptr_t last = std::min<uintptr_t>(total, first + KAKIUME_CANDIDATE_PAGE);
        KakiumeCandidateView shown;
        shown.style = kakiume_candidate_style(kakiume_shared_theme(core));
        const char* label = kakiume_mode_label(core);
        shown.mode = label && *label && !kakiume_mode_failed(core);
        shown.failed = label && *label && !shown.mode;
        shown.title = wide(label && *label ? label : output->reading);
        if (total > KAKIUME_CANDIDATE_PAGE)
            shown.count = std::to_wstring(output->selected + 1) + L"/" + std::to_wstring(total);
        for (uintptr_t i = first; i < last; ++i)
            shown.rows.push_back({wide(output->keys[i]), wide(output->candidates[i]), wide(output->notes[i])});
        shown.selected = output->selected - first;
        present(rect, shown);
    }
    STDMETHODIMP Activate(ITfThreadMgr* manager, TfClientId client) override {
        if (!manager) return E_INVALIDARG;
        // Validate before taking a TSF edit lock; never display a dialog inside DoEditSession.
        // Activation goes on without the settings: they are read again once their files are mended,
        // and until then keys reach the application.
        keepalive_ = kakiume_context_create();
        if (!keepalive_) report_config_error();
        manager_ = manager;
        client_ = client;
        foreground_ = true;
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
        trace("activate_keys service=%p client=%lu hr=%08lx", this, static_cast<unsigned long>(client_), static_cast<unsigned long>(hr));
        if (SUCCEEDED(hr)) {
            ComPtr<ITfSource> source;
            hr = manager_.As(&source);
            if (SUCCEEDED(hr)) hr = source->AdviseSink(IID_ITfThreadMgrEventSink,
                static_cast<ITfThreadMgrEventSink*>(this), &thread_sink_cookie_);
            if (FAILED(hr)) keys->UnadviseKeyEventSink(client_);
        }
        if (FAILED(hr)) {
            trace_err("activate_failed service=%p hr=%08lx", this, static_cast<unsigned long>(hr));
            manager_.Reset(); client_ = TF_CLIENTID_NULL; return hr;
        }
        updates_class_ = L"kakiume-updates-" + std::to_wstring(reinterpret_cast<uintptr_t>(this));
        WNDCLASSW wc{};
        wc.hInstance = g_module;
        wc.lpfnWndProc = updates_proc;
        wc.lpszClassName = updates_class_.c_str();
        if (RegisterClassW(&wc))
            updates_window_ = CreateWindowExW(0, updates_class_.c_str(), L"", 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, g_module, this);
        if (!updates_window_) {
            trace_err("activate_window_failed service=%p error=%lu", this, GetLastError());
            Deactivate();
            return E_FAIL;
        }
        input_message_hook_ = SetWindowsHookExW(WH_GETMESSAGE, input_message_proc, g_module, GetCurrentThreadId());
        if (!input_message_hook_) {
            trace_err("input_delivery_failed error=%lu", GetLastError());
            Deactivate();
            return E_FAIL;
        }
        InterlockedIncrement(&g_locks); // A live callback must keep this DLL loaded.
        g_input_services.push_back(this);
        ComPtr<ITfLangBarItemMgr> bar;
        if (SUCCEEDED(manager_.As(&bar))) {
            mode_button_ = new (std::nothrow) KakiumeModeButton(kService, [this](UINT command, POINT point) {
                AddRef();
                mode_command(command, point);
                Release();
            }, g_module);
            HRESULT added = mode_button_ ? bar->AddItem(mode_button_) : E_OUTOFMEMORY;
            trace("langbar_add hr=%08lx", static_cast<unsigned long>(added));
            if (mode_button_ && FAILED(added)) {
                mode_button_->detach();
                mode_button_->Release();
                mode_button_ = nullptr;
            }
        }
        trace("input_delivery_ready thread=%lu", GetCurrentThreadId());
        trace("activate_done service=%p", this);
        return hr;
    }
    STDMETHODIMP Deactivate() override {
        trace("deactivate service=%p", this);
        if (mode_button_) {
            ComPtr<ITfLangBarItemMgr> bar;
            if (manager_ && SUCCEEDED(manager_.As(&bar))) bar->RemoveItem(mode_button_);
            mode_button_->detach(); // TSF may still hold it; never call back into this service.
            mode_button_->Release();
            mode_button_ = nullptr;
        }
        g_input_services.erase(std::remove(g_input_services.begin(),g_input_services.end(),this),g_input_services.end());
        if (input_message_hook_) {
            if (UnhookWindowsHookEx(input_message_hook_)) InterlockedDecrement(&g_locks);
            else trace_warn("input_unhook_failed error=%lu", GetLastError()); // Keep DLL pinned on failure.
            input_message_hook_ = nullptr;
        }
        if (updates_window_) { KillTimer(updates_window_, 1); DestroyWindow(updates_window_); updates_window_ = nullptr; }
        updates_timer_ = false;
        if (!updates_class_.empty()) { UnregisterClassW(updates_class_.c_str(), g_module); updates_class_.clear(); }
        kakiume_destroy_candidate_window(candidates_window_, g_module);
        candidates_frame_ = {};
        kakiume_destroy_candidate_fonts(candidates_fonts_);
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
            kakiume_context_destroy(item.terminated);
            item.terminated = nullptr;
        }
        sessions_.clear();
        kakiume_context_destroy(keepalive_); // Last context: joins the idle worker.
        keepalive_ = nullptr;
        return S_OK;
    }
    STDMETHODIMP OnInitDocumentMgr(ITfDocumentMgr*) override { return S_OK; }
    STDMETHODIMP OnUninitDocumentMgr(ITfDocumentMgr*) override { return S_OK; }
    STDMETHODIMP OnSetFocus(ITfDocumentMgr*, ITfDocumentMgr*) override {
        suspend_updates();
        // An idle context that was left in another mode follows the thread's mode.
        if (Session* current = focused_session(); current && current->core && !current->composition)
            adopt_mode(current->core);
        refresh_mode();
        return S_OK;
    }
    STDMETHODIMP OnPushContext(ITfContext*) override { suspend_updates(); return S_OK; }
    STDMETHODIMP OnPopContext(ITfContext* context) override {
        trace("pop_context context=%p", context);
        for (auto& item : sessions_) if (item.context.Get() == context) item.retired = true;
        prune_sessions();
        return S_OK;
    }
    STDMETHODIMP OnSetFocus(BOOL foreground) override {
        trace("key_focus foreground=%d", foreground ? 1 : 0);
        foreground_ = foreground != FALSE;
        if (!foreground) suspend_updates();
        else schedule_updates();
        return S_OK;
    }
    // Actual retrieval of a keyboard message from this UI thread. TSF test and
    // key callbacks may repeat or be skipped by hosts, so they never run Lua.
    bool native_input(MSG& message) {
        char vk_buf[24]{};
        if (!manager_ || !foreground_) { trace("native_skip reason=inactive vk=%s", diag_vk(message.wParam, vk_buf)); return false; }
        DWORD pid = 0;
        DWORD thread = kakiume_focused_keyboard_thread(&pid);
        if (pid != GetCurrentProcessId() || thread != GetCurrentThreadId()) {
            trace("native_skip reason=focus vk=%s", diag_vk(message.wParam, vk_buf)); return false;
        }
        ComPtr<ITfDocumentMgr> document; ComPtr<ITfContext> context;
        if (FAILED(manager_->GetFocus(&document)) || !document || FAILED(document->GetTop(&context)) || !context) {
            trace("native_skip reason=document vk=%s", diag_vk(message.wParam, vk_buf)); return false;
        }
        bool up = message.message == WM_KEYUP || message.message == WM_SYSKEYUP;
        BOOL eaten = FALSE;
        handle_key(context.Get(), kakiume_resolve_process_key(message.wParam, message.lParam), up, &eaten, message.lParam,
            message.wParam);
        if (eaten) { message.message = WM_NULL; message.wParam = 0; message.lParam = 0; }
        return true;
    }
    static HRESULT native_tsf(BOOL* eaten) {
        if (!eaten) return E_POINTER;
        *eaten = FALSE;
        return S_OK;
    }
    HRESULT handle_key(ITfContext* context, WPARAM vk, bool up, BOOL* eaten, LPARAM flags, WPARAM raw_vk) {
        if (!eaten) return E_POINTER;
        *eaten = FALSE;
        if (!context) return S_OK;
        follow_settings();
        Session* current = session(context);
        KakiumePhysicalKeyEvent event{};
        if (!current) return S_OK;
        // Alt+` on an English keyboard and Alt+半角/全角 are Windows' key for Japanese input. It reaches the
        // application too. The core holds the Alt which came with it and does not see this key: left held, the
        // Alt would be replayed alone, and the application would open its menu and take the next key.
        if (vk == VK_KANJI) {
            if (!up) {
                for (const auto& held : current->captured_codes) kakiume_cancel_physical_key(current->core, held.first);
                current->captured_codes.clear();
                set_input_mode(context, !ime_on_);
            }
            return S_OK;
        }
        // A composition the host ended just before this key: Enter commits it, so
        // the conversion is learned; any other key (Esc) cancelled it. Releases
        // of earlier keys may arrive in between and leave it alone.
        KakiumeContext* terminated = nullptr;
        if (!up) std::swap(terminated, current->terminated);
        bool host_consumed = kakiume_host_consumed_press(raw_vk, up, current->composition != nullptr);
        if (terminated && host_consumed && vk == VK_RETURN) {
            trace("learn_external_commit");
            kakiume_learn_external_commit(terminated);
        }
        kakiume_context_destroy(terminated);
        if (host_consumed) {
            char vk_buf[24]{};
            trace("key_host_consumed vk=%s", diag_vk(vk, vk_buf));
            return S_OK;
        }
        bool mapped = event_for_key(vk, up, &event, flags);
        if (!mapped) {
            char vk_buf[24]{};
            trace("key_unmapped vk=%s up=%d", diag_vk(vk, vk_buf), up ? 1 : 0);
        }
        if (up) {
            auto it = current->captured_codes.find(event.physical);
            if (it != current->captured_codes.end()) { event.codepoint = it->second; mapped = true; }
        }
        if (!mapped) return S_OK;
        if (!up) {
            // Do not synthesize logical releases after a release reached another
            // window or thread: doing so could emit text into a new focus.
            for (auto it = current->captured_codes.begin(); it != current->captured_codes.end();) {
                bool fresh = it->first == event.physical && !(flags & (1LL << 30));
                bool released = !(GetAsyncKeyState(static_cast<int>(it->first & 0xff)) & 0x8000);
                if (fresh || released) {
                    char phys_buf[24]{}, code_buf[24]{};
                    trace_warn("key_stale context=%p physical=%s code=%s fresh=%d released=%d", context,
                        diag_physical(it->first, it->second, phys_buf), diag_code(it->second, code_buf),
                        fresh ? 1 : 0, released ? 1 : 0);
                    kakiume_cancel_physical_key(current->core, it->first);
                    it = current->captured_codes.erase(it);
                } else ++it;
            }
        }
        {
            char phys_buf[24]{}, code_buf[24]{};
            trace("key_dispatch context=%p up=%d physical=%s code=%s mods=%u", context,
                up ? 1 : 0, diag_physical(event.physical, event.codepoint, phys_buf),
                diag_code(event.codepoint, code_buf), event.modifiers);
        }
        auto input_serial = current->serial;
        Edit* edit = new (std::nothrow) Edit(this, context, event, false, input_serial);
        if (!edit) return E_OUTOFMEMORY;
        HRESULT session_hr = E_FAIL;
        ULONGLONG request_started = GetTickCount64();
        ++key_dispatch_depth_;
        HRESULT hr = context->RequestEditSession(client_, edit, TF_ES_SYNC | TF_ES_READWRITE, &session_hr);
        if (SUCCEEDED(hr) && (SUCCEEDED(session_hr) || edit->consumed)) *eaten = edit->consumed ? TRUE : FALSE;
        trace("key_result context=%p up=%d hr=%08lx edit_hr=%08lx consumed=%d ms=%llu", context, up ? 1 : 0,
            static_cast<unsigned long>(hr), static_cast<unsigned long>(session_hr), *eaten ? 1 : 0,
            static_cast<unsigned long long>(GetTickCount64() - request_started));
        current = nullptr;
        for (auto& s : sessions_) if (!s.retired && s.context.Get() == context && s.serial == input_serial && s.core) { current = &s; break; }
        if (SUCCEEDED(hr) && session_hr == S_OK && current) {
            if (up) current->captured_codes.erase(event.physical);
            else current->captured_codes[event.physical] = event.codepoint;
            // The edit session has ended. Only now inject successful effects,
            // and only while the original document is still focused.
            DWORD foreground_process = 0;
            DWORD foreground_thread = kakiume_focused_keyboard_thread(&foreground_process);
            if (!edit->replay.empty() && is_focused(context) && foreground_process == GetCurrentProcessId() &&
                foreground_thread == GetCurrentThreadId()) {
                // The key just pressed is still down, so its replayed press would arrive as an
                // auto-repeat. A real auto-repeat (bit 30 of the message) stays one.
                WORD pressed_vk = static_cast<WORD>(event.physical & 0xff);
                bool autorepeat = (static_cast<UINT_PTR>(flags) & (1u << 30)) != 0;
                bool held = !up && !autorepeat && (GetAsyncKeyState(pressed_vk) & 0x8000) != 0;
                std::vector<INPUT> fresh = kakiume_fresh_press(edit->replay, pressed_vk, held);
                bool added_fresh = fresh.size() > edit->replay.size();
                std::vector<INPUT> replay = kakiume_drop_standalone_win_tap(fresh);
                bool dropped_win = replay.size() < fresh.size();
                if (replay.empty()) {
                    trace("replay_skip reason=standalone_win");
                } else {
                    UINT count = static_cast<UINT>(replay.size());
                    trace("replay_send count=%u fresh=%d win_dropped=%d", count, added_fresh ? 1 : 0,
                        dropped_win ? 1 : 0);
                    UINT sent = SendInput(count, replay.data(), sizeof(INPUT));
                    trace("replay_sent count=%u sent=%u", count, sent);
                    if (sent != count) {
                        trace_err("replay_failed sent=%u count=%u error=%lu", sent, count, GetLastError());
                        OutputDebugStringW(L"kakiume: key replay failed (possibly UIPI); input was not retried.\n");
                        // Release modifiers from any successfully injected prefix.
                        // Do not inject printable keys or retry a possibly completed shortcut.
                        std::vector<INPUT> cleanup;
                        for (UINT i = 0; i < sent; ++i) {
                            const auto& k = replay[i].ki;
                            if (!(k.dwFlags & KEYEVENTF_KEYUP) && (k.wVk == VK_LCONTROL || k.wVk == VK_RCONTROL ||
                                k.wVk == VK_LSHIFT || k.wVk == VK_RSHIFT || k.wVk == VK_LMENU || k.wVk == VK_RMENU ||
                                k.wVk == VK_LWIN || k.wVk == VK_RWIN)) {
                                INPUT release = replay[i]; release.ki.dwFlags |= KEYEVENTF_KEYUP; cleanup.push_back(release);
                            }
                        }
                        if (!cleanup.empty()) SendInput(static_cast<UINT>(cleanup.size()), cleanup.data(), sizeof(INPUT));
                    }
                }
            }
        }
        edit->Release();
        --key_dispatch_depth_;
        prune_sessions();
        schedule_updates();
        refresh_mode(); // ime_on / ime_off bindings.
        return S_OK;
    }
    STDMETHODIMP OnTestKeyDown(ITfContext*, WPARAM, LPARAM, BOOL* e) override { return native_tsf(e); }
    STDMETHODIMP OnKeyDown(ITfContext*, WPARAM, LPARAM, BOOL* e) override { return native_tsf(e); }
    STDMETHODIMP OnTestKeyUp(ITfContext*, WPARAM, LPARAM, BOOL* e) override { return native_tsf(e); }
    STDMETHODIMP OnKeyUp(ITfContext*, WPARAM, LPARAM, BOOL* e) override { return native_tsf(e); }
    STDMETHODIMP OnPreservedKey(ITfContext*, REFGUID, BOOL* eaten) override { if (!eaten) return E_POINTER; *eaten = FALSE; return S_OK; }
    STDMETHODIMP OnCompositionTerminated(TfEditCookie, ITfComposition* composition) override {
        trace("composition_terminated composition=%p", composition);
        hide_candidates();
        for (auto& item : sessions_) if (item.composition.Get() == composition) {
            if (!item.ending) {
                item.composition.Reset();
                kakiume_context_destroy(item.terminated);
                item.terminated = item.core; // Learned if the key that ended it was Enter.
                item.core = nullptr; // External cancellation starts a fresh context.
                item.serial = ++next_session_;
                item.update_queued = false;
            }
            break;
        }
        return S_OK;
    }
};

static LRESULT CALLBACK input_message_proc(int code, WPARAM removed, LPARAM data) {
    struct Pin {
        Pin() { InterlockedIncrement(&g_locks); }
        ~Pin() { InterlockedDecrement(&g_locks); }
    } pin;
    if (data) {
        auto& message = *reinterpret_cast<MSG*>(data);
        if (kakiume_actual_key_message(code, removed, message)) {
            bool replay = kakiume_is_own_replay(static_cast<ULONG_PTR>(GetMessageExtraInfo()));
            bool up = message.message == WM_KEYUP || message.message == WM_SYSKEYUP;
            char vk_buf[24]{};
            const char* vk_label = diag_vk(message.wParam, vk_buf);
            trace("native_message vk=%s up=%d lparam=%08llx tagged=%d", vk_label, up ? 1 : 0,
                diag_lparam(message.wParam, message.lParam), replay ? 1 : 0);
            if (replay) trace("replay_bypass vk=%s up=%d", vk_label, up ? 1 : 0);
            else {
                std::vector<ComPtr<Service>> services;
                for (auto* service : g_input_services) services.emplace_back(service);
                for (auto& service : services) if (service->native_input(message)) break;
            }
        }
    }
    return CallNextHookEx(nullptr, code, removed, data);
}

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
#ifndef _WIN64
    // The 32-bit build only adds its COM class (in the 32-bit registry view). The input
    // profile and categories are shared with the 64-bit build, which registers them.
    return S_OK;
#endif
    ComPtr<ITfInputProcessorProfileMgr> profiles;
    HRESULT hr = CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&profiles));
    if (FAILED(hr)) { std::fprintf(stderr, "ProfileMgr activation: %08lx\n", (unsigned long)hr); return hr; }
    const wchar_t name[] = L"Kakiume";
    hr = profiles->RegisterProfile(kService, MAKELANGID(LANG_JAPANESE, SUBLANG_JAPANESE_JAPAN), kProfile,
                                   name, static_cast<ULONG>(wcslen(name)), path, n, 0, nullptr, 0, TRUE, 0);
    if (FAILED(hr)) { std::fprintf(stderr, "RegisterProfile: %08lx\n", (unsigned long)hr); return hr; }
    ComPtr<ITfCategoryMgr> category;
    hr = CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&category));
    if (FAILED(hr)) { std::fprintf(stderr, "CategoryMgr activation: %08lx\n", (unsigned long)hr); return hr; }
    // SYSTRAYSUPPORT: without it Windows 8+ hides the input mode item (あ/A) in the taskbar.
    for (const GUID* type : {&GUID_TFCAT_TIP_KEYBOARD, &GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER, &GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT})
        if (SUCCEEDED(hr)) hr = category->RegisterCategory(kService, *type, kService);
    if (FAILED(hr)) std::fprintf(stderr, "RegisterCategory: %08lx\n", (unsigned long)hr);
    return hr;
}
STDAPI DllUnregisterServer() {
    ComInit com;
    if (!com.ready()) return com.hr;
#ifndef _WIN64
    LONG removed = RegDeleteTreeW(HKEY_CURRENT_USER, registry_key().c_str()); // 32-bit view only
    return (removed == ERROR_SUCCESS || removed == ERROR_FILE_NOT_FOUND) ? S_OK : HRESULT_FROM_WIN32(removed);
#endif
    ComPtr<ITfCategoryMgr> category;
    if (SUCCEEDED(CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&category))))
        category->UnregisterCategory(kService, GUID_TFCAT_TIP_KEYBOARD, kService);
    if (category) category->UnregisterCategory(kService, GUID_TFCAT_DISPLAYATTRIBUTEPROVIDER, kService);
    if (category) category->UnregisterCategory(kService, GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT, kService);
    ComPtr<ITfInputProcessorProfileMgr> profiles;
    if (SUCCEEDED(CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&profiles))))
        profiles->UnregisterProfile(kService, MAKELANGID(LANG_JAPANESE, SUBLANG_JAPANESE_JAPAN), kProfile, 0);
    LONG err = RegDeleteTreeW(HKEY_CURRENT_USER, registry_key().c_str());
    return (err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND) ? S_OK : HRESULT_FROM_WIN32(err);
}
