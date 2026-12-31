#pragma once
#include <windows.h>
#include <algorithm>
#include <climits>
#include <cmath>
#include <string>
#include <utility>
#include <vector>

#include "../../include/kakiume.h"

// What the candidate window shows and how it is painted: a header (the focused clause's reading,
// or a mode's name), one page of candidates with the key that picks each and a note (半/全 or a
// reading) beside it, or a message. A shared theme changes colours, the font and corners.
// Lengths given to `px` are pixels at 96 dpi.

// The first family of a theme's list which is installed; "" when none is.
inline std::wstring kakiume_installed_face(const std::wstring& list) {
    HDC dc = CreateCompatibleDC(nullptr);
    if (!dc) return {};
    std::wstring found;
    for (size_t start = 0, end = 0; found.empty() && start < list.size(); start = end + 1) {
        end = (std::min)(list.find(L',', start), list.size());
        std::wstring name = list.substr(start, end - start);
        // CSS's generic families, as Japanese Windows has them.
        if (name == L"serif" || name == L"ui-serif") name = L"Yu Mincho";
        else if (name == L"sans-serif" || name == L"system-ui" || name == L"ui-sans-serif") name = L"Yu Gothic UI";
        else if (name == L"monospace" || name == L"ui-monospace") name = L"Consolas";
        if (name.empty() || name.size() >= LF_FACESIZE) continue;
        LOGFONTW wanted{};
        wanted.lfCharSet = DEFAULT_CHARSET;
        lstrcpyW(wanted.lfFaceName, name.c_str());
        bool installed = false;
        const FONTENUMPROCW seen = [](const LOGFONTW*, const TEXTMETRICW*, DWORD, LPARAM out) -> int {
            *reinterpret_cast<bool*>(out) = true;
            return 0;
        };
        EnumFontFamiliesExW(dc, &wanted, seen, reinterpret_cast<LPARAM>(&installed), 0);
        if (installed) found = name;
    }
    DeleteDC(dc);
    return found;
}

// What a shared theme changes of the design.
struct KakiumeCandidateStyle {
    KakiumeSharedColors light{}, dark{}; // 0: as designed
    std::wstring face;                   // "": Yu Gothic UI
    int radius = 8, row_radius = 4, key_radius = 6;
};
// `theme` (kakiume_shared_theme) over the design; null: the design.
inline KakiumeCandidateStyle kakiume_candidate_style(const KakiumeSharedTheme* theme) {
    KakiumeCandidateStyle style;
    if (!theme) return style;
    style.light = theme->light;
    style.dark = theme->dark;
    if (theme->radius >= 0) style.radius = theme->radius;
    if (theme->radius_small >= 0) style.row_radius = style.key_radius = theme->radius_small;
    if (theme->font && *theme->font) {
        const int length = MultiByteToWideChar(CP_UTF8, 0, theme->font, -1, nullptr, 0);
        if (length > 1) {
            std::wstring list(static_cast<size_t>(length), L'\0');
            MultiByteToWideChar(CP_UTF8, 0, theme->font, -1, &list[0], length);
            list.resize(static_cast<size_t>(length) - 1);
            style.face = kakiume_installed_face(list);
        }
    }
    return style;
}

struct KakiumeCandidateRow {
    std::wstring key, text, note;
};
struct KakiumeCandidateView {
    std::wstring title; // header: the focused clause's reading, or a mode's name
    std::wstring count; // "11/14"; empty when one page holds every candidate
    std::vector<KakiumeCandidateRow> rows; // one page
    size_t selected = 0;
    std::wstring message;  // a question, or why a mode could not be entered
    bool mode = false;     // the title is a mode's name
    bool failed = false;   // the title or the message says that a mode could not be entered
    bool question = false; // the message is answered with Enter / Y (delete) or another key
    KakiumeCandidateStyle style;
};

