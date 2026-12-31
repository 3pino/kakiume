// What Kakiume's own candidate window shows, and how it is painted with cairo and Pango: a header
// (the focused clause's reading, or a mode's name), one page of candidates with the key that picks
// each and a note (半/全 or a reading) beside it, or a message. The same shapes and colours as the
// Windows window (adapters/windows/candidate_layout.h); a shared theme changes colours, the font and
// corners. Lengths are logical pixels.
#pragma once

#include <pango/pangocairo.h>

#include "kakiume.h"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <string>
#include <utility>
#include <vector>

namespace kakiume {

struct CandidateColors { // 0xRRGGBB
    uint32_t back, band, border, text, muted, accent, soft, danger, key;
};
// Kakiume's colours: design-system's tokens at its hue.
inline CandidateColors candidate_colors(bool dark) {
    if (dark)
        return {0x1f1617, 0x2b2122, 0x3a3031, 0xf2e4e5, 0xa79b9c, 0xef869a, 0x442a2f, 0xfb8179, 0x3a3031};
    return {0xfff1f2, 0xf5e7e8, 0xd4c7c8, 0x211819, 0x665a5b, 0x863749, 0xeed7da, 0x972526, 0xe8dadb};
}

// How the window looks: as designed, unless a theme says otherwise.
struct CandidateStyle {
    CandidateColors light = candidate_colors(false), dark = candidate_colors(true);
    std::string font; // family names, comma-separated; "": the desktop's standard
    int radius = 8, row_radius = 4, key_radius = 6;
};
// `theme` (kakiume_shared_theme) over the design; null: the design.
inline CandidateStyle candidate_style(const KakiumeSharedTheme* theme) {
    CandidateStyle style;
    if (!theme) return style;
    auto take = [](uint32_t& color, uint32_t given) {
        if (given & KAKIUME_SHARED_COLOR) color = given & 0xffffff;
    };
    auto colors = [&take](CandidateColors& out, const KakiumeSharedColors& in) {
        take(out.back, in.back);
        take(out.band, in.band);
        take(out.border, in.border);
        take(out.text, in.text);
        take(out.muted, in.muted);
        take(out.accent, in.accent);
        take(out.soft, in.soft);
        take(out.danger, in.danger);
        take(out.key, in.key);
    };
    colors(style.light, theme->light);
    colors(style.dark, theme->dark);
    if (theme->font) style.font = theme->font;
    if (theme->radius >= 0) style.radius = theme->radius;
    if (theme->radius_small >= 0) style.row_radius = style.key_radius = theme->radius_small;
    return style;
}

struct CandidateRow {
    std::string key, text, note;
};
struct CandidateView {
    std::string title; // header: the focused clause's reading, or a mode's name
    std::string count; // "11/14"; empty when one page holds every candidate
    std::vector<CandidateRow> rows; // one page
    size_t selected = 0;
    std::string message;   // a question, or why a mode could not be entered
    bool mode = false;     // the title is a mode's name
    bool failed = false;   // the title or the message says that a mode could not be entered
    bool question = false; // the message is answered with Enter / Y (delete) or another key
    CandidateStyle style;
    bool empty() const { return title.empty() && rows.empty() && message.empty(); }
};

namespace paint_detail {

inline void source(cairo_t* cr, uint32_t color) {
    cairo_set_source_rgb(cr, ((color >> 16) & 0xff) / 255.0, ((color >> 8) & 0xff) / 255.0, (color & 0xff) / 255.0);
}
inline void rounded(cairo_t* cr, double x, double y, double width, double height, double radius) {
    constexpr double kQuarter = 1.5707963267948966;
    radius = (std::max)(0.0, (std::min)(radius, (std::min)(width, height) / 2));
    cairo_new_sub_path(cr);
    cairo_arc(cr, x + width - radius, y + radius, radius, -kQuarter, 0);
    cairo_arc(cr, x + width - radius, y + height - radius, radius, 0, kQuarter);
    cairo_arc(cr, x + radius, y + height - radius, radius, kQuarter, 2 * kQuarter);
    cairo_arc(cr, x + radius, y + radius, radius, 2 * kQuarter, 3 * kQuarter);
    cairo_close_path(cr);
}
inline void fill_rounded(cairo_t* cr, double x, double y, double width, double height, double radius, uint32_t color) {
    source(cr, color);
    rounded(cr, x, y, width, height, radius);
    cairo_fill(cr);
}

struct Font {
    int size;
    bool bold = false;
    bool monospace = false;
};
constexpr Font kBody{14}, kLabel{12}, kLabelBold{12, true}, kNote{11}, kMessage{13}, kMessageBold{13, true},
    kKey{11, false, true};

// One Pango layout in the theme's font (`family`) or the desktop's standard one; Japanese glyph shapes
// whatever the locale.
class Text {
public:
    Text(cairo_t* cr, const Font& font, const std::string& text, const std::string& family = {})
        : layout_(pango_cairo_create_layout(cr)), size_(font.size) {
        PangoContext* context = pango_layout_get_context(layout_);
        pango_context_set_language(context, pango_language_from_string("ja"));
        // Grey antialiasing (the window has transparency), and widths which do not change with the
        // scale: the window is measured once and painted at any scale.
        cairo_font_options_t* options = cairo_font_options_create();
        cairo_font_options_set_antialias(options, CAIRO_ANTIALIAS_GRAY);
        cairo_font_options_set_hint_metrics(options, CAIRO_HINT_METRICS_OFF);
        pango_cairo_context_set_font_options(context, options);
        cairo_font_options_destroy(options);
        pango_context_set_round_glyph_positions(context, FALSE);
        pango_layout_context_changed(layout_);
        PangoFontDescription* description = pango_font_description_new();
        pango_font_description_set_family(description,
            font.monospace ? "monospace" : family.empty() ? "sans-serif" : family.c_str());
        pango_font_description_set_absolute_size(description, font.size * PANGO_SCALE);
        pango_font_description_set_weight(description, font.bold ? PANGO_WEIGHT_BOLD : PANGO_WEIGHT_NORMAL);
        pango_layout_set_font_description(layout_, description);
        pango_font_description_free(description);
        pango_layout_set_text(layout_, text.c_str(), static_cast<int>(text.size()));
    }
    Text(const Text&) = delete;
    Text& operator=(const Text&) = delete;
    ~Text() { g_object_unref(layout_); }
    // Lines no wider than `width`.
    void wrap(int width) {
        pango_layout_set_width(layout_, (std::max)(1, width) * PANGO_SCALE);
        pango_layout_set_wrap(layout_, PANGO_WRAP_WORD_CHAR);
    }
    // One line, cut short at `width`.
    void cut(int width) {
        pango_layout_set_width(layout_, (std::max)(0, width) * PANGO_SCALE);
        pango_layout_set_ellipsize(layout_, PANGO_ELLIPSIZE_END);
    }
    std::pair<int, int> size() const {
        int width = 0, height = 0;
        pango_layout_get_pixel_size(layout_, &width, &height);
        return {width, height};
    }
    // Draws one line in the middle of the box's height. Every line of a size sits on the same
    // baseline, whichever fonts its characters come from: the middle of a kanji is 0.37 em above it.
    void draw(cairo_t* cr, uint32_t color, double x, double top, double height) const {
        source(cr, color);
        const double baseline = std::round(top + height / 2 + 0.37 * size_);
        cairo_move_to(cr, x, baseline - static_cast<double>(pango_layout_get_baseline(layout_)) / PANGO_SCALE);
        pango_cairo_show_layout(cr, layout_);
    }
    // Draws wrapped lines, the whole of them in the middle of the box's height.
    void draw_lines(cairo_t* cr, uint32_t color, double x, double top, double height) const {
        source(cr, color);
        cairo_move_to(cr, x, top + std::floor((height - size().second) / 2));
        pango_cairo_show_layout(cr, layout_);
    }

private:
    PangoLayout* layout_;
    int size_;
};

} // namespace paint_detail

// The window's size for a view, and its painting. A window wider than `max_width` cuts its texts short.
class CandidateLayout {
public:
    static constexpr int kBorder = 1, kHeader = 28, kRow = 28;

