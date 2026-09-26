// Minimal Windows TSF text service: romanization/preedit/commit only.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <msctf.h>
#include <wrl/client.h>
#include <string>
#include <vector>
#include <new>
#include <utility>
#include <unordered_set>
#include <cwchar>
#include <cstdio>
#include "kakiume.h"

using Microsoft::WRL::ComPtr;

// Stable identifiers; do not change after users register the service.
static const CLSID kService = {0x409a49a3, 0xd87c, 0x4712, {0xa1, 0x5a, 0x19, 0x1d, 0x31, 0xf1, 0xd1, 0x30}};
static const GUID kProfile = {0xbb44f392, 0x37db, 0x44e0, {0x87, 0x83, 0xef, 0xb4, 0xe8, 0x80, 0xbd, 0xa5}};
static HMODULE g_module;
static volatile LONG g_objects = 0;
static volatile LONG g_locks = 0;
static volatile LONG g_config_error_reported = 0;

static void report_config_error();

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
    if (!up && mods == 0 && vk == VK_BACK) { *event = {KAKIUME_BACKSPACE, 0, 0}; return true; }
    if (!up && mods == 0 && vk == VK_RETURN) { *event = {KAKIUME_ENTER, 0, 0}; return true; }
    // OEM keys are logical Windows VKs: actual key labels vary with the keyboard layout.
    uint32_t key = 0;
    if (vk == VK_SPACE || (vk >= 'A' && vk <= 'Z') || (vk >= '0' && vk <= '9'))
        key = static_cast<uint32_t>(vk);
    else switch (vk) {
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
        default: return false;
    }
    *event = {static_cast<uint32_t>(up ? KAKIUME_KEY_UP : KAKIUME_KEY_DOWN), key, mods};
    return true;
}