// The window as one text, for screen readers; `> ` marks the selected candidate.
inline std::wstring kakiume_candidate_caption(const KakiumeCandidateView& view) {
    std::wstring caption = view.title;
    auto line = [&caption](const std::wstring& text) {
        if (!caption.empty()) caption += L"\r\n";
        caption += text;
    };
    if (!view.count.empty()) caption += L"  " + view.count;
    for (size_t i = 0; i < view.rows.size(); ++i) {
        const KakiumeCandidateRow& row = view.rows[i];
        line((i == view.selected ? L"> " : L"  ") + (row.key.empty() ? L"" : row.key + L" ") + row.text
            + (row.note.empty() ? L"" : L"  " + row.note));
    }
    if (!view.message.empty()) line(view.message);
    return caption;
}

enum class KakiumeTheme { light, dark, contrast };

// High contrast, else the light or dark setting of applications.
inline KakiumeTheme kakiume_candidate_theme() {
    HIGHCONTRASTW contrast{};
    contrast.cbSize = sizeof(contrast);
    if (SystemParametersInfoW(SPI_GETHIGHCONTRAST, sizeof(contrast), &contrast, 0) && (contrast.dwFlags & HCF_HIGHCONTRASTON))
        return KakiumeTheme::contrast;
    DWORD light = 1, size = sizeof(light);
    RegGetValueW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
        L"AppsUseLightTheme", RRF_RT_REG_DWORD, nullptr, &light, &size);
    return light ? KakiumeTheme::light : KakiumeTheme::dark;
}

struct KakiumeCandidateColors {
    COLORREF back, band, border, text, muted, accent, soft, selected_text, selected_muted, danger, key;
    bool shadow;
};
inline KakiumeCandidateColors kakiume_candidate_colors(KakiumeTheme theme, const KakiumeCandidateStyle& style = {}) {
    if (theme == KakiumeTheme::contrast) {
        const COLORREF back = GetSysColor(COLOR_WINDOW), text = GetSysColor(COLOR_WINDOWTEXT);
        const COLORREF chosen = GetSysColor(COLOR_HIGHLIGHT), on_chosen = GetSysColor(COLOR_HIGHLIGHTTEXT);
        return {back, back, text, text, text, text, chosen, on_chosen, on_chosen, text, back, false};
    }
    // Kakiume's colours: design-system's tokens at its hue.
    KakiumeCandidateColors colors = theme == KakiumeTheme::dark
        ? KakiumeCandidateColors{RGB(0x1f, 0x16, 0x17), RGB(0x2b, 0x21, 0x22), RGB(0x3a, 0x30, 0x31),
              RGB(0xf2, 0xe4, 0xe5), RGB(0xa7, 0x9b, 0x9c), RGB(0xef, 0x86, 0x9a), RGB(0x44, 0x2a, 0x2f),
              RGB(0xf2, 0xe4, 0xe5), RGB(0xa7, 0x9b, 0x9c), RGB(0xfb, 0x81, 0x79), RGB(0x3a, 0x30, 0x31), true}
        : KakiumeCandidateColors{RGB(0xff, 0xf1, 0xf2), RGB(0xf5, 0xe7, 0xe8), RGB(0xd4, 0xc7, 0xc8),
              RGB(0x21, 0x18, 0x19), RGB(0x66, 0x5a, 0x5b), RGB(0x86, 0x37, 0x49), RGB(0xee, 0xd7, 0xda),
              RGB(0x21, 0x18, 0x19), RGB(0x66, 0x5a, 0x5b), RGB(0x97, 0x25, 0x26), RGB(0xe8, 0xda, 0xdb), true};
    const KakiumeSharedColors& given = theme == KakiumeTheme::dark ? style.dark : style.light;
    auto take = [](COLORREF& color, uint32_t value) {
        if (value & KAKIUME_SHARED_COLOR) color = RGB((value >> 16) & 0xff, (value >> 8) & 0xff, value & 0xff);
    };
    take(colors.back, given.back);
    take(colors.band, given.band);
    take(colors.border, given.border);
    take(colors.text, given.text);
    take(colors.selected_text, given.text);
    take(colors.muted, given.muted);
    take(colors.selected_muted, given.muted);
    take(colors.accent, given.accent);
    take(colors.soft, given.soft);
    take(colors.danger, given.danger);
    take(colors.key, given.key);
    return colors;
}

