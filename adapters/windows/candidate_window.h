#pragma once
#include "candidate_layout.h"
#include <string>
#include <mutex>

// Upload position, dimensions and the complete image in one operation. A reused
// popup must never expose an old list or an erased intermediate STATIC frame.
inline constexpr wchar_t kKakiumeCandidateClass[] = L"kakiumeCandidateFrame";
inline std::recursive_mutex& kakiume_candidate_class_mutex() {
    static std::recursive_mutex mutex;
    return mutex;
}
inline HWND kakiume_candidate_window(HINSTANCE module) {
    std::lock_guard<std::recursive_mutex> lock(kakiume_candidate_class_mutex());
    WNDCLASSW type{};
    type.lpfnWndProc = DefWindowProcW; // No callback into an unloaded DLL.
    type.hInstance = module;
    type.lpszClassName = kKakiumeCandidateClass;
    if (!RegisterClassW(&type) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) return nullptr;
    return CreateWindowExW(WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        kKakiumeCandidateClass, L"", WS_POPUP, 0, 0, 0, 0, nullptr, nullptr, module, nullptr);
}
inline void kakiume_destroy_candidate_window(HWND window, HINSTANCE module) {
    std::lock_guard<std::recursive_mutex> lock(kakiume_candidate_class_mutex());
    if (window) DestroyWindow(window);
    // If another service still owns a popup this fails safely; its destruction
    // will unregister the class after the last window has gone.
    UnregisterClassW(kKakiumeCandidateClass, module);
}

inline HBITMAP kakiume_candidate_bitmap(HDC dc, HFONT font, const wchar_t* text, UINT dpi, SIZE& size) {
    // DrawText/GDI may truncate extremely long strings before reporting bounds.
    if (!text || std::char_traits<wchar_t>::length(text) > 32768) { size = {}; return nullptr; }
    size = kakiume_candidate_extent(dc, font, text, dpi);
    // Keep even pathological literal inputs from allocating an unbounded canvas.
    if (size.cx <= 0 || size.cy <= 0 || static_cast<unsigned long long>(size.cx) * size.cy > 4u * 1024u * 1024u) return nullptr;
    HDC buffer = CreateCompatibleDC(dc);
    HBITMAP bitmap = CreateCompatibleBitmap(dc, size.cx, size.cy);
    if (!buffer || !bitmap) {
        if (buffer) DeleteDC(buffer);
        if (bitmap) DeleteObject(bitmap);
        return nullptr;
    }
    HGDIOBJ previous = SelectObject(buffer, bitmap);
    HGDIOBJ old_font = SelectObject(buffer, font);
    RECT bounds{0, 0, size.cx, size.cy};
    FillRect(buffer, &bounds, GetSysColorBrush(COLOR_WINDOW));
    FrameRect(buffer, &bounds, GetSysColorBrush(COLOR_WINDOWFRAME));
    int inset = MulDiv(3, static_cast<int>(dpi), 96);
    RECT content{inset, inset, size.cx-inset, size.cy-inset};
    SetBkMode(buffer, TRANSPARENT);
    SetTextColor(buffer, GetSysColor(COLOR_WINDOWTEXT));
    DrawTextW(buffer, text, -1, &content, DT_LEFT | DT_NOPREFIX | DT_WORDBREAK);
    SelectObject(buffer, old_font);
    SelectObject(buffer, previous);
    DeleteDC(buffer);
    return bitmap;
}

struct KakiumeCandidateFrame {
    std::wstring text;
    POINT position{};
    HFONT font = nullptr;
    UINT dpi = 0;
    COLORREF background = 0, foreground = 0;
    bool matches(const std::wstring& value, HFONT face, UINT scale, POINT at) const {
        return font == face && dpi == scale && position.x == at.x && position.y == at.y && text == value
            && background == GetSysColor(COLOR_WINDOW) && foreground == GetSysColor(COLOR_WINDOWTEXT);
    }
};
inline bool kakiume_present_candidates(HWND window, HFONT font, UINT dpi, POINT at,
                                       const std::wstring& text, KakiumeCandidateFrame& frame, bool show = true) {
    if (IsWindowVisible(window) && frame.matches(text, font, dpi, at)) return true;
    HDC dc = GetDC(nullptr);
    if (!dc) return false;
    SIZE size{};
    HBITMAP bitmap = kakiume_candidate_bitmap(dc, font, text.c_str(), dpi, size);
    HDC buffer = CreateCompatibleDC(dc);
    bool success = false;
    if (bitmap && buffer) {
        HGDIOBJ previous = SelectObject(buffer, bitmap);
        POINT origin{};
        success = UpdateLayeredWindow(window, dc, &at, &size, buffer, &origin, 0, nullptr, ULW_OPAQUE) != FALSE;
        SelectObject(buffer, previous);
    }
    if (buffer) DeleteDC(buffer);
    if (bitmap) DeleteObject(bitmap);
    ReleaseDC(nullptr, dc);
    if (!success) return false;
    frame = {text, at, font, dpi, GetSysColor(COLOR_WINDOW), GetSysColor(COLOR_WINDOWTEXT)};
    // This class has no automatic text/background painting. Keep the caption
    // available for accessibility without repainting or clearing the image.
    SetWindowTextW(window, text.c_str());
    if (show) ShowWindow(window, SW_SHOWNOACTIVATE);
    return true;
}

// Shows the list for the focused clause's rectangle on the monitor it is on.
inline bool kakiume_present_candidates_near(HWND window, HFONT font, UINT dpi, RECT anchor,
                                            const std::wstring& text, KakiumeCandidateFrame& frame) {
    HDC dc = GetDC(nullptr);
    if (!dc) return false;
    SIZE size = kakiume_candidate_extent(dc, font, text.c_str(), dpi);
    ReleaseDC(nullptr, dc);
    RECT work{anchor.left - 100000, anchor.top - 100000, anchor.right + 100000, anchor.bottom + 100000};
    MONITORINFO monitor{};
    monitor.cbSize = sizeof(monitor);
    if (HMONITOR handle = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST); handle && GetMonitorInfoW(handle, &monitor))
        work = monitor.rcWork;
    POINT at = kakiume_candidate_position(anchor, size, work, MulDiv(2, static_cast<int>(dpi), 96));
    return kakiume_present_candidates(window, font, dpi, at, text, frame);
}
