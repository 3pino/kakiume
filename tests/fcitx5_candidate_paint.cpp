// Sizes and pixels of Kakiume's own candidate window. With a folder as its argument it also writes
// what the window looks like there (candidates-light.png, candidates-dark.png), to compare with the
// design's sample, and with a shared theme (candidates-sakura-*.png).
#include "candidate_paint.h"

#undef NDEBUG
#include <cassert>
#include <cstdio>
#include <string>
#include <vector>

using namespace kakiume;

static std::vector<CandidateRow> rows(const std::vector<std::pair<std::string, std::string>>& entries, bool numbered = true) {
    std::vector<CandidateRow> out;
    for (const auto& [text, note] : entries)
        out.push_back({numbered ? std::to_string((out.size() + 1) % 10) : "", text, note});
    return out;
}

static CandidateView list(const std::string& title, std::vector<CandidateRow> entries, size_t selected,
                          const std::string& count = "") {
    CandidateView view;
    view.title = title;
    view.rows = std::move(entries);
    view.selected = selected;
    view.count = count;
    return view;
}

// The scenes of the design's sample.
static std::vector<CandidateView> scenes() {
    CandidateView typing = list("greek_math", rows({{"σ", "sigma"}, {"Σ", "Sigma"}, {"∑", "sum"}, {"√", "sqrt"},
        {"∼", "sim"}, {"≃", "simeq"}, {"⊂", "subset"}, {"⊆", "subseteq"}, {"⊃", "supset"}}, false), 0);
    typing.mode = true;
    CandidateView alone;
    alone.title = "greek_math";
    alone.mode = true;
    CandidateView question;
    question.message = "直前の学習「天気」を削除しますか？";
    question.question = true;
    CandidateView error;
    error.message = "モード「units」の辞書がありません";
    error.failed = true;
    return {
        list("かいた", rows({{"書いた", ""}, {"描いた", ""}, {"欠いた", ""}, {"掻いた", ""}, {"買いた", ""},
            {"画いた", ""}, {"舁いた", ""}, {"改田", ""}, {"貝田", ""}, {"海田", ""}}), 2, "3/14"),
        list("かきうめで", rows({{"Kakiumeで", ""}, {"書き梅で", ""}, {"柿梅で", ""}, {"夏季梅で", ""},
            {"かきうめで", ""}, {"カキウメで", ""}, {"ｶｷｳﾒで", "半"}, {"kakiumede", "半"}, {"ｋａｋｉｕｍｅｄｅ", "全"}}), 0),
        list("「", rows({{"「", ""}, {"｢", "半"}, {"『", ""}, {"［", "全"}, {"[", "半"}, {"【", ""}}), 1),
        typing,
        alone,
        question,
        error,
    };
}

static uint32_t pixel(cairo_surface_t* image, int x, int y) {
    const unsigned char* data = cairo_image_surface_get_data(image);
    return reinterpret_cast<const uint32_t*>(data + static_cast<size_t>(y) * cairo_image_surface_get_stride(image))[x];
}