struct KakiumeCandidateFonts {
    UINT dpi = 0;
    HFONT body = nullptr;         // candidates
    HFONT label = nullptr;        // the reading, the hint under a question
    HFONT label_bold = nullptr;   // a mode's name, 削除
    HFONT note = nullptr;         // keys and notes beside candidates
    HFONT message = nullptr;      // a question
    HFONT message_bold = nullptr; // why a mode could not be entered
    HFONT key = nullptr;          // a key drawn in a frame
    std::wstring face;            // a theme's; "": Yu Gothic UI
};
inline void kakiume_destroy_candidate_fonts(KakiumeCandidateFonts& fonts) {
    for (HFONT font : {fonts.body, fonts.label, fonts.label_bold, fonts.note, fonts.message, fonts.message_bold, fonts.key})
        if (font) DeleteObject(font);
    fonts = {};
}
// Makes the fonts for `dpi` and a theme's `family`, unless they are there already.
inline bool kakiume_candidate_fonts(KakiumeCandidateFonts& fonts, UINT dpi, const std::wstring& family = {}) {
    if (fonts.dpi == dpi && fonts.face == family) return true;
    kakiume_destroy_candidate_fonts(fonts);
    auto make = [dpi](int height, int weight, const wchar_t* face) {
        LOGFONTW font{};
        font.lfHeight = -MulDiv(height, static_cast<int>(dpi), 96);
        font.lfWeight = weight;
        font.lfCharSet = DEFAULT_CHARSET;
        font.lfQuality = CLEARTYPE_QUALITY;
        lstrcpyW(font.lfFaceName, face);
        return CreateFontIndirectW(&font);
    };
    const wchar_t* face = family.empty() || family.size() >= LF_FACESIZE ? L"Yu Gothic UI" : family.c_str();
    fonts = {dpi, make(14, FW_NORMAL, face), make(12, FW_NORMAL, face), make(12, FW_BOLD, face),
        make(11, FW_NORMAL, face), make(13, FW_NORMAL, face), make(13, FW_BOLD, face), make(11, FW_NORMAL, L"Consolas"),
        family};
    if (fonts.body && fonts.label && fonts.label_bold && fonts.note && fonts.message && fonts.message_bold && fonts.key)
        return true;
    kakiume_destroy_candidate_fonts(fonts);
    return false;
}

// A 32-bit top-down image with premultiplied alpha, as UpdateLayeredWindow takes it.
struct KakiumeImage {
    SIZE size{};
    HBITMAP bitmap = nullptr;
    DWORD* pixels = nullptr;
    KakiumeImage() = default;
    KakiumeImage(const KakiumeImage&) = delete;
    KakiumeImage& operator=(const KakiumeImage&) = delete;
    ~KakiumeImage() {
        if (bitmap) DeleteObject(bitmap);
    }
    explicit operator bool() const { return bitmap != nullptr; }
    bool create(SIZE wanted) {
        // Keep even pathological input from allocating an unbounded canvas.
        if (wanted.cx <= 0 || wanted.cy <= 0 || static_cast<unsigned long long>(wanted.cx) * wanted.cy > 4u * 1024u * 1024u)
            return false;
        if (bitmap) DeleteObject(bitmap);
        BITMAPINFO info{};
        info.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
        info.bmiHeader.biWidth = wanted.cx;
        info.bmiHeader.biHeight = -wanted.cy;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        void* bits = nullptr;
        bitmap = CreateDIBSection(nullptr, &info, DIB_RGB_COLORS, &bits, nullptr, 0);
        if (!bitmap) return false;
        pixels = static_cast<DWORD*>(bits);
        size = wanted;
        return true;
    }
    DWORD& at(LONG x, LONG y) const { return pixels[static_cast<size_t>(y) * size.cx + x]; }
};

