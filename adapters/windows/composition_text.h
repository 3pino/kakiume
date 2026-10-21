#pragma once
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <msctf.h>
#include <limits>
#include <string>

// Do not synchronously read the host's composition to decide whether to write.
// Clone/GetText/IsEmpty can require expensive host round trips on every key.
// Always apply the core's complete text, including shortening and deletion.
template<class Range>
inline HRESULT kakiume_write_composition_text(Range* range, TfEditCookie cookie, const std::wstring& text) {
    if (!range || text.size() > static_cast<size_t>((std::numeric_limits<LONG>::max)())) return E_INVALIDARG;
    return range->SetText(cookie, 0, text.c_str(), static_cast<LONG>(text.size()));
}
