#pragma once
#include <cstring>
#include <string>
#include <fcitx/text.h>
#include "kakiume.h"

// Builds the preedit shown in the client. The focused conversion segment
// (a UTF-8 byte range of the preedit) is highlighted; everything is underlined.
// The cursor marks the focused segment so the candidate window follows it.
// fcitx5 text formats carry no colors, so appearance colors are not applied.
static inline fcitx::Text kakiume_preedit_text(const KakiumeResult& result) {
    using fcitx::TextFormatFlag;
    const std::string preedit = result.preedit ? result.preedit : "";
    fcitx::Text text;
    size_t start = result.focus_start, len = result.focus_len;
    if (len == 0 || start > preedit.size() || len > preedit.size() - start) {
        if (!preedit.empty()) text.append(preedit, TextFormatFlag::Underline);
    } else {
        if (start) text.append(preedit.substr(0, start), TextFormatFlag::Underline);
        text.append(preedit.substr(start, len), fcitx::TextFormatFlags(TextFormatFlag::Underline) | TextFormatFlag::HighLight);
        if (start + len < preedit.size()) text.append(preedit.substr(start + len), TextFormatFlag::Underline);
    }
    // Clients place the candidate window at the preedit cursor: put it at the
    // focused clause while converting, at the end while typing.
    bool converting = len != 0 && start <= preedit.size() && len <= preedit.size() - start;
    text.setCursor(static_cast<int>(converting ? start : preedit.size()));
    return text;
}