    CandidateLayout(const CandidateView& view, int max_width) : view_(view) {
        using namespace paint_detail;
        // A scratch surface to measure text with.
        cairo_surface_t* surface = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, 1, 1);
        cairo_t* cr = cairo_create(surface);
        auto width_of = [this, cr](const Font& font, const std::string& text) {
            return Text(cr, font, text, view_.style.font).size().first;
        };
        if (listing()) {
            header_ = view_.title.empty() && view_.count.empty() ? 0 : kHeader;
            count_width_ = view_.count.empty() ? 0 : width_of(kLabel, view_.count);
            if (header_)
                width_ = 10 + width_of(title_font(), view_.title) + (count_width_ ? 16 + count_width_ : 0) + 10;
            key_width_ = 10;
            for (const CandidateRow& row : view_.rows) key_width_ = (std::max)(key_width_, width_of(kNote, row.key));
            for (const CandidateRow& row : view_.rows) {
                const int note = row.note.empty() ? 0 : width_of(kNote, row.note);
                note_widths_.push_back(note);
                width_ = (std::max)(width_, 4 + 8 + key_width_ + 8 + width_of(kBody, row.text) + (note ? 18 + note : 0) + 10 + 4);
            }
            width_ += 2 * kBorder;
            if (banded()) width_ = (std::max)(width_, 190);
            height_ = 2 * kBorder + header_ + (view_.rows.empty() ? 0 : 8 + static_cast<int>(view_.rows.size()) * kRow);
        } else {
            Text message(cr, message_font(), view_.message, view_.style.font);
            message.wrap((std::min)(480, max_width) - 24 - 2 * kBorder);
            const auto [width, height] = message.size();
            block_ = (std::max)(22, height); // one line takes 22, the sample's line height
            int content = width;
            if (view_.question) {
                auto key_box = [&](const char* name) { return width_of(kKey, name) + 2 * 5 + 2 * kBorder; };
                content = (std::max)(content, key_box("Enter") + 4 + key_box("Y") + 4 + width_of(kLabel, " ")
                    + width_of(kLabelBold, "削除") + width_of(kLabel, "　他のキー やめる"));
            }
            width_ = content + 1 + 24 + 2 * kBorder; // 1: what a rounded width may miss
            if (view_.question) width_ = (std::max)(width_, 190);
            height_ = 2 * kBorder + 16 + block_ + (view_.question ? 26 : 0);
        }
        width_ = (std::min)(width_, max_width);
        cairo_destroy(cr);
        cairo_surface_destroy(surface);
    }

