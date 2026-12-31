// Sizes, pixels and the window lifecycle of the candidate window. With a folder as its argument it
// also writes what the window looks like there (candidates-light.bmp, candidates-dark.bmp), to
// compare with the design's sample, and with a shared theme (candidates-sakura-*.bmp).
#include "../adapters/windows/candidate_window.h"
#include <cassert>
#include <cstdio>
#include <string>
#include <vector>

static std::vector<KakiumeCandidateRow> rows(const std::vector<std::pair<std::wstring, std::wstring>>& entries, bool numbered = true) {
    std::vector<KakiumeCandidateRow> out;
    for (const auto& [text, note] : entries)
        out.push_back({numbered ? std::to_wstring((out.size() + 1) % 10) : L"", text, note});
    return out;
}

static KakiumeCandidateView list(const std::wstring& title, std::vector<KakiumeCandidateRow> entries, size_t selected,
                                 const std::wstring& count = L"") {
    KakiumeCandidateView view;
    view.title = title;
    view.rows = std::move(entries);
    view.selected = selected;
    view.count = count;
    return view;
}

// The scenes of the design's sample.
static std::vector<KakiumeCandidateView> scenes() {
    KakiumeCandidateView typing = list(L"greek_math", rows({{L"σ", L"sigma"}, {L"Σ", L"Sigma"}, {L"∑", L"sum"},
        {L"√", L"sqrt"}, {L"∼", L"sim"}, {L"≃", L"simeq"}, {L"⊂", L"subset"}, {L"⊆", L"subseteq"}, {L"⊃", L"supset"}}, false), 0);
    typing.mode = true;
    KakiumeCandidateView alone;
    alone.title = L"greek_math";
    alone.mode = true;
    KakiumeCandidateView question;
    question.message = L"直前の学習「天気」を削除しますか？";
    question.question = true;
    KakiumeCandidateView error;
    error.message = L"モード「units」の辞書がありません";
    error.failed = true;
    return {
        list(L"かいた", rows({{L"書いた", L""}, {L"描いた", L""}, {L"欠いた", L""}, {L"掻いた", L""}, {L"買いた", L""},
            {L"画いた", L""}, {L"舁いた", L""}, {L"改田", L""}, {L"貝田", L""}, {L"海田", L""}}), 2, L"3/14"),
        list(L"かきうめで", rows({{L"Kakiumeで", L""}, {L"書き梅で", L""}, {L"柿梅で", L""}, {L"夏季梅で", L""},
            {L"かきうめで", L""}, {L"カキウメで", L""}, {L"ｶｷｳﾒで", L"半"}, {L"kakiumede", L"半"}, {L"ｋａｋｉｕｍｅｄｅ", L"全"}}), 0),
        list(L"「", rows({{L"「", L""}, {L"｢", L"半"}, {L"『", L""}, {L"［", L"全"}, {L"[", L"半"}, {L"【", L""}}), 1),
        typing,
        alone,
        question,
        error,
    };
}

// What the core computes of disnans' example theme さくら (core/src/theme_tests.rs).
static KakiumeSharedTheme sakura() {
    auto given = [](uint32_t color) { return KAKIUME_SHARED_COLOR | color; };
    KakiumeSharedTheme theme{};
    theme.light = {given(0xfef4f8), given(0xf4eaee), given(0xd7cacf), given(0x241d20), given(0x645b5f),
        given(0xa73b6d), given(0xf2dae4), 0, given(0xe7dce1)};
    theme.dark = {given(0x21181c), given(0x2e2328), given(0x3e3137), given(0xf1e9ec), given(0xaca1a6),
        given(0xf2a3c1), given(0x463139), 0, given(0x3e3137)};
    theme.radius = 14;
    theme.radius_small = 8;
    theme.font = "";
    return theme;
}

struct Painted {
    KakiumeImage box, shadow;
};

static void paint(const KakiumeCandidateView& view, const KakiumeCandidateFonts& fonts, KakiumeTheme theme, Painted& out) {
    const KakiumeCandidateColors colors = kakiume_candidate_colors(theme, view.style);
    assert(kakiume_paint_candidates(view, fonts, colors, 4000, out.box));
    assert(kakiume_paint_shadow(out.box.size, fonts.dpi, out.shadow, view.style.radius));
}