class Service final : public ITfTextInputProcessor, public ITfKeyEventSink, public ITfCompositionSink {
    LONG refs_ = 1;
    ComPtr<ITfThreadMgr> manager_;
    TfClientId client_ = TF_CLIENTID_NULL;
    struct Session {
        ComPtr<ITfContext> context;
        KakiumeContext* core;
        ComPtr<ITfComposition> composition;
        bool ending = false; // Our own EndComposition must not discard the core state.
        std::unordered_set<WPARAM> captured_keys; // Consume matching key-up events too.
    };
    std::vector<Session> sessions_;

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
            Session* current = service_->session(context_.Get());
            if (!current) return E_OUTOFMEMORY;
            KakiumeResult* output = kakiume_handle_key(current->core, &event_);
            if (!output) return E_FAIL;
            HRESULT hr = S_OK;
            consumed = output->consumed != 0;
            std::wstring commit = wide(output->commit);
            std::wstring preedit = wide(output->preedit);
            if (output->status) { consumed = false; hr = E_INVALIDARG; }
            if (SUCCEEDED(hr) && !commit.empty()) {
                if (current->composition) {
                    ComPtr<ITfRange> range;
                    hr = current->composition->GetRange(&range);
                    if (SUCCEEDED(hr)) hr = range->SetText(cookie, 0, commit.c_str(), static_cast<LONG>(commit.size()));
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
                    if (SUCCEEDED(hr)) hr = move_caret_to_end(cookie, inserted.Get());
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
                    if (SUCCEEDED(hr)) hr = range->SetText(cookie, 0, preedit.c_str(), static_cast<LONG>(preedit.size()));
                    if (SUCCEEDED(hr)) hr = move_caret_to_end(cookie, range.Get());
                }
            } else if (SUCCEEDED(hr) && current->composition) {
                // Backspace cleared the composition.
                ComPtr<ITfRange> range;
                hr = current->composition->GetRange(&range);
                if (SUCCEEDED(hr)) hr = range->SetText(cookie, 0, L"", 0);
                if (SUCCEEDED(hr)) {
                    current->ending = true;
                    hr = current->composition->EndComposition(cookie);
                    current->ending = false;
                }
                current->composition.Reset();
            }
            kakiume_result_destroy(output);
            if (FAILED(hr)) consumed = false;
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
        else return E_NOINTERFACE;
        AddRef(); return S_OK;
    }
    STDMETHODIMP_(ULONG) AddRef() override { return InterlockedIncrement(&refs_); }
    STDMETHODIMP_(ULONG) Release() override { ULONG n = InterlockedDecrement(&refs_); if (!n) delete this; return n; }
    STDMETHODIMP Activate(ITfThreadMgr* manager, TfClientId client) override {
        if (!manager) return E_INVALIDARG;
        // Validate before taking a TSF edit lock; never display a dialog inside DoEditSession.
        KakiumeContext* check = kakiume_context_create();
        if (!check) { report_config_error(); return E_FAIL; }
        kakiume_context_destroy(check);
        manager_ = manager;
        client_ = client;
        ComPtr<ITfKeystrokeMgr> keys;
        HRESULT hr = manager_.As(&keys);
        if (SUCCEEDED(hr)) hr = keys->AdviseKeyEventSink(client_, this, TRUE);
        if (FAILED(hr)) { manager_.Reset(); client_ = TF_CLIENTID_NULL; }
        return hr;
    }
    STDMETHODIMP Deactivate() override {
        if (manager_) {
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
    STDMETHODIMP OnSetFocus(BOOL) override { return S_OK; }
    HRESULT test_key(ITfContext* context, WPARAM vk, bool up, BOOL* eaten) {
        if (!eaten) return E_POINTER;
        *eaten = FALSE;
        KakiumeKeyEvent event{};
        if (context && event_for_key(vk, up, &event)) {
            Session* current = session(context);
            if (current && (kakiume_would_consume(current->core, &event) ||
                            (up && current->captured_keys.count(vk)))) *eaten = TRUE;
        }
        return S_OK;
    }
    HRESULT handle_key(ITfContext* context, WPARAM vk, bool up, BOOL* eaten) {
        if (!eaten) return E_POINTER;
        *eaten = FALSE;
        KakiumeKeyEvent event{};
        if (!context || !event_for_key(vk, up, &event)) return S_OK;
        Session* current = session(context);
        if (!current) return S_OK;
        if (!kakiume_would_consume(current->core, &event)) {
            if (up && current->captured_keys.erase(vk)) *eaten = TRUE;
            return S_OK;
        }
        Edit* edit = new (std::nothrow) Edit(this, context, event);
        if (!edit) return E_OUTOFMEMORY;
        HRESULT session_hr = E_FAIL;
        HRESULT hr = context->RequestEditSession(client_, edit, TF_ES_SYNC | TF_ES_READWRITE, &session_hr);
        if (SUCCEEDED(hr) && SUCCEEDED(session_hr)) *eaten = edit->consumed ? TRUE : FALSE;
        if (up) {
            if (current->captured_keys.erase(vk)) *eaten = TRUE;
        } else if (*eaten) current->captured_keys.insert(vk);
        edit->Release();
        return S_OK; // A lock failure leaves the key to the application.
    }
    STDMETHODIMP OnTestKeyDown(ITfContext* context, WPARAM vk, LPARAM, BOOL* eaten) override { return test_key(context, vk, false, eaten); }
    STDMETHODIMP OnKeyDown(ITfContext* context, WPARAM vk, LPARAM, BOOL* eaten) override { return handle_key(context, vk, false, eaten); }
    STDMETHODIMP OnTestKeyUp(ITfContext* context, WPARAM vk, LPARAM, BOOL* eaten) override { return test_key(context, vk, true, eaten); }
    STDMETHODIMP OnKeyUp(ITfContext* context, WPARAM vk, LPARAM, BOOL* eaten) override { return handle_key(context, vk, true, eaten); }
    STDMETHODIMP OnPreservedKey(ITfContext*, REFGUID, BOOL* eaten) override { if (!eaten) return E_POINTER; *eaten = FALSE; return S_OK; }
    STDMETHODIMP OnCompositionTerminated(TfEditCookie, ITfComposition* composition) override {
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
    if (FAILED(hr)) std::fprintf(stderr, "RegisterCategory: %08lx\n", (unsigned long)hr);
    return hr;
}
STDAPI DllUnregisterServer() {
    ComInit com;
    if (!com.ready()) return com.hr;
    ComPtr<ITfCategoryMgr> category;
    if (SUCCEEDED(CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&category))))
        category->UnregisterCategory(kService, GUID_TFCAT_TIP_KEYBOARD, kService);
    ComPtr<ITfInputProcessorProfileMgr> profiles;
    if (SUCCEEDED(CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&profiles))))
        profiles->UnregisterProfile(kService, MAKELANGID(LANG_JAPANESE, SUBLANG_JAPANESE_JAPAN), kProfile, 0);
    LONG err = RegDeleteTreeW(HKEY_CURRENT_USER, registry_key().c_str());
    return (err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND) ? S_OK : HRESULT_FROM_WIN32(err);
}
