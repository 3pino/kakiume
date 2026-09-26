#include "kakiume.h"

#include <cassert>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>

int main() {
    // Do not depend on the developer's ~/.kakiume/settings.lua.
    auto dir = std::filesystem::temp_directory_path() / "kakiume-ffi-smoke-settings";
    std::filesystem::create_directories(dir);
    std::ofstream(dir / "defaults.lua") << "return {}";
    auto defaults = (dir / "defaults.lua").u8string();
    KakiumeContext *context = kakiume_context_create_with_settings(defaults.c_str());
    assert(context);
    for (char ch : std::string("konnnichiha")) {
        KakiumeKeyEvent event{KAKIUME_TEXT, static_cast<uint32_t>(ch), 0};
        KakiumeResult *result = kakiume_handle_key(context, &event);
        assert(result && result->status == 0 && result->consumed == 1);
        kakiume_result_destroy(result);
    }
    KakiumeKeyEvent enter{KAKIUME_ENTER, 0, 0};
    KakiumeResult *result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->preedit, "") == 0);
    assert(std::strcmp(result->commit, "こんにちは") == 0);
    kakiume_result_destroy(result);
    int position = 0;
    for (char ch : std::string("kka")) {
        KakiumeKeyEvent down{KAKIUME_KEY_DOWN, static_cast<uint32_t>(ch - 'a' + 'A'), 0};
        result = kakiume_handle_key(context, &down);
        assert(result && result->consumed);
        if (position == 1) assert(std::strcmp(result->preedit, "っk") == 0);
        if (position == 2) assert(std::strcmp(result->preedit, "っか") == 0);
        ++position;
        kakiume_result_destroy(result);
    }
    KakiumeKeyEvent minus{KAKIUME_KEY_DOWN, '-', 0};
    result = kakiume_handle_key(context, &minus);
    assert(result && std::strcmp(result->preedit, "っかー") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "っかー") == 0);
    kakiume_result_destroy(result);
    position = 0;
    for (char ch : std::string("nka")) {
        KakiumeKeyEvent down{KAKIUME_KEY_DOWN, static_cast<uint32_t>(ch - 'a' + 'A'), 0};
        result = kakiume_handle_key(context, &down);
        assert(result && result->consumed);
        if (position == 1) assert(std::strcmp(result->preedit, "んk") == 0);
        if (position == 2) assert(std::strcmp(result->preedit, "んか") == 0);
        ++position;
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "んか") == 0);
    kakiume_result_destroy(result);
    position = 0;
    for (char ch : std::string("nna")) {
        KakiumeKeyEvent down{KAKIUME_KEY_DOWN, static_cast<uint32_t>(ch - 'a' + 'A'), 0};
        result = kakiume_handle_key(context, &down);
        assert(result && result->consumed);
        if (position == 1) assert(std::strcmp(result->preedit, "ん") == 0);
        if (position == 2) assert(std::strcmp(result->preedit, "んあ") == 0);
        ++position;
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "んあ") == 0);
    kakiume_result_destroy(result);
    kakiume_context_destroy(context);

    std::ofstream(dir / "settings.lua") << "return { romaji = 'romaji.lua' }";
    std::ofstream(dir / "romaji.lua") << "return { romaji = { ka = 'カ', l = 'ー', nk = {'ン', 'k'}, ['.'] = '。', ['Space+E'] = 'き', ['Ctrl+J'] = 'じ' } }";
    auto path = (dir / "settings.lua").u8string();
    context = kakiume_context_create_with_settings(path.c_str());
    assert(context && std::strlen(kakiume_last_error()) == 0);
    for (char ch : std::string("ka")) {
        KakiumeKeyEvent key{KAKIUME_TEXT, static_cast<uint32_t>(ch), 0};
        result = kakiume_handle_key(context, &key);
        assert(result);
        if (ch == 'a') assert(std::strcmp(result->preedit, "カ") == 0);
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "カ") == 0);
    kakiume_result_destroy(result);
    for (char ch : std::string("la")) {
        KakiumeKeyEvent key{KAKIUME_KEY_DOWN, static_cast<uint32_t>(ch - 'a' + 'A'), 0};
        result = kakiume_handle_key(context, &key);
        assert(result && result->consumed);
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "ーあ") == 0);
    kakiume_result_destroy(result);
    for (char ch : std::string("nka")) {
        KakiumeKeyEvent key{KAKIUME_TEXT, static_cast<uint32_t>(ch), 0};
        result = kakiume_handle_key(context, &key);
        assert(result && result->consumed);
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "ンカ") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent period{KAKIUME_KEY_DOWN, '.', 0};
    assert(kakiume_would_consume(context, &period));
    result = kakiume_handle_key(context, &period);
    assert(result && std::strcmp(result->preedit, "。") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "。") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent ctrl_j{KAKIUME_KEY_DOWN, 'J', KAKIUME_MOD_CTRL};
    assert(kakiume_would_consume(context, &ctrl_j) == 1);
    result = kakiume_handle_key(context, &ctrl_j);
    assert(result && std::strcmp(result->preedit, "じ") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent space{KAKIUME_KEY_DOWN, ' ', 0};
    KakiumeKeyEvent e{KAKIUME_KEY_DOWN, 'E', 0};
    KakiumeKeyEvent space_up{KAKIUME_KEY_UP, ' ', 0};
    assert(kakiume_would_consume(context, &space) == 1);
    result = kakiume_handle_key(context, &space);
    assert(result && std::strcmp(result->preedit, "じ") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &e);
    assert(result && std::strcmp(result->preedit, "じき") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &space_up);
    assert(result && std::strcmp(result->commit, "") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "じき") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &space);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &space_up);
    assert(result && std::strcmp(result->commit, " ") == 0);
    kakiume_result_destroy(result);
    kakiume_context_destroy(context);
    path = (dir / "missing.lua").u8string();
    assert(kakiume_context_create_with_settings(path.c_str()) == nullptr);
    assert(std::strstr(kakiume_last_error(), "missing.lua"));
    std::filesystem::remove_all(dir);
}