static std::vector<DWORD> pixels(const KakiumeImage& image) {
    return std::vector<DWORD>(image.pixels, image.pixels + static_cast<size_t>(image.size.cx) * image.size.cy);
}

static DWORD argb(COLORREF color) {
    return 0xff000000u | GetRValue(color) << 16 | GetGValue(color) << 8 | GetBValue(color);
}

// Draws premultiplied `image` over the opaque `canvas`.
static void over(std::vector<DWORD>& canvas, LONG width, const KakiumeImage& image, LONG left, LONG top) {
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

static void write_bmp(const std::wstring& path, const std::vector<DWORD>& canvas, LONG width, LONG height) {
    BITMAPFILEHEADER file{};
    BITMAPINFOHEADER info{};
    file.bfType = 0x4d42;
    file.bfOffBits = sizeof(file) + sizeof(info);
    file.bfSize = file.bfOffBits + static_cast<DWORD>(canvas.size() * sizeof(DWORD));
    info.biSize = sizeof(info);
    info.biWidth = width;
    info.biHeight = -height;
    info.biPlanes = 1;
    info.biBitCount = 32;
    info.biCompression = BI_RGB;
    FILE* out = nullptr;
    assert(!_wfopen_s(&out, path.c_str(), L"wb") && out);
    fwrite(&file, sizeof(file), 1, out);
    fwrite(&info, sizeof(info), 1, out);
    fwrite(canvas.data(), sizeof(DWORD), canvas.size(), out);
    fclose(out);
}

// The scenes side by side, four in a row, on the sample's page.
static void sheet(const std::wstring& path, const KakiumeCandidateFonts& fonts, KakiumeTheme theme,
                  const KakiumeSharedTheme* shared = nullptr) {
    std::vector<KakiumeCandidateView> views = scenes();
    for (KakiumeCandidateView& view : views) view.style = kakiume_candidate_style(shared);
    const LONG cell_width = MulDiv(340, static_cast<int>(fonts.dpi), 96), cell_height = MulDiv(390, static_cast<int>(fonts.dpi), 96);
    const LONG columns = 4, width = cell_width * columns;
    const LONG height = cell_height * static_cast<LONG>((views.size() + columns - 1) / columns);
    std::vector<DWORD> canvas(static_cast<size_t>(width) * height, theme == KakiumeTheme::dark ? 0xff1e1e1eu : 0xffffffffu);
    const RECT margins = kakiume_shadow_margins(fonts.dpi);
    for (size_t i = 0; i < views.size(); ++i) {
        Painted painted;
        paint(views[i], fonts, theme, painted);
        const LONG left = static_cast<LONG>(i % columns) * cell_width, top = static_cast<LONG>(i / columns) * cell_height;
        assert(painted.shadow.size.cx <= cell_width && painted.shadow.size.cy <= cell_height);
        over(canvas, width, painted.shadow, left, top);
        over(canvas, width, painted.box, left + margins.left, top + margins.top);
    }
    write_bmp(path, canvas, width, height);
}

int wmain(int argc, wchar_t** argv) {
    for (UINT dpi : {96u, 144u, 192u}) {
        KakiumeCandidateFonts fonts;
        assert(kakiume_candidate_fonts(fonts, dpi));
        const HFONT body = fonts.body;
        assert(kakiume_candidate_fonts(fonts, dpi) && fonts.body == body); // Made once for a dpi.
        auto px = [dpi](int length) { return MulDiv(length, static_cast<int>(dpi), 96); };
        const int border = (std::max)(1, px(1));
        const KakiumeCandidateColors colors = kakiume_candidate_colors(KakiumeTheme::light);
        for (int count : {1, 3, 10}) {
            std::vector<std::pair<std::wstring, std::wstring>> entries;
            for (int i = 0; i < count; ++i) entries.push_back({L"橋を渡る & 漢字", L""});
            const size_t selected = count > 1 ? 1 : 0;
            Painted painted;
            paint(list(L"はし", rows(entries), selected), fonts, KakiumeTheme::light, painted);
            const KakiumeImage& box = painted.box;
            assert(box.size.cy == 2 * border + px(28) + px(8) + count * px(28));
            assert(box.size.cx >= px(190));
            // Rounded corners, an opaque inside.
            assert(box.at(0, 0) >> 24 == 0);
            assert(box.at(box.size.cx / 2, box.size.cy / 2) >> 24 == 255);
            // The selected row: its left line and soft fill; another row has neither.
            const LONG row = border + px(28) + px(4) + static_cast<LONG>(selected) * px(28) + px(14);
            assert(box.at(border + px(4) + 1, row) == argb(colors.accent));
            assert(box.at(box.size.cx - border - px(6), row) == argb(colors.soft));
            if (count > 1) assert(box.at(box.size.cx - border - px(6), row + px(28)) == argb(colors.back));
            // The shadow lies around the window, not under it.
            const RECT margins = kakiume_shadow_margins(dpi);
            const KakiumeImage& shadow = painted.shadow;
            assert(shadow.size.cx == box.size.cx + margins.left + margins.right);
            assert(shadow.size.cy == box.size.cy + margins.top + margins.bottom);
            assert(shadow.at(margins.left + box.size.cx / 2, margins.top + box.size.cy / 2) == 0);
            assert(shadow.at(margins.left + box.size.cx / 2, margins.top + box.size.cy + px(2)) >> 24 > 16);
            assert(shadow.at(0, 0) >> 24 == 0);
        }
        // What is shown decides the pixels, and nothing else does.
        const std::vector<KakiumeCandidateView> views = scenes();
        Painted first, again, other;
        paint(views[0], fonts, KakiumeTheme::light, first);
        paint(views[0], fonts, KakiumeTheme::light, again);
        paint(views[1], fonts, KakiumeTheme::light, other);
        assert(pixels(first.box) == pixels(again.box));
        assert(pixels(first.box) != pixels(other.box));
        // A theme changes what it gives: colours, corners, the font.
        {
            KakiumeSharedTheme shared = sakura();
            KakiumeCandidateView view = list(L"はし", rows({{L"橋", L""}, {L"箸", L""}}), 1);
            view.style = kakiume_candidate_style(&shared);
            Painted themed;
            paint(view, fonts, KakiumeTheme::light, themed);
            const LONG row = border + px(28) + px(4) + px(28) + px(14);
            assert(themed.box.at(themed.box.size.cx - border - px(6), row) == argb(RGB(0xf2, 0xda, 0xe4)));
            assert(themed.box.at(border + px(4) + 1, row) == argb(RGB(0xa7, 0x3b, 0x6d)));
            // Rounder corners: the design's corner pixel is now outside.
            assert(themed.box.at(px(3), px(3)) >> 24 < 255);
            // The first installed family of the list; a runner may be without the Japanese serif.
            shared.font = "No Such Family,monospace";
            assert(kakiume_candidate_style(&shared).face == L"Consolas");
            shared.font = "No Such Family";
            assert(kakiume_candidate_style(&shared).face.empty());
            assert(kakiume_candidate_colors(KakiumeTheme::light, view.style).danger == colors.danger);
        }
        // A mode's name alone is one frame around it.
        Painted alone;
        paint(views[4], fonts, KakiumeTheme::light, alone);
        assert(alone.box.size.cy == 2 * border + px(28) && alone.box.size.cx < px(190));
        assert(alone.box.at(alone.box.size.cx - border - px(4), alone.box.size.cy / 2) == argb(colors.back));
        // A text wider than the screen is cut short.
        KakiumeImage wide;
        assert(kakiume_paint_candidates(list(L"よ", rows({{std::wstring(500, L'長'), L""}}), 0), fonts, colors, px(400), wide));
        assert(wide.size.cx == px(400));
        KakiumeImage oversized;
        assert(!kakiume_paint_candidates(list(L"x", rows({{std::wstring(1000000, L'x'), L""}}), 0), fonts, colors, px(400), oversized));
        KakiumeImage nothing;
        assert(!kakiume_paint_candidates(KakiumeCandidateView{}, fonts, colors, px(400), nothing));
        kakiume_destroy_candidate_fonts(fonts);
    }
    assert(kakiume_candidate_caption(scenes()[2]) == L"「\r\n  1 「\r\n> 2 ｢  半\r\n  3 『\r\n  4 ［  全\r\n  5 [  半\r\n  6 【");

    // Test lifecycle only: the popups stay hidden and cannot take focus.
    HINSTANCE module = GetModuleHandleW(nullptr);
    KakiumeCandidateWindow window;
    assert(kakiume_candidate_window(window, module));
    assert(!IsWindowVisible(window.list) && !IsWindowVisible(window.shadow));
    assert(GetWindow(window.list, GW_OWNER) == window.shadow);
    const LONG_PTR style = WS_EX_LAYERED | WS_EX_NOACTIVATE;
    assert((GetWindowLongPtrW(window.list, GWL_EXSTYLE) & style) == style);
    assert((GetWindowLongPtrW(window.shadow, GWL_EXSTYLE) & (style | WS_EX_TRANSPARENT)) == (style | WS_EX_TRANSPARENT));
    KakiumeCandidateFonts fonts;
    assert(kakiume_candidate_fonts(fonts, 96));
    KakiumeCandidateFrame frame;
    const std::vector<KakiumeCandidateView> views = scenes();
    for (const KakiumeCandidateView& view : {views[0], views[5]}) {
        assert(kakiume_present_candidates_near(window, fonts, RECT{-30000, -30000, -29990, -29980}, view, frame, false));
        assert(!IsWindowVisible(window.list) && !IsWindowVisible(window.shadow));
        assert(frame.signature.rfind(kakiume_candidate_caption(view), 0) == 0);
        wchar_t caption[512]{};
        GetWindowTextW(window.list, caption, 512);
        assert(kakiume_candidate_caption(view) == caption);
    }
    const HWND list_window = window.list, shadow_window = window.shadow;
    kakiume_destroy_candidate_window(window, module);
    assert(!IsWindow(list_window) && !IsWindow(shadow_window));

    // Placement: under the focused clause, above it near the bottom of the
    // work area, and pulled back inside at the right edge.
    RECT work{0, 0, 1000, 800};
    SIZE size{200, 150};
    POINT at = kakiume_candidate_position(RECT{300, 100, 340, 120}, size, work, 2);
    assert(at.x == 300 && at.y == 122);
    at = kakiume_candidate_position(RECT{300, 700, 340, 720}, size, work, 2);
    assert(at.x == 300 && at.y == 700 - 2 - 150);
    at = kakiume_candidate_position(RECT{950, 100, 990, 120}, size, work, 2);
    assert(at.x == 800 && at.y == 122);
    at = kakiume_candidate_position(RECT{10, 60, 40, 780}, size, work, 2); // Fits neither side.
    assert(at.x == 10 && at.y == 800 - 150);

    if (argc > 1) {
        // Which font this machine draws with.
        KakiumeCandidateFonts drawn;
        assert(kakiume_candidate_fonts(drawn, 144));
        HDC dc = CreateCompatibleDC(nullptr);
        HGDIOBJ old = SelectObject(dc, drawn.body);
        wchar_t face[LF_FACESIZE]{};
        GetTextFaceW(dc, LF_FACESIZE, face);
        SelectObject(dc, old);
        DeleteDC(dc);
        char name[LF_FACESIZE * 3]{};
        WideCharToMultiByte(CP_UTF8, 0, face, -1, name, sizeof(name), nullptr, nullptr);
        std::printf("font: %s\n", name);
        const std::wstring folder = argv[1];
        sheet(folder + L"\\candidates-light.bmp", drawn, KakiumeTheme::light);
        sheet(folder + L"\\candidates-dark.bmp", drawn, KakiumeTheme::dark);
        const KakiumeSharedTheme shared = sakura();
        sheet(folder + L"\\candidates-sakura-light.bmp", drawn, KakiumeTheme::light, &shared);
        sheet(folder + L"\\candidates-sakura-dark.bmp", drawn, KakiumeTheme::dark, &shared);
        kakiume_destroy_candidate_fonts(drawn);
    }
    kakiume_destroy_candidate_fonts(fonts);
    std::puts("PASS: candidate window painting, shadow, placement and hidden popup lifecycle");
}
