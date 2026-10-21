#pragma once
#include <windows.h>

// Use the same font and DrawText flags for measurement and buffered rendering.
inline HFONT kakiume_candidate_font(UINT dpi) {
    LOGFONTW font{};
    font.lfHeight = -MulDiv(10, static_cast<int>(dpi), 72);
    font.lfWeight = FW_NORMAL;
    font.lfCharSet = DEFAULT_CHARSET;
    font.lfQuality = CLEARTYPE_QUALITY;
    lstrcpyW(font.lfFaceName, L"Yu Gothic UI");
    return CreateFontIndirectW(&font);
}
inline SIZE kakiume_candidate_extent(HDC dc, HFONT font, const wchar_t* text, UINT dpi) {
    HGDIOBJ previous = SelectObject(dc, font);
    RECT rect{0, 0, MulDiv(250, static_cast<int>(dpi), 96), 0};
    int measured = DrawTextW(dc, text, -1, &rect, DT_CALCRECT | DT_LEFT | DT_NOPREFIX | DT_WORDBREAK);
    SelectObject(dc, previous);
    if (!measured && text && *text) return SIZE{};
    // Border and a little vertical clearance; no fixed per-candidate row height.
    int clearance = MulDiv(6, static_cast<int>(dpi), 96);
    return SIZE{rect.right + clearance, rect.bottom + clearance};
}