    int width() const { return width_; }
    int height() const { return height_; }
    const CandidateStyle& style() const { return view_.style; }
    // The top of the row of the candidate at `index` of the page.
    int row_top(size_t index) const { return kBorder + header_ + 4 + static_cast<int>(index) * kRow; }

    // Paints at the origin of `cr`, which is clear; a scale set on `cr` scales the window.
    void paint(cairo_t* cr, const CandidateColors& colors) const {
        using namespace paint_detail;
        const double inner_width = width_ - 2 * kBorder, inner_height = height_ - 2 * kBorder;
        fill_rounded(cr, 0, 0, width_, height_, view_.style.radius, colors.border);
        fill_rounded(cr, kBorder, kBorder, inner_width, inner_height, view_.style.radius - kBorder, colors.back);
        if (listing()) paint_list(cr, colors);
        else paint_message(cr, colors);
    }

private:
    bool listing() const { return view_.message.empty(); }
    bool banded() const { return listing() && !view_.rows.empty(); }
    paint_detail::Font title_font() const {
        return view_.mode || view_.failed ? paint_detail::kLabelBold : paint_detail::kLabel;
    }
    paint_detail::Font message_font() const {
        return view_.failed ? paint_detail::kMessageBold : paint_detail::kMessage;
    }

    void paint_list(cairo_t* cr, const CandidateColors& colors) const {
        using namespace paint_detail;
        const double inner_width = width_ - 2 * kBorder, inner_height = height_ - 2 * kBorder;
        if (header_) {
            const int bottom = kBorder + header_ - (banded() ? kBorder : 0);
            if (banded()) {
                cairo_save(cr);
                rounded(cr, kBorder, kBorder, inner_width, inner_height, view_.style.radius - kBorder);
                cairo_clip(cr);
                source(cr, colors.band);
                cairo_rectangle(cr, kBorder, kBorder, inner_width, bottom - kBorder);
                cairo_fill(cr);
                source(cr, colors.border);
                cairo_rectangle(cr, kBorder, bottom, inner_width, kBorder);
                cairo_fill(cr);
                cairo_restore(cr);
            }
            Text title(cr, title_font(), view_.title, view_.style.font);
            title.cut(width_ - 2 * (kBorder + 10) - (count_width_ ? count_width_ + 16 : 0));
            title.draw(cr, view_.failed ? colors.danger : view_.mode ? colors.accent : colors.muted,
                kBorder + 10, kBorder, bottom - kBorder);
            if (count_width_)
                Text(cr, kLabel, view_.count, view_.style.font).draw(cr, colors.muted,
                    width_ - kBorder - 10 - count_width_, kBorder, bottom - kBorder);
        }
        for (size_t i = 0; i < view_.rows.size(); ++i) {
            const CandidateRow& row = view_.rows[i];
            const int top = row_top(i), left = kBorder + 4, right = width_ - kBorder - 4;
            if (i == view_.selected) {
                fill_rounded(cr, left, top, right - left, kRow, view_.style.row_radius, colors.soft);
                fill_rounded(cr, left, top + 4, 3, kRow - 8, 1.5, colors.accent);
            }
            if (!row.key.empty()) {
                Text key(cr, kNote, row.key, view_.style.font);
                key.draw(cr, colors.muted, left + 8 + std::floor((key_width_ - key.size().first) / 2.0), top, kRow);
            }
            const int text_left = left + 8 + key_width_ + 8;
            Text text(cr, kBody, row.text, view_.style.font);
            text.cut(right - 10 - (note_widths_[i] ? note_widths_[i] + 18 : 0) - text_left);
            text.draw(cr, colors.text, text_left, top, kRow);
            if (note_widths_[i])
                Text(cr, kNote, row.note, view_.style.font)
                    .draw(cr, colors.muted, right - 10 - note_widths_[i], top, kRow);
        }
    }

