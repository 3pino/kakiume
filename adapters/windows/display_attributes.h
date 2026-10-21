#pragma once
#include <windows.h>
#include <msctf.h>
#include "kakiume.h"

// Request native TSF rendering, including in applications which ignore colors.
// Leave crLine unspecified (TF_CT_NONE), so the host can use its text color
// instead of forcing an RGB underline color in dark/high-contrast themes.
inline TF_DISPLAYATTRIBUTE kakiume_display_attribute(const KakiumeStyle& style, bool converting) {
    TF_DISPLAYATTRIBUTE attribute{};
    attribute.bAttr = converting ? TF_ATTR_TARGET_CONVERTED : TF_ATTR_INPUT;
    switch (style.underline) {
    case KAKIUME_UNDERLINE_SOLID: attribute.lsStyle = TF_LS_SOLID; break;
    case KAKIUME_UNDERLINE_DOTTED: attribute.lsStyle = TF_LS_DOT; break;
    case KAKIUME_UNDERLINE_BOLD:
        attribute.lsStyle = TF_LS_SOLID; attribute.fBoldLine = TRUE; break;
    case KAKIUME_UNDERLINE_WAVY: attribute.lsStyle = TF_LS_SQUIGGLE; break;
    case KAKIUME_UNDERLINE_BOLD_WAVY:
        attribute.lsStyle = TF_LS_SQUIGGLE; attribute.fBoldLine = TRUE; break;
    default: attribute.lsStyle = TF_LS_NONE; break;
    }
    auto set_color = [](TF_DA_COLOR& target, uint32_t value) {
        target.type = TF_CT_COLORREF;
        target.cr = RGB((value >> 16) & 255, (value >> 8) & 255, value & 255);
    };
    if (style.has_foreground) set_color(attribute.crText, style.foreground);
    if (style.has_background) set_color(attribute.crBk, style.background);
    return attribute;
}

inline bool kakiume_has_display_style(const KakiumeStyle& style) {
    return style.has_foreground || style.has_background ||
        (style.underline >= KAKIUME_UNDERLINE_SOLID && style.underline <= KAKIUME_UNDERLINE_BOLD_WAVY);
}
