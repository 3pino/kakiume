// kakiume-preview: Kakiume's candidate window with the shared theme of now, drawn into a PNG by the code the
// input method's own window is drawn with (candidate_layout.h), and what the window takes from the theme.
#include <windows.h>
#include <objidl.h>
#include <gdiplus.h>

#include <cstdio>
#include <string>
#include <vector>

#include "candidate_layout.h"

namespace {

// Named as it can be run here (core/src/invoked.rs).
std::string usage() {
    const bool pinohub = kakiume_pinohub_commands() != 0;
    const std::string program = pinohub ? "3pino-works kakiume preview" : "kakiume-preview";
    const std::string guide = pinohub ? "3pino-works kakiume guide" : "kakiume-dict guide";
    return "usage: " + program + " [--values] [-o <PNG> [--dark]] [--dark-out <PNG>]\n"
        "  -o <PNG>          draw sample candidate windows with the shared theme\n"
        "  --dark            draw them as in the dark colour scheme\n"
        "  --dark-out <PNG>  also draw them in the dark colour scheme, into this file\n"
        "  --values          print the colour and the theme variable of each part of the window\n"
        "Guide for AI and scripts: " + guide + "\n";
}

// A list with every part a list has (a count, keys, notes, a selected row), a mode's list and a question.
std::vector<KakiumeCandidateView> samples() {
    KakiumeCandidateView list;
    list.title = L"かんじ";
    list.count = L"2/14";
    list.selected = 1;
    const std::pair<const wchar_t*, const wchar_t*> rows[] = {{L"漢字", L""}, {L"感じ", L""}, {L"幹事", L""},
        {L"監事", L""}, {L"かんじ", L""}, {L"カンジ", L""}, {L"ｶﾝｼﾞ", L"半"}, {L"kanji", L"半"},
        {L"ｋａｎｊｉ", L"全"}, {L"完治", L""}};
    for (const auto& [text, note] : rows)
        list.rows.push_back({std::to_wstring((list.rows.size() + 1) % 10), text, note});
    KakiumeCandidateView mode;
    mode.title = L"数式";
    mode.mode = true;
    mode.rows = {{L"1", L"α", L""}, {L"2", L"∝", L""}, {L"3", L"∀", L""}};
    KakiumeCandidateView question;
    question.message = L"直前の学習「天気」を削除しますか？";
    question.question = true;
    return {list, mode, question};
}

// Draws premultiplied `image` over the opaque `canvas`.
void over(std::vector<DWORD>& canvas, LONG width, const KakiumeImage& image, LONG left, LONG top) {
    for (LONG y = 0; y < image.size.cy; ++y) {
        for (LONG x = 0; x < image.size.cx; ++x) {
            const DWORD source = image.at(x, y);
            DWORD& under = canvas[static_cast<size_t>(top + y) * width + left + x];
            const DWORD keep = 255 - (source >> 24);
            DWORD out = 0xff000000u;
            for (int shift : {0, 8, 16})
                out |= (std::min)(DWORD{255}, ((source >> shift) & 0xff) + ((under >> shift) & 0xff) * keep / 255) << shift;
            under = out;
        }
    }
}

bool save_png(const wchar_t* path, std::vector<DWORD>& canvas, LONG width, LONG height) {
    Gdiplus::GdiplusStartupInput input;
    ULONG_PTR token = 0;
    if (Gdiplus::GdiplusStartup(&token, &input, nullptr) != Gdiplus::Ok) return false;
    bool saved = false;
    {
        Gdiplus::Bitmap bitmap(width, height, width * 4, PixelFormat32bppRGB,
            reinterpret_cast<BYTE*>(canvas.data()));
        // GDI+'s PNG encoder.
        const CLSID png = {0x557cf406, 0x1a04, 0x11d3, {0x9a, 0x73, 0x00, 0x00, 0xf8, 0x1e, 0xf3, 0x2e}};
        saved = bitmap.Save(path, &png, nullptr) == Gdiplus::Ok;
    }
    Gdiplus::GdiplusShutdown(token);
    return saved;
}

// The windows side by side with their shadows, on a plain page, at twice their size.
bool draw(const wchar_t* path, bool dark) {
    constexpr UINT kDpi = 192;
    const KakiumeSharedTheme* theme = kakiume_theme_now();
    const KakiumeTheme scheme = dark ? KakiumeTheme::dark : KakiumeTheme::light;
    struct Painted {
        KakiumeImage box, shadow;
    };
    std::vector<KakiumeCandidateView> views = samples();
    std::vector<Painted> painted(views.size());
    KakiumeCandidateFonts fonts;
    LONG width = 0, height = 0;
    bool ready = true;
    for (size_t i = 0; ready && i < views.size(); ++i) {
        views[i].style = kakiume_candidate_style(theme);
        ready = kakiume_candidate_fonts(fonts, kDpi, views[i].style.face)
            && kakiume_paint_candidates(views[i], fonts, kakiume_candidate_colors(scheme, views[i].style), 1920,
                painted[i].box)
            && kakiume_paint_shadow(painted[i].box.size, kDpi, painted[i].shadow, views[i].style.radius);
        if (ready) {
            width += painted[i].shadow.size.cx;
            height = (std::max)(height, painted[i].shadow.size.cy);
        }
    }
    kakiume_destroy_candidate_fonts(fonts);
    if (!ready) return false;
    std::vector<DWORD> canvas(static_cast<size_t>(width) * height, dark ? 0xff1e1e1eu : 0xffffffffu);
    const RECT margins = kakiume_shadow_margins(kDpi);
    LONG left = 0;
    for (const Painted& window : painted) {
        over(canvas, width, window.shadow, left, 0);
        over(canvas, width, window.box, left + margins.left, margins.top);
        left += window.shadow.size.cx;
    }
    return save_png(path, canvas, width, height);
}

} // namespace

int wmain(int argc, wchar_t** argv) {
    const wchar_t* out = nullptr;
    const wchar_t* dark_out = nullptr;
    bool dark = false, values = false;
    for (int i = 1; i < argc; ++i) {
        const std::wstring arg = argv[i];
        if (arg == L"-h" || arg == L"--help") {
            std::fputs(usage().c_str(), stdout);
            return 0;
        }
        if (arg == L"--dark") dark = true;
        else if (arg == L"--values") values = true;
        else if (arg == L"-o" && i + 1 < argc) out = argv[++i];
        else if (arg == L"--dark-out" && i + 1 < argc) dark_out = argv[++i];
        else {
            std::fputs(usage().c_str(), stderr);
            return 2;
        }
    }
    if (!out && !dark_out && !values) {
        std::fputs(usage().c_str(), stderr);
        return 2;
    }
    if (values) {
        const UINT page = GetConsoleOutputCP();
        SetConsoleOutputCP(CP_UTF8);
        std::fputs(kakiume_theme_report(), stdout);
        std::fflush(stdout);
        SetConsoleOutputCP(page);
    }
    for (const auto& [path, as_dark] : {std::pair{out, dark}, std::pair{dark_out, true}}) {
        if (path && !draw(path, as_dark)) {
            std::fwprintf(stderr, L"%ls: cannot be written\n", path);
            return 1;
        }
    }
    return 0;
}
