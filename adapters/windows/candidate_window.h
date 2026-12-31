#pragma once
#include "candidate_layout.h"
#include <string>
#include <mutex>

// Upload position, dimensions and the complete image in one operation. A reused
// popup must never expose an old list or an erased intermediate STATIC frame.
// The list is one window and its shadow another beneath it, which the mouse
// passes through.
inline constexpr wchar_t kKakiumeCandidateClass[] = L"kakiumeCandidateFrame";
inline std::recursive_mutex& kakiume_candidate_class_mutex() {
    static std::recursive_mutex mutex;
    return mutex;
}
struct KakiumeCandidateWindow {
    HWND shadow = nullptr;
    HWND list = nullptr; // owned by the shadow, so it is always above it
};
inline void kakiume_destroy_candidate_window(KakiumeCandidateWindow& window, HINSTANCE module) {
    std::lock_guard<std::recursive_mutex> lock(kakiume_candidate_class_mutex());
    if (window.list) DestroyWindow(window.list);
    if (window.shadow) DestroyWindow(window.shadow);
    window = {};
    // If another service still owns a popup this fails safely; its destruction
    // will unregister the class after the last window has gone.
    UnregisterClassW(kKakiumeCandidateClass, module);
}
inline bool kakiume_candidate_window(KakiumeCandidateWindow& window, HINSTANCE module) {
    if (window.list) return true;
    std::lock_guard<std::recursive_mutex> lock(kakiume_candidate_class_mutex());
    WNDCLASSW type{};
    type.lpfnWndProc = DefWindowProcW; // No callback into an unloaded DLL.
    type.hInstance = module;
    type.lpszClassName = kKakiumeCandidateClass;
    if (!RegisterClassW(&type) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) return false;
    constexpr DWORD kStyle = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    window.shadow = CreateWindowExW(kStyle | WS_EX_TRANSPARENT, kKakiumeCandidateClass, L"", WS_POPUP,
        0, 0, 0, 0, nullptr, nullptr, module, nullptr);
    if (window.shadow)
        window.list = CreateWindowExW(kStyle, kKakiumeCandidateClass, L"", WS_POPUP,
            0, 0, 0, 0, window.shadow, nullptr, module, nullptr);
    if (window.list) return true;
    kakiume_destroy_candidate_window(window, module);
    return false;
}
inline void kakiume_hide_candidate_window(const KakiumeCandidateWindow& window) {
    if (window.list) ShowWindow(window.list, SW_HIDE);
    if (window.shadow) ShowWindow(window.shadow, SW_HIDE);
}

struct KakiumeCandidateFrame {
    std::wstring signature;
    POINT position{};
    UINT dpi = 0;
    COLORREF background = 0, foreground = 0;
};

inline bool kakiume_upload_image(HWND window, const KakiumeImage& image, POINT at) {
    HDC screen = GetDC(nullptr);
    if (!screen) return false;
    HDC buffer = CreateCompatibleDC(screen);
    bool success = false;
    if (buffer) {
        HGDIOBJ previous = SelectObject(buffer, image.bitmap);
        SIZE size = image.size;
        POINT origin{};
        BLENDFUNCTION blend{AC_SRC_OVER, 0, 255, AC_SRC_ALPHA};
        success = UpdateLayeredWindow(window, screen, &at, &size, buffer, &origin, 0, &blend, ULW_ALPHA) != FALSE;
        SelectObject(buffer, previous);
        DeleteDC(buffer);
    }
    ReleaseDC(nullptr, screen);
    return success;
}

// Shows `view` for the focused clause's rectangle on the monitor it is on.
inline bool kakiume_present_candidates_near(const KakiumeCandidateWindow& window, const KakiumeCandidateFonts& fonts,
                                            RECT anchor, const KakiumeCandidateView& view, KakiumeCandidateFrame& frame,
                                            bool show = true) {
    RECT work{anchor.left - 100000, anchor.top - 100000, anchor.right + 100000, anchor.bottom + 100000};
    MONITORINFO monitor{};
    monitor.cbSize = sizeof(monitor);
    if (HMONITOR handle = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST); handle && GetMonitorInfoW(handle, &monitor))
        work = monitor.rcWork;
    const KakiumeCandidateColors colors = kakiume_candidate_colors(kakiume_candidate_theme(), view.style);
    const int gap = MulDiv(4, static_cast<int>(fonts.dpi), 96);
    KakiumeImage list;
    if (!kakiume_paint_candidates(view, fonts, colors, work.right - work.left - 2 * gap, list)) return false;
    const POINT at = kakiume_candidate_position(anchor, list.size, work, gap);
    const std::wstring caption = kakiume_candidate_caption(view);
    std::wstring signature = caption;
    signature += view.mode ? L'm' : L'-';
    signature += view.failed ? L'f' : L'-';
    signature += view.question ? L'q' : L'-';
    // A theme: the colours it gives, the corners and the font.
    for (const COLORREF color : {colors.band, colors.border, colors.muted, colors.accent, colors.soft, colors.danger, colors.key})
        signature += L' ' + std::to_wstring(color);
    signature += L' ' + std::to_wstring(view.style.radius) + L' ' + std::to_wstring(view.style.row_radius) + L' '
        + view.style.face;
    if (IsWindowVisible(window.list) && frame.signature == signature && frame.dpi == fonts.dpi
        && frame.position.x == at.x && frame.position.y == at.y && frame.background == colors.back
        && frame.foreground == colors.text)
        return true;
    KakiumeImage shadow;
    if (colors.shadow) {
        const RECT margins = kakiume_shadow_margins(fonts.dpi);
        if (!kakiume_paint_shadow(list.size, fonts.dpi, shadow, view.style.radius)
            || !kakiume_upload_image(window.shadow, shadow, POINT{at.x - margins.left, at.y - margins.top}))
            return false;
    }
    if (!kakiume_upload_image(window.list, list, at)) return false;
    frame = {signature, at, fonts.dpi, colors.back, colors.text};
    // This class has no automatic text/background painting. Keep the caption
    // available for accessibility without repainting or clearing the image.
    SetWindowTextW(window.list, caption.c_str());
    if (show) {
        ShowWindow(window.shadow, colors.shadow ? SW_SHOWNOACTIVATE : SW_HIDE);
        ShowWindow(window.list, SW_SHOWNOACTIVATE);
    }
    return true;
}