// How much of the pixel a rounded rectangle covers, 0 to 1.
inline double kakiume_round_coverage(LONG x, LONG y, const RECT& rect, int radius) {
    if (x < rect.left || x >= rect.right || y < rect.top || y >= rect.bottom) return 0;
    const double px = x + 0.5, py = y + 0.5;
    const double cx = (std::min)((std::max)(px, static_cast<double>(rect.left + radius)), static_cast<double>(rect.right - radius));
    const double cy = (std::min)((std::max)(py, static_cast<double>(rect.top + radius)), static_cast<double>(rect.bottom - radius));
    if (cx == px || cy == py) return 1;
    const double inside = radius + 0.5 - std::sqrt((px - cx) * (px - cx) + (py - cy) * (py - cy));
    return (std::min)(1.0, (std::max)(0.0, inside));
}
inline void kakiume_fill(KakiumeImage& image, const RECT& rect, int radius, COLORREF color, LONG clip_bottom = LONG_MAX) {
    radius = (std::max)(0, static_cast<int>((std::min)(static_cast<LONG>(radius),
        (std::min)(rect.right - rect.left, rect.bottom - rect.top) / 2)));
    const LONG right = (std::min)(rect.right, image.size.cx);
    const LONG bottom = (std::min)((std::min)(rect.bottom, image.size.cy), clip_bottom);
    for (LONG y = (std::max)(rect.top, 0L); y < bottom; ++y) {
        for (LONG x = (std::max)(rect.left, 0L); x < right; ++x) {
            const double covered = kakiume_round_coverage(x, y, rect, radius);
            if (covered <= 0) continue;
            DWORD& pixel = image.at(x, y);
            auto mix = [covered](DWORD under, int over) {
                return static_cast<DWORD>(under + (over - static_cast<int>(under)) * covered + 0.5);
            };
            pixel = mix((pixel >> 16) & 0xff, GetRValue(color)) << 16 | mix((pixel >> 8) & 0xff, GetGValue(color)) << 8
                | mix(pixel & 0xff, GetBValue(color));
        }
    }
}

