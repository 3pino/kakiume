#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include "../adapters/windows/display_attributes.h"
#include <cassert>
#include <cstdio>
#include <initializer_list>

int main() {
    const struct { uint8_t underline; TF_DA_LINESTYLE line; BOOL bold; } cases[] = {
        {KAKIUME_UNDERLINE_NONE, TF_LS_NONE, FALSE},
        {KAKIUME_UNDERLINE_SOLID, TF_LS_SOLID, FALSE},
        {KAKIUME_UNDERLINE_DOTTED, TF_LS_DOT, FALSE},
        {KAKIUME_UNDERLINE_BOLD, TF_LS_SOLID, TRUE},
        {KAKIUME_UNDERLINE_WAVY, TF_LS_SQUIGGLE, FALSE},
        {KAKIUME_UNDERLINE_BOLD_WAVY, TF_LS_SQUIGGLE, TRUE},
    };
    for (auto spec : cases) {
        KakiumeStyle style{};
        style.underline = spec.underline;
        for (bool converting : {false, true}) {
            auto attr = kakiume_display_attribute(style, converting);
            assert(attr.lsStyle == spec.line && attr.fBoldLine == spec.bold);
            assert(attr.crText.type == TF_CT_NONE && attr.crBk.type == TF_CT_NONE);
            assert(attr.crLine.type == TF_CT_NONE);
            assert(attr.bAttr == (converting ? TF_ATTR_TARGET_CONVERTED : TF_ATTR_INPUT));
            assert(kakiume_has_display_style(style) == (spec.underline != KAKIUME_UNDERLINE_NONE));
        }
        style.foreground = 0x123456; style.has_foreground = 1;
        style.background = 0xabcdef; style.has_background = 1;
        auto attr = kakiume_display_attribute(style, false);
        assert(attr.crText.type == TF_CT_COLORREF && attr.crText.cr == RGB(0x12, 0x34, 0x56));
        assert(attr.crBk.type == TF_CT_COLORREF && attr.crBk.cr == RGB(0xab, 0xcd, 0xef));
        assert(attr.lsStyle == spec.line && attr.fBoldLine == spec.bold);
        assert(kakiume_has_display_style(style));
    }
    KakiumeStyle invalid{}; invalid.underline = 255;
    assert(!kakiume_has_display_style(invalid));
    assert(kakiume_display_attribute(invalid, false).lsStyle == TF_LS_NONE);
    std::puts("PASS: five TSF underline styles, explicit none, colors, underline-only attributes");
}