// The window painted alone, at `scale`.
static cairo_surface_t* paint(const CandidateLayout& layout, bool dark, double scale = 1) {
    cairo_surface_t* image = cairo_image_surface_create(CAIRO_FORMAT_ARGB32,
        static_cast<int>(layout.width() * scale), static_cast<int>(layout.height() * scale));
    cairo_t* cr = cairo_create(image);
    cairo_scale(cr, scale, scale);
    layout.paint(cr, dark ? layout.style().dark : layout.style().light);
    cairo_destroy(cr);
    cairo_surface_flush(image);
    return image;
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

// The scenes with their shadows, four in a row, on the sample's page at 1.5.
static void sheet(const std::string& path, bool dark, const KakiumeSharedTheme* shared = nullptr) {
    std::vector<CandidateView> views = scenes();
    for (CandidateView& view : views) view.style = candidate_style(shared);
    constexpr int kCellWidth = 340, kCellHeight = 390, kColumns = 4;
    constexpr double kScale = 1.5;
    const int height = kCellHeight * static_cast<int>((views.size() + kColumns - 1) / kColumns);
    cairo_surface_t* canvas = cairo_image_surface_create(CAIRO_FORMAT_ARGB32,
        static_cast<int>(kCellWidth * kColumns * kScale), static_cast<int>(height * kScale));
    cairo_t* cr = cairo_create(canvas);
    const double page = dark ? 0x1e / 255.0 : 1;
    cairo_set_source_rgb(cr, page, page, page);
    cairo_paint(cr);
    cairo_scale(cr, kScale, kScale);
    for (size_t i = 0; i < views.size(); ++i) {
        const CandidateLayout layout(views[i], 960);
        const CandidateShadow shadow = candidate_shadow(layout.width(), layout.height(), layout.style().radius);
        assert(shadow.width <= kCellWidth && shadow.height <= kCellHeight);
        const double left = static_cast<double>(i % kColumns) * kCellWidth;
        const double top = static_cast<double>(i / kColumns) * kCellHeight;
        cairo_surface_t* image = cairo_image_surface_create_for_data(
            reinterpret_cast<unsigned char*>(const_cast<uint32_t*>(shadow.pixels.data())), CAIRO_FORMAT_ARGB32,
            shadow.width, shadow.height, shadow.width * 4);
        cairo_set_source_surface(cr, image, left, top);
        cairo_paint(cr);
        cairo_surface_destroy(image);
        cairo_save(cr);
        cairo_translate(cr, left + kShadowLeft, top + kShadowTop);
        layout.paint(cr, dark ? layout.style().dark : layout.style().light);
        cairo_restore(cr);
    }
    cairo_destroy(cr);
    assert(cairo_surface_write_to_png(canvas, path.c_str()) == CAIRO_STATUS_SUCCESS);
    cairo_surface_destroy(canvas);
}

int main(int argc, char** argv) {
    const CandidateColors colors = candidate_colors(false);
    for (int count : {1, 3, 10}) {
        std::vector<std::pair<std::string, std::string>> entries(count, {"橋を渡る & 漢字", ""});
        const size_t selected = count > 1 ? 1 : 0;
        const CandidateLayout layout(list("はし", rows(entries), selected), 960);
        assert(layout.height() == 2 + 28 + 8 + count * 28);
        assert(layout.width() >= 190);
        cairo_surface_t* image = paint(layout, false);
        assert(pixel(image, 0, 0) >> 24 == 0); // Rounded corners.
        assert(pixel(image, layout.width() / 2, layout.height() / 2) >> 24 == 255);
        // The selected row: its left line and soft fill; another row has neither.
        const int row = layout.row_top(selected) + 14, right = layout.width() - 7;
        assert(pixel(image, 6, row) == (0xff000000u | colors.accent));
        assert(pixel(image, right, row) == (0xff000000u | colors.soft));
        if (count > 1) assert(pixel(image, right, layout.row_top(0) + 14) == (0xff000000u | colors.back));
        cairo_surface_destroy(image);

        // The shadow lies around the window, not under it, and its pieces make up all of it.
        const CandidateShadow shadow = candidate_shadow(layout.width(), layout.height());
        assert(shadow.width == layout.width() + kShadowLeft + kShadowRight);
        assert(shadow.height == layout.height() + kShadowTop + kShadowBottom);
        auto alpha = [&shadow](int x, int y) { return shadow.pixels[static_cast<size_t>(y) * shadow.width + x] >> 24; };
        assert(alpha(kShadowLeft + layout.width() / 2, kShadowTop + layout.height() / 2) == 0);
        assert(alpha(kShadowLeft + layout.width() / 2, kShadowTop + layout.height() + 2) > 16);
        assert(alpha(0, 0) == 0);
        const std::vector<ShadowTile> tiles = shadow_tiles(layout.width(), layout.height());
        std::vector<int> covered(shadow.pixels.size(), 0);
        for (const ShadowTile& tile : tiles)
            for (int y = 0; y < tile.height; ++y)
                for (int x = 0; x < tile.width; ++x)
                    ++covered[static_cast<size_t>(tile.y + y) * shadow.width + tile.x + x];
        for (int y = 0; y < shadow.height; ++y) {
            for (int x = 0; x < shadow.width; ++x) {
                const int times = covered[static_cast<size_t>(y) * shadow.width + x];
                assert(times <= 1);
                if (alpha(x, y)) assert(times == 1);
            }
        }
    }
    const std::vector<CandidateView> views = scenes();
    // A mode's name alone is one frame around it.
    const CandidateLayout alone(views[4], 960);
    assert(alone.height() == 2 + 28 && alone.width() < 190);
    cairo_surface_t* image = paint(alone, false);
    assert(pixel(image, alone.width() - 5, alone.height() / 2) == (0xff000000u | colors.back));
    cairo_surface_destroy(image);
    // A theme changes what it gives: colours, corners, the font.
    {
        const KakiumeSharedTheme shared = sakura();
        CandidateView view = list("はし", rows({{"橋", ""}, {"箸", ""}}), 1);
        view.style = candidate_style(&shared);
        assert(view.style.light.danger == colors.danger);
        const CandidateLayout themed(view, 960);
        cairo_surface_t* painted = paint(themed, false);
        const int row = themed.row_top(1) + 14;
        assert(pixel(painted, themed.width() - 7, row) == (0xff000000u | 0xf2dae4));
        assert(pixel(painted, 6, row) == (0xff000000u | 0xa73b6d));
        assert(pixel(painted, 2, 2) >> 24 < 255); // Rounder corners.
        cairo_surface_destroy(painted);
    }
    // A text wider than the window may be is cut short.
    const CandidateLayout wide(list("よ", rows({{std::string(2000, 'w'), ""}}), 0), 400);
    assert(wide.width() == 400);
    assert(CandidateView{}.empty());
    // A short message stays on one line.
    assert(CandidateLayout(views[5], 960).height() == 2 + 16 + 22 + 26);
    assert(CandidateLayout(views[6], 960).height() == 2 + 16 + 22);

    if (argc > 1) {
        const std::string folder = argv[1];
        sheet(folder + "/candidates-light.png", false);
        sheet(folder + "/candidates-dark.png", true);
        const KakiumeSharedTheme shared = sakura();
        sheet(folder + "/candidates-sakura-light.png", false, &shared);
        sheet(folder + "/candidates-sakura-dark.png", true, &shared);
    }
    std::puts("PASS: candidate window layout, painting and shadow");
}
