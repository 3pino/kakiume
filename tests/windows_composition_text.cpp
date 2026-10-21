#include "../adapters/windows/composition_text.h"
#include <cassert>
#include <cstdio>

// Deliberately has no Clone, GetText or IsEmpty: the update path must not
// introduce synchronous host reads before applying a key's result.
struct Range {
    std::wstring text;
    unsigned writes = 0;
    HRESULT status = S_OK;
    TfEditCookie expected_cookie = 37;
    HRESULT SetText(TfEditCookie cookie, DWORD flags, const WCHAR* value, LONG length) {
        assert(cookie == expected_cookie && flags == 0 && length >= 0);
        ++writes;
        if (SUCCEEDED(status)) text.assign(value,static_cast<size_t>(length));
        return status;
    }
};

int main() {
    Range range;
    unsigned expected_writes = 0;
    for (const std::wstring value : {L"かんじがかけない",L"漢字がかけない",L"かんじがかけない",L"かんじがかけな",
            L"かんじがかけ",L"かんじがか",L"かんじが",L"かんじ",L"かん",L"か",L"",L"𠮷の",L"𠮷",L""}) {
        assert(SUCCEEDED(kakiume_write_composition_text(&range,range.expected_cookie,value)));
        assert(range.text == value && range.writes == ++expected_writes);
        // An identical result still writes directly; do not read the host just
        // to discover whether it could have been skipped.
        assert(SUCCEEDED(kakiume_write_composition_text(&range,range.expected_cookie,value)));
        assert(range.text == value && range.writes == ++expected_writes);
    }
    range.status = E_FAIL;
    assert(kakiume_write_composition_text(&range,range.expected_cookie,L"失敗") == E_FAIL);
    assert(range.text.empty() && range.writes == ++expected_writes);
    assert(kakiume_write_composition_text<Range>(nullptr,0,L"入力") == E_INVALIDARG);
    std::puts("PASS: direct composition writes, zero host text reads, Backspace prefixes and error propagation");
}