    void paint_message(cairo_t* cr, const CandidateColors& colors) const {
        using namespace paint_detail;
        Text message(cr, message_font(), view_.message, view_.style.font);
        message.wrap(width_ - 24 - 2 * kBorder);
        message.draw_lines(cr, view_.failed ? colors.danger : colors.text, kBorder + 12, kBorder + 8, block_);
        if (!view_.question) return;
        const int top = kBorder + 8 + block_ + 4;
        double left = kBorder + 12;
        for (const char* name : {"Enter", "Y"}) {
            Text key(cr, kKey, name);
            const double width = key.size().first + 2 * 5 + 2 * kBorder, key_top = top + 1;
            fill_rounded(cr, left, key_top, width, 19, view_.style.key_radius, colors.border);
            fill_rounded(cr, left + kBorder, key_top + kBorder, width - 2 * kBorder, 19 - 3 * kBorder,
                view_.style.key_radius - kBorder, colors.key);
            key.draw(cr, colors.text, left + 5 + kBorder, key_top + kBorder, 19 - 3 * kBorder);
            left += width + 4;
        }
        auto run = [&](const Font& font, uint32_t color, const std::string& text) {
            Text part(cr, font, text, view_.style.font);
            part.draw(cr, color, left, top, 22);
            left += part.size().first;
        };
        run(kLabel, colors.muted, " ");
        run(kLabelBold, colors.danger, "削除");
        run(kLabel, colors.muted, "　他のキー やめる");
    }

    CandidateView view_;
    int width_ = 0, height_ = 0, header_ = 0, key_width_ = 0, count_width_ = 0, block_ = 0;
    std::vector<int> note_widths_;
};

// The room the shadow takes around the window.
constexpr int kShadowLeft = 24, kShadowTop = 16, kShadowRight = 24, kShadowBottom = 32;

