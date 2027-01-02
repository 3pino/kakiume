// kakiume-preview: Kakiume's candidate window with the shared theme of now, drawn into a PNG by the code the
// input method's own window is drawn with (candidate_paint.h), and what the window takes from the theme.
#include "candidate_paint.h"

#include <cstdio>
#include <string>
#include <vector>

using namespace kakiume;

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
std::vector<CandidateView> samples() {
    CandidateView list;
    list.title = "かんじ";
    list.count = "2/14";
    list.selected = 1;
    const std::pair<const char*, const char*> rows[] = {{"漢字", ""}, {"感じ", ""}, {"幹事", ""}, {"監事", ""},
        {"かんじ", ""}, {"カンジ", ""}, {"ｶﾝｼﾞ", "半"}, {"kanji", "半"}, {"ｋａｎｊｉ", "全"}, {"完治", ""}};
    for (const auto& [text, note] : rows)
        list.rows.push_back({std::to_string((list.rows.size() + 1) % 10), text, note});
    CandidateView mode;
    mode.title = "数式";
    mode.mode = true;
    mode.rows = {{"1", "α", ""}, {"2", "∝", ""}, {"3", "∀", ""}};
    CandidateView question;
    question.message = "直前の学習「天気」を削除しますか？";
    question.question = true;
    return {list, mode, question};
}

// The windows side by side with their shadows, on a plain page, at twice their size.
bool draw(const char* path, bool dark) {
    const KakiumeSharedTheme* theme = kakiume_theme_now();
    std::vector<CandidateLayout> layouts;
    int width = 0, height = 0;
    for (CandidateView& view : samples()) {
        view.style = candidate_style(theme);
        const CandidateLayout& layout = layouts.emplace_back(view, 960);
        width += layout.width() + kShadowLeft + kShadowRight;
        height = (std::max)(height, layout.height() + kShadowTop + kShadowBottom);
    }
    constexpr int kScale = 2;
    cairo_surface_t* canvas = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width * kScale, height * kScale);
    cairo_t* cr = cairo_create(canvas);
    const double page = dark ? 0x1e / 255.0 : 1;
    cairo_set_source_rgb(cr, page, page, page);
    cairo_paint(cr);
    cairo_scale(cr, kScale, kScale);
    int left = 0;
    for (const CandidateLayout& layout : layouts) {
        CandidateShadow shadow = candidate_shadow(layout.width(), layout.height(), layout.style().radius);
        cairo_surface_t* image = cairo_image_surface_create_for_data(
            reinterpret_cast<unsigned char*>(shadow.pixels.data()), CAIRO_FORMAT_ARGB32, shadow.width,
            shadow.height, shadow.width * 4);
        cairo_set_source_surface(cr, image, left, 0);
        cairo_paint(cr);
        cairo_surface_destroy(image);
        cairo_save(cr);
        cairo_translate(cr, left + kShadowLeft, kShadowTop);
        layout.paint(cr, dark ? layout.style().dark : layout.style().light);
        cairo_restore(cr);
        left += shadow.width;
    }
    cairo_destroy(cr);
    const cairo_status_t status = cairo_surface_write_to_png(canvas, path);
    cairo_surface_destroy(canvas);
    if (status != CAIRO_STATUS_SUCCESS)
        std::fprintf(stderr, "%s: %s\n", path, cairo_status_to_string(status));
    return status == CAIRO_STATUS_SUCCESS;
}

} // namespace

int main(int argc, char** argv) {
    const char* out = nullptr;
    const char* dark_out = nullptr;
    bool dark = false, values = false;
    for (int i = 1; i < argc; ++i) {
        const std::string arg = argv[i];
        if (arg == "-h" || arg == "--help") {
            std::fputs(usage().c_str(), stdout);
            return 0;
        }
        if (arg == "--dark") dark = true;
        else if (arg == "--values") values = true;
        else if (arg == "-o" && i + 1 < argc) out = argv[++i];
        else if (arg == "--dark-out" && i + 1 < argc) dark_out = argv[++i];
        else {
            std::fputs(usage().c_str(), stderr);
            return 2;
        }
    }
    if (!out && !dark_out && !values) {
        std::fputs(usage().c_str(), stderr);
        return 2;
    }
    if (values) std::fputs(kakiume_theme_report(), stdout);
    if (out && !draw(out, dark)) return 1;
    return !dark_out || draw(dark_out, true) ? 0 : 1;
}