// Paints the window, without its shadow, into `image`. False when there is nothing to show or it
// cannot be painted. A window wider than `max_width` cuts its texts short.
inline bool kakiume_paint_candidates(const KakiumeCandidateView& view, const KakiumeCandidateFonts& fonts,
                                     const KakiumeCandidateColors& colors, LONG max_width, KakiumeImage& image) {
    // DrawText/GDI may truncate extremely long strings before reporting bounds.
    constexpr size_t kLongest = 32768;
    if (view.title.size() > kLongest || view.message.size() > kLongest) return false;
    for (const KakiumeCandidateRow& row : view.rows)
        if (row.key.size() > kLongest || row.text.size() > kLongest || row.note.size() > kLongest) return false;
    HDC dc = CreateCompatibleDC(nullptr);
    if (!dc) return false;
    const HGDIOBJ old_font = GetCurrentObject(dc, OBJ_FONT);
    auto px = [&fonts](int length) { return MulDiv(length, static_cast<int>(fonts.dpi), 96); };
    const int border = (std::max)(1, px(1));
    auto width_of = [dc](HFONT font, const std::wstring& text) {
        SelectObject(dc, font);
        RECT rect{};
        DrawTextW(dc, text.c_str(), static_cast<int>(text.size()), &rect, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
        return static_cast<int>(rect.right);
    };
    const std::wstring key_enter = L"Enter", key_yes = L"Y", space = L" ", erase = L"削除", other = L"　他のキー やめる";
    const bool listing = view.message.empty();
    const bool banded = listing && !view.rows.empty();
    const HFONT title_font = view.mode || view.failed ? fonts.label_bold : fonts.label;
    const HFONT message_font = view.failed ? fonts.message_bold : fonts.message;
    int width = 0, height = 0, header = 0, key_width = px(10), count_width = 0, block = 0;
    std::vector<int> note_widths;
    if (listing) {
        header = view.title.empty() && view.count.empty() ? 0 : px(28);
        count_width = view.count.empty() ? 0 : width_of(fonts.label, view.count);
        if (header)
            width = px(10) + width_of(title_font, view.title) + (count_width ? px(16) + count_width : 0) + px(10);
        for (const KakiumeCandidateRow& row : view.rows)
            key_width = (std::max)(key_width, width_of(fonts.note, row.key));
        for (const KakiumeCandidateRow& row : view.rows) {
            const int note = row.note.empty() ? 0 : width_of(fonts.note, row.note);
            note_widths.push_back(note);
            const int wanted = px(4) + px(8) + key_width + px(8) + width_of(fonts.body, row.text)
                + (note ? px(18) + note : 0) + px(10) + px(4);
            width = (std::max)(width, wanted);
        }
        width += 2 * border;
        if (banded) width = (std::max)(width, px(190));
        height = 2 * border + header + (view.rows.empty() ? 0 : px(8) + static_cast<int>(view.rows.size()) * px(28));
    } else {
        SelectObject(dc, message_font);
        RECT rect{0, 0, (std::max)(1L, (std::min)(static_cast<LONG>(px(480)), max_width) - px(24) - 2 * border), 0};
        DrawTextW(dc, view.message.c_str(), -1, &rect, DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX);
        block = (std::max)(px(22), static_cast<int>(rect.bottom) + px(4));
        int content = rect.right;
        if (view.question) {
            auto key_box = [&](const std::wstring& name) { return width_of(fonts.key, name) + 2 * px(5) + 2 * border; };
            content = (std::max)(content, key_box(key_enter) + px(4) + key_box(key_yes) + px(4)
                + width_of(fonts.label, space) + width_of(fonts.label_bold, erase) + width_of(fonts.label, other));
        }
        width = content + px(24) + 2 * border;
        if (view.question) width = (std::max)(width, px(190));
        height = 2 * border + px(16) + block + (view.question ? px(26) : 0);
    }
    width = static_cast<int>((std::min)(static_cast<LONG>(width), max_width));
    if (height <= 2 * border || !image.create(SIZE{width, height})) {
        DeleteDC(dc);
        return false;
    }
    const RECT whole{0, 0, width, height};
    const RECT inner{border, border, width - border, height - border};
    const int radius = (std::min)(px(view.style.radius), (std::min)(width, height) / 2);
    // The border's colour everywhere, then the inside: the corners get their shape at the end.
    kakiume_fill(image, whole, 0, colors.border);
    kakiume_fill(image, inner, radius - border, colors.back);
    if (banded && header) {
        const LONG line = border + header - border;
        kakiume_fill(image, inner, radius - border, colors.band, line);
        kakiume_fill(image, RECT{inner.left, line, inner.right, line + border}, 0, colors.border);
    }
    auto row_at = [&](size_t i) {
        const LONG top = border + header + px(4) + static_cast<LONG>(i) * px(28);
        return RECT{border + px(4), top, width - border - px(4), top + px(28)};
    };
    if (view.selected < view.rows.size()) {
        const RECT row = row_at(view.selected);
        kakiume_fill(image, row, px(view.style.row_radius), colors.soft);
        kakiume_fill(image, RECT{row.left, row.top + px(4), row.left + px(3), row.bottom - px(4)}, px(2), colors.accent);
    }
    // The frames of Enter and Y under a question.
    const LONG hint_top = border + px(8) + block + px(4);
    std::vector<std::pair<RECT, const std::wstring*>> frames;
    LONG hint_left = border + px(12);
    if (!listing && view.question) {
        for (const std::wstring* name : {&key_enter, &key_yes}) {
            const LONG top = hint_top + (px(22) - px(19)) / 2;
            const RECT frame{hint_left, top, hint_left + width_of(fonts.key, *name) + 2 * px(5) + 2 * border, top + px(19)};
            kakiume_fill(image, frame, px(view.style.key_radius), colors.border);
            const RECT face{frame.left + border, frame.top + border, frame.right - border, frame.bottom - 2 * border};
            kakiume_fill(image, face, px(view.style.key_radius) - border, colors.key);
            frames.emplace_back(face, name);
            hint_left = frame.right + px(4);
        }
    }

    const HGDIOBJ old_bitmap = SelectObject(dc, image.bitmap);
    SetBkMode(dc, TRANSPARENT);
    auto draw = [dc](HFONT font, COLORREF color, const std::wstring& text, RECT rect, UINT format = DT_LEFT) {
        SelectObject(dc, font);
        SetTextColor(dc, color);
        DrawTextW(dc, text.c_str(), static_cast<int>(text.size()), &rect,
            format | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    };
    if (listing) {
        if (header) {
            const LONG bottom = border + header - (banded ? border : 0);
            const COLORREF color = view.failed ? colors.danger : view.mode ? colors.accent : colors.muted;
            const LONG title_right = width - border - px(10) - (count_width ? count_width + px(16) : 0);
            draw(title_font, color, view.title, RECT{border + px(10), border, title_right, bottom});
            if (count_width)
                draw(fonts.label, colors.muted, view.count,
                    RECT{border + px(10), border, width - border - px(10), bottom}, DT_RIGHT);
        }
        for (size_t i = 0; i < view.rows.size(); ++i) {
            const KakiumeCandidateRow& row = view.rows[i];
            const RECT bounds = row_at(i);
            const bool chosen = i == view.selected;
            const COLORREF muted = chosen ? colors.selected_muted : colors.muted;
            const LONG key_left = bounds.left + px(8), text_left = key_left + key_width + px(8);
            const LONG right = bounds.right - px(10);
            if (!row.key.empty())
                draw(fonts.note, muted, row.key, RECT{key_left, bounds.top, key_left + key_width, bounds.bottom}, DT_CENTER);
            const LONG text_right = right - (note_widths[i] ? note_widths[i] + px(18) : 0);
            draw(fonts.body, chosen ? colors.selected_text : colors.text, row.text,
                RECT{text_left, bounds.top, text_right, bounds.bottom});
            if (note_widths[i])
                draw(fonts.note, muted, row.note, RECT{text_left, bounds.top, right, bounds.bottom}, DT_RIGHT);
        }
    } else {
        SelectObject(dc, message_font);
        SetTextColor(dc, view.failed ? colors.danger : colors.text);
        RECT rect{border + px(12), border + px(8), width - border - px(12), 0};
        RECT measured = rect;
        DrawTextW(dc, view.message.c_str(), -1, &measured, DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX);
        rect.top += (block - (measured.bottom - rect.top)) / 2;
        rect.bottom = border + px(8) + block;
        DrawTextW(dc, view.message.c_str(), -1, &rect, DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX);
        if (view.question) {
            for (const auto& [face, name] : frames) draw(fonts.key, colors.text, *name, face, DT_CENTER);
            LONG left = hint_left;
            auto run = [&](HFONT font, COLORREF color, const std::wstring& text) {
                const int size = width_of(font, text);
                draw(font, color, text, RECT{left, hint_top, (std::min)(left + size, static_cast<LONG>(width - border)), hint_top + px(22)});
                left += size;
            };
            run(fonts.label, colors.muted, space);
            run(fonts.label_bold, colors.danger, erase);
            run(fonts.label, colors.muted, other);
        }
    }
    GdiFlush();
    SelectObject(dc, old_bitmap);
    SelectObject(dc, old_font);
    DeleteDC(dc);
    // GDI leaves the alpha of what it draws at 0: give every pixel the window's shape.
    for (LONG y = 0; y < height; ++y) {
        for (LONG x = 0; x < width; ++x) {
            const double covered = kakiume_round_coverage(x, y, whole, radius);
            DWORD& pixel = image.at(x, y);
            auto scale = [covered](DWORD channel) { return static_cast<DWORD>(channel * covered + 0.5); };
            pixel = covered >= 1 ? pixel | 0xff000000u
                : scale(255) << 24 | scale((pixel >> 16) & 0xff) << 16 | scale((pixel >> 8) & 0xff) << 8 | scale(pixel & 0xff);
        }
    }
    return true;
}

// The room the shadow takes around the window.
inline RECT kakiume_shadow_margins(UINT dpi) {
    auto px = [dpi](int length) { return MulDiv(length, static_cast<int>(dpi), 96); };
    return RECT{px(24), px(16), px(24), px(32)};
}
// The shadow of a window of `box` with corners of `corner`, as CSS `0 8px 24px rgba(0,0,0,.18),
// 0 1px 3px rgba(0,0,0,.12)` draws it, only outside the window itself.
inline bool kakiume_paint_shadow(SIZE box, UINT dpi, KakiumeImage& image, int corner = KakiumeCandidateStyle{}.radius) {
    const RECT margins = kakiume_shadow_margins(dpi);
    if (!image.create(SIZE{box.cx + margins.left + margins.right, box.cy + margins.top + margins.bottom})) return false;
    const double scale = dpi / 96.0;
    const double radius = (std::max)(0.0, (std::min)(corner * scale, (std::min)(box.cx, box.cy) / 2.0));
    const RECT window{margins.left, margins.top, margins.left + box.cx, margins.top + box.cy};
    // The wide shadow: a blurred rectangle is the product of its two blurred sides (its corners'
    // rounding is lost in a blur this wide).
    auto side = [](LONG length, double from, double to, double sigma) {
        std::vector<double> out(length);
        const double unit = sigma * std::sqrt(2.0);
        for (LONG i = 0; i < length; ++i)
            out[i] = 0.5 * (std::erf((i + 0.5 - from) / unit) - std::erf((i + 0.5 - to) / unit));
        return out;
    };
    const std::vector<double> across = side(image.size.cx, window.left, window.right, 12 * scale);
    const std::vector<double> down = side(image.size.cy, window.top + 8 * scale, window.bottom + 8 * scale, 12 * scale);
    // The narrow one: from the distance to the rounded rectangle.
    const double sigma = 1.5 * scale, drop = 1 * scale;
    const double half_width = box.cx / 2.0 - radius, half_height = box.cy / 2.0 - radius;
    const double middle_x = window.left + box.cx / 2.0, middle_y = window.top + drop + box.cy / 2.0;
    for (LONG y = 0; y < image.size.cy; ++y) {
        for (LONG x = 0; x < image.size.cx; ++x) {
            const double inside = kakiume_round_coverage(x, y, window, static_cast<int>(radius + 0.5));
            if (inside >= 1) continue;
            const double dx = std::fabs(x + 0.5 - middle_x) - half_width, dy = std::fabs(y + 0.5 - middle_y) - half_height;
            const double ox = (std::max)(dx, 0.0), oy = (std::max)(dy, 0.0);
            const double distance = std::sqrt(ox * ox + oy * oy) + (std::min)((std::max)(dx, dy), 0.0) - radius;
            const double near_cover = distance > 4 * sigma ? 0 : 0.5 * std::erfc(distance / (sigma * std::sqrt(2.0)));
            const double alpha = 1 - (1 - 0.18 * across[x] * down[y]) * (1 - 0.12 * near_cover);
            image.at(x, y) = static_cast<DWORD>(alpha * (1 - inside) * 255 + 0.5) << 24;
        }
    }
    return true;
}

// Where to put a candidate list of `size` for the text rectangle `anchor`
// (the focused clause): below its left edge, above it when the work area
// ends before the list would, and never outside the work area horizontally.
inline POINT kakiume_candidate_position(RECT anchor, SIZE size, RECT work, int gap) {
    POINT at{anchor.left, anchor.bottom + gap};
    if (at.x + size.cx > work.right) at.x = work.right - size.cx;
    if (at.x < work.left) at.x = work.left;
    if (at.y + size.cy > work.bottom) at.y = anchor.top - gap - size.cy;
    if (at.y < work.top) at.y = (std::max)(work.top, work.bottom - size.cy);
    return at;
}