// The shadow of a window of `width` x `height` with corners of `corner`, as CSS `0 8px 24px rgba(0,0,0,.18),
// 0 1px 3px rgba(0,0,0,.12)` draws it, only outside the window: premultiplied ARGB, the window at
// (kShadowLeft, kShadowTop).
struct CandidateShadow {
    int width = 0, height = 0;
    std::vector<uint32_t> pixels;
};
inline CandidateShadow candidate_shadow(int width, int height, int corner = CandidateStyle{}.radius) {
    CandidateShadow shadow;
    shadow.width = width + kShadowLeft + kShadowRight;
    shadow.height = height + kShadowTop + kShadowBottom;
    shadow.pixels.assign(static_cast<size_t>(shadow.width) * shadow.height, 0);
    const double radius = (std::max)(0, (std::min)(corner, (std::min)(width, height) / 2));
    const double left = kShadowLeft, top = kShadowTop, right = left + width, bottom = top + height;
    // The wide shadow: a blurred rectangle is the product of its two blurred sides (its corners'
    // rounding is lost in a blur this wide).
    auto side = [](int length, double from, double to, double sigma) {
        std::vector<double> out(length);
        const double unit = sigma * std::sqrt(2.0);
        for (int i = 0; i < length; ++i)
            out[i] = 0.5 * (std::erf((i + 0.5 - from) / unit) - std::erf((i + 0.5 - to) / unit));
        return out;
    };
    const std::vector<double> across = side(shadow.width, left, right, 12);
    const std::vector<double> down = side(shadow.height, top + 8, bottom + 8, 12);
    // The narrow one: from the distance to the rounded rectangle.
    const double sigma = 1.5, drop = 1;
    const double half_width = width / 2.0 - radius, half_height = height / 2.0 - radius;
    // The signed distance from a point to the rounded rectangle moved down by `moved`.
    auto distance = [&](double x, double y, double moved) {
        const double dx = std::fabs(x - (left + width / 2.0)) - half_width;
        const double dy = std::fabs(y - (top + moved + height / 2.0)) - half_height;
        const double ox = (std::max)(dx, 0.0), oy = (std::max)(dy, 0.0);
        return std::sqrt(ox * ox + oy * oy) + (std::min)((std::max)(dx, dy), 0.0) - radius;
    };
    for (int y = 0; y < shadow.height; ++y) {
        for (int x = 0; x < shadow.width; ++x) {
            const double inside = (std::min)(1.0, (std::max)(0.0, 0.5 - distance(x + 0.5, y + 0.5, 0)));
            if (inside >= 1) continue;
            const double near_distance = distance(x + 0.5, y + 0.5, drop);
            const double near_cover = near_distance > 4 * sigma ? 0 : 0.5 * std::erfc(near_distance / (sigma * std::sqrt(2.0)));
            const double alpha = 1 - (1 - 0.18 * across[x] * down[y]) * (1 - 0.12 * near_cover);
            shadow.pixels[static_cast<size_t>(y) * shadow.width + x] = static_cast<uint32_t>(alpha * (1 - inside) * 255 + 0.5) << 24;
        }
    }
    return shadow;
}

// KWin takes a shadow as eight pieces around the window, named as its protocol names them.
enum ShadowPart { kLeft, kTopLeft, kTop, kTopRight, kRight, kBottomRight, kBottom, kBottomLeft, kShadowParts };
struct ShadowTile {
    int x = 0, y = 0, width = 0, height = 0; // in the shadow's picture; empty tiles are not attached
};
// The pieces for a window of `width` x `height`: corners reach into the window as far as its half,
// and the edges are what lies between them, so no piece is stretched.
inline std::vector<ShadowTile> shadow_tiles(int width, int height) {
    const int cx = (std::min)(32, width / 2), cy = (std::min)(32, height / 2);
    std::vector<ShadowTile> tiles(kShadowParts);
    tiles[kTopLeft] = {0, 0, kShadowLeft + cx, kShadowTop + cy};
    tiles[kTop] = {kShadowLeft + cx, 0, width - 2 * cx, kShadowTop};
    tiles[kTopRight] = {kShadowLeft + width - cx, 0, cx + kShadowRight, kShadowTop + cy};
    tiles[kRight] = {kShadowLeft + width, kShadowTop + cy, kShadowRight, height - 2 * cy};
    tiles[kBottomRight] = {kShadowLeft + width - cx, kShadowTop + height - cy, cx + kShadowRight, cy + kShadowBottom};
    tiles[kBottom] = {kShadowLeft + cx, kShadowTop + height, width - 2 * cx, kShadowBottom};
    tiles[kBottomLeft] = {0, kShadowTop + height - cy, kShadowLeft + cx, cy + kShadowBottom};
    tiles[kLeft] = {0, kShadowTop + cy, kShadowLeft, height - 2 * cy};
    return tiles;
}

} // namespace kakiume
