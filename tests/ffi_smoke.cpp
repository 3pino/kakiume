#include "kakiume.h"

#include <cassert>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <initializer_list>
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
    KakiumeKeyEvent enter{KAKIUME_KEY_DOWN, KAKIUME_KEY_ENTER, 0};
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
    for (char ch : std::string("!?")) {
        KakiumeKeyEvent symbol{KAKIUME_KEY_DOWN, static_cast<uint32_t>(ch), KAKIUME_MOD_SHIFT};
        result = kakiume_handle_key(context, &symbol);
        assert(result && result->consumed);
        kakiume_result_destroy(result);
    }
    KakiumeKeyEvent symbol_space{KAKIUME_KEY_DOWN, ' ', 0};
    result = kakiume_handle_key(context, &symbol_space);
    assert(result && result->candidate_count >= 2);
    assert(std::strcmp(result->candidates[0], "！？") == 0);
    assert(std::strcmp(result->candidates[1], "⁉") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &symbol_space);
    assert(result && std::strcmp(result->preedit, "⁉") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "⁉") == 0);
    kakiume_result_destroy(result);
    for (char ch : std::string("[]")) {
        KakiumeKeyEvent symbol{KAKIUME_KEY_DOWN, static_cast<uint32_t>(ch), 0};
        result = kakiume_handle_key(context, &symbol);
        assert(result && result->consumed);
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &symbol_space);
    assert(result && result->candidate_count == 8);
    assert(std::strcmp(result->candidates[0], "「」") == 0);
    assert(std::strcmp(result->candidates[4], "【】") == 0);
    kakiume_result_destroy(result);
    kakiume_context_destroy(context);

    std::ofstream(dir / "settings.lua") << "return { romaji = 'romaji.lua' }";
    std::ofstream(dir / "romaji.lua") << "return { romaji = { KA = 'カ', W = 'す', [\"W>N\"] = 'ず', L = 'ー', NK = {'ン', 'k'}, [\"Period\"] = '。', [\"Space+E\"] = 'き', [\"Space+W\"] = 'わ', [\"Ctrl+J\"] = 'じ', [\"S+N+D\"] = 'ざ', [\"S>N\"] = 'じ', [\"S>N>C\"] = 'じゃ' } }";
    auto path = (dir / "settings.lua").u8string();
    context = kakiume_context_create_with_settings(path.c_str());
    assert(context && std::strlen(kakiume_last_error()) == 0);
    KakiumeKeyEvent w_held{KAKIUME_KEY_DOWN, 'W', 0};
    KakiumeKeyEvent w_released{KAKIUME_KEY_UP, 'W', 0};
    KakiumeKeyEvent n_chord{KAKIUME_KEY_DOWN, 'N', 0};
    result = kakiume_handle_key(context, &w_held);
    assert(result && result->consumed && !*result->preedit && !*result->commit);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &w_released);
    assert(result && std::strcmp(result->preedit, "す") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "す") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &w_held);
    assert(result && !*result->preedit);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &n_chord);
    assert(result && std::strcmp(result->preedit, "ず") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &w_released);
    assert(result && std::strcmp(result->preedit, "ず") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "ず") == 0);
    kakiume_result_destroy(result);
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
    KakiumeKeyEvent s{KAKIUME_KEY_DOWN, 'S', 0};
    KakiumeKeyEvent n{KAKIUME_KEY_DOWN, 'N', 0};
    KakiumeKeyEvent d{KAKIUME_KEY_DOWN, 'D', 0};
    for (const auto& held : {s, n}) {
        assert(kakiume_would_consume(context, &held));
        result = kakiume_handle_key(context, &held);
        assert(result && result->consumed && !*result->preedit);
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &d);
    assert(result && std::strcmp(result->preedit, "ざ") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent s_up{KAKIUME_KEY_UP, 'S', 0};
    KakiumeKeyEvent n_up{KAKIUME_KEY_UP, 'N', 0};
    result = kakiume_handle_key(context, &n_up);
    assert(result && std::strcmp(result->preedit, "ざ") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &s_up);
    assert(result && std::strcmp(result->preedit, "ざ") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "ざ") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent c_chord{KAKIUME_KEY_DOWN, 'C', 0};
    result = kakiume_handle_key(context, &s);
    assert(result && !*result->preedit); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &n);
    assert(result && !*result->preedit); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &c_chord);
    assert(result && std::strcmp(result->preedit, "じゃ") == 0); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &n_up); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &s_up); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "じゃ") == 0); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &s); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &n);
    assert(result && !*result->preedit); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &n_up);
    assert(result && std::strcmp(result->preedit, "じ") == 0); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &s_up);
    assert(result && std::strcmp(result->preedit, "じ") == 0); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "じ") == 0); kakiume_result_destroy(result);
    KakiumeKeyEvent w{KAKIUME_KEY_DOWN, 'W', 0};
    KakiumeKeyEvent w_up{KAKIUME_KEY_UP, 'W', 0};
    KakiumeKeyEvent space_last{KAKIUME_KEY_DOWN, ' ', 0};
    KakiumeKeyEvent space_last_up{KAKIUME_KEY_UP, ' ', 0};
    result = kakiume_handle_key(context, &w);
    assert(result && !*result->preedit);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &space_last);
    assert(result && std::strcmp(result->preedit, "わ") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &w_up); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &space_last_up); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "わ") == 0);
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
    assert(result && std::strcmp(result->preedit, "じ") == 0 && result->candidate_count == 0 && !*result->commit);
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

    auto dictionary = dir / "dict";
    std::filesystem::create_directories(dictionary);
    std::ofstream(dictionary / "matrix.def") << "2 2\n0 0 0\n1 0 -10\n0 1 5\n1 1 0\n";
    std::ofstream(dictionary / "noun.csv")
        << "漢字,1,1,10,名詞,一般,*,*,*,*,漢字,カンジ,カンジ\n"
        << "感じ,1,1,20,名詞,一般,*,*,*,*,感じ,カンジ,カンジ\n";
    std::ofstream(dir / "settings.lua") << "return { dictionaries={{format='mecab-ipadic',path='dict'}}, "
        "bindings={{keyname=\"Up\",context='input',command='convert'}}, "
        "appearance={preedit={foreground='#112233',background='#ABCDEF'}} }";
    path = (dir / "settings.lua").u8string();
    context = kakiume_context_create_with_settings(path.c_str());
    assert(context);
    KakiumeStyle style = kakiume_get_style(context, 0);
    assert(style.has_foreground && style.foreground == 0x112233 && style.has_background && style.background == 0xABCDEF);
    for (char ch : std::string("kanji")) {
        KakiumeKeyEvent key{KAKIUME_KEY_DOWN, static_cast<uint32_t>(ch - 'a' + 'A'), 0};
        result = kakiume_handle_key(context, &key);
        assert(result && result->consumed);
        kakiume_result_destroy(result);
    }
    KakiumeKeyEvent convert{KAKIUME_KEY_DOWN, KAKIUME_KEY_UP_ARROW, 0};
    assert(kakiume_would_consume(context, &convert));
    result = kakiume_handle_key(context, &convert);
    assert(result && result->candidate_count >= 3 && std::strcmp(result->candidates[0], "漢字") == 0);
    assert(result->segment && !*result->segment && result->focus_start == 0 && result->focus_len == std::strlen(result->preedit));
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &space);
    assert(result && result->selected == 1 && std::strcmp(result->preedit, "感じ") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent enter_down{KAKIUME_KEY_DOWN, KAKIUME_KEY_ENTER, 0};
    result = kakiume_handle_key(context, &enter_down);
    assert(result && std::strcmp(result->commit, "感じ") == 0 && result->candidate_count == 0);
    kakiume_result_destroy(result);
    for (char ch : std::string("kanji")) {
        KakiumeKeyEvent key{KAKIUME_KEY_DOWN, static_cast<uint32_t>(ch - 'a' + 'A'), 0};
        result = kakiume_handle_key(context, &key);
        assert(result && result->consumed);
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &convert);
    assert(result && result->candidate_count >= 3);
    kakiume_result_destroy(result);
    KakiumeKeyEvent shrink{KAKIUME_KEY_DOWN, KAKIUME_KEY_LEFT_ARROW, KAKIUME_MOD_SHIFT};
    assert(kakiume_would_consume(context, &shrink));
    result = kakiume_handle_key(context, &shrink);
    assert(result && std::strcmp(result->segment, "【かん】｜じ") == 0 && std::strcmp(result->preedit, "かんじ") == 0);
    for (uintptr_t i = 0; i < result->candidate_count; ++i)
        assert(std::strcmp(result->candidates[i], "漢字") != 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent focus_right{KAKIUME_KEY_DOWN, KAKIUME_KEY_RIGHT_ARROW, 0};
    result = kakiume_handle_key(context, &focus_right);
    assert(result && std::strcmp(result->segment, "かん｜【じ】") == 0 && std::strcmp(result->candidates[0], "じ") == 0);
    assert(std::string(result->preedit).substr(result->focus_start, result->focus_len) == "じ");
    assert(result->focus_start == std::strlen("かん"));
    kakiume_result_destroy(result);
    KakiumeKeyEvent focus_left{KAKIUME_KEY_DOWN, KAKIUME_KEY_LEFT_ARROW, 0};
    result = kakiume_handle_key(context, &focus_left);
    assert(result && std::strcmp(result->segment, "【かん】｜じ") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent expand{KAKIUME_KEY_DOWN, KAKIUME_KEY_RIGHT_ARROW, KAKIUME_MOD_SHIFT};
    result = kakiume_handle_key(context, &expand);
    assert(result && !*result->segment && std::strcmp(result->candidates[0], "漢字") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &shrink);
    assert(result && std::strcmp(result->segment, "【かん】｜じ") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent escape{KAKIUME_KEY_DOWN, KAKIUME_KEY_ESCAPE, 0};
    result = kakiume_handle_key(context, &escape);
    assert(result && result->candidate_count == 0 && !*result->segment && result->focus_len == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent delete_char{KAKIUME_KEY_DOWN, KAKIUME_KEY_BACKSPACE, 0};
    result = kakiume_handle_key(context, &delete_char);
    assert(result && !*result->commit && std::strcmp(result->preedit, "かん") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent no_convert{KAKIUME_KEY_DOWN, KAKIUME_KEY_MUHENKAN, 0};
    result = kakiume_handle_key(context, &no_convert);
    assert(result && std::strcmp(result->commit, "かん") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent a{KAKIUME_KEY_DOWN, 'A', 0};
    assert(!kakiume_would_consume(context, &a));
    KakiumeKeyEvent convert_key{KAKIUME_KEY_DOWN, KAKIUME_KEY_HENKAN, 0};
    assert(kakiume_would_consume(context, &convert_key));
    result = kakiume_handle_key(context, &convert_key);
    assert(result && result->consumed);
    kakiume_result_destroy(result);
    KakiumeKeyEvent comma{KAKIUME_KEY_DOWN, ',', 0};
    result = kakiume_handle_key(context, &comma);
    assert(result && result->consumed && std::strcmp(result->preedit, "、") == 0 && !*result->commit);
    kakiume_result_destroy(result);
    kakiume_context_destroy(context);
    std::ofstream(dir / "romaji.lua") << "return {romaji={[\"L+A\"]='ゃ', [\"Question\"]='？', Henkan='ひ'}}";
    std::ofstream(dir / "settings.lua") << "return {romaji='romaji.lua'}";
    path = (dir / "settings.lua").u8string();
    context = kakiume_context_create_with_settings(path.c_str());
    assert(context);
    KakiumeKeyEvent l_down{KAKIUME_KEY_DOWN, 'L', 0};
    result = kakiume_handle_key(context, &l_down);
    assert(result && result->consumed && !*result->preedit);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &a);
    assert(result && std::strcmp(result->preedit, "ゃ") == 0);
    kakiume_result_destroy(result);
    KakiumeKeyEvent l_up{KAKIUME_KEY_UP, 'L', 0};
    result = kakiume_handle_key(context, &l_up);
    assert(result && std::strcmp(result->preedit, "ゃ") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &convert_key);
    assert(result && std::strcmp(result->preedit, "ゃひ") == 0); // User romaji beats default ime_on.
    kakiume_result_destroy(result);
    KakiumeKeyEvent question{KAKIUME_KEY_DOWN, '?', KAKIUME_MOD_SHIFT};
    result = kakiume_handle_key(context, &question);
    assert(result && std::strcmp(result->preedit, "ゃひ？") == 0);
    kakiume_result_destroy(result);
    kakiume_context_destroy(context);
    // Fixed surfaces share the ABI with ordinary text, but conversion operates
    // only on the surrounding readings and cancellation keeps their provenance.
    std::ofstream(dir / "romaji.lua") << "return {romaji={[\"L>D\"]={text='ない',convert=false}, "
        "ZZ={text='感じ',reading='かんじ',convert=false}}}";
    std::ofstream(dir / "settings.lua") << "return {romaji='romaji.lua', dictionaries={{format='mecab-ipadic',path='dict'}}}";
    path = (dir / "settings.lua").u8string();
    context = kakiume_context_create_with_settings(path.c_str());
    assert(context);
    for (const auto& key_event : {l_down, d, KakiumeKeyEvent{KAKIUME_KEY_UP, 'D', 0}, l_up}) {
        result = kakiume_handle_key(context, &key_event);
        assert(result && !*result->commit);
        if (key_event.kind == KAKIUME_KEY_DOWN) assert(result->consumed);
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &symbol_space);
    assert(result && std::strcmp(result->preedit, "ない") == 0 && result->candidate_count == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "ない") == 0);
    kakiume_result_destroy(result);
    for (char ch : std::string("zzkanji")) {
        KakiumeKeyEvent key_event{KAKIUME_TEXT, static_cast<uint32_t>(ch), 0};
        result = kakiume_handle_key(context, &key_event);
        assert(result && result->consumed && !*result->commit);
        kakiume_result_destroy(result);
    }
    result = kakiume_handle_key(context, &symbol_space);
    assert(result && std::strcmp(result->preedit, "感じ漢字") == 0);
    assert(result->focus_start == std::strlen("感じ"));
    assert(result->focus_len == std::strlen("漢字"));
    assert(result->candidate_count >= 3 && std::strcmp(result->candidates[0], "漢字") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &escape);
    assert(result && std::strcmp(result->preedit, "感じかんじ") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &symbol_space);
    assert(result && std::strcmp(result->preedit, "感じ漢字") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "感じ漢字") == 0);
    kakiume_result_destroy(result);
    kakiume_context_destroy(context);
    std::ofstream(dir / "romaji.lua") << "return {romaji={CommaA='旧',[\"L>D\"]={macro='negative'},[\"Y>W|E|R\"]={macro='negative'},[\"L>X\"]={macro='bad'}},macros={"
        "negative=function(...) assert(select('#',...)==0); assert(input==nil and state==nil); "
        "assert(history[1].key=='K' and pending_text=='k'); "
        "return {{delete=1},{romaji='ka'},{text='ない',convert=false}} end, "
        "bad=function() return {{delete=1},{delete=256}} end}}";
    std::ofstream(dir / "romaji2.lua") << "return {romaji={CommaA='ぁ',[\"Y>Q\"]={parts={{alternatives={'かえり','かえ'}},{text='たい',convert=false}}}}}";
    std::ofstream(dir / "settings.lua") << "return {romaji={'romaji.lua','romaji2.lua'}}";
    path = (dir / "settings.lua").u8string();
    context = kakiume_context_create_with_settings(path.c_str());
    assert(context);
    KakiumeKeyEvent k_macro{KAKIUME_KEY_DOWN, 'K', 0};
    result = kakiume_handle_key(context, &k_macro); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &l_down); kakiume_result_destroy(result);
    for (int i = 0; i < 10; ++i) assert(kakiume_would_consume(context, &d));
    result = kakiume_handle_key(context, &d);
    assert(result && result->status == 0 && !*result->commit && std::strcmp(result->preedit, "かない") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &l_up); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &l_down); kakiume_result_destroy(result);
    KakiumeKeyEvent x_macro{KAKIUME_KEY_DOWN, 'X', 0};
    result = kakiume_handle_key(context, &x_macro);
    assert(result && result->status == 0 && !*result->commit && std::strcmp(result->preedit, "かない") == 0);
    assert(std::strstr(kakiume_last_error(), "deletion exceeds"));
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &l_up); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "かない") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &comma);
    assert(result && std::strcmp(result->preedit, "、") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &a);
    assert(result && std::strcmp(result->preedit, "ぁ") == 0);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &k_macro); kakiume_result_destroy(result);
    KakiumeKeyEvent y_macro{KAKIUME_KEY_DOWN, 'Y', 0};
    KakiumeKeyEvent w_macro{KAKIUME_KEY_DOWN, 'W', 0};
    result = kakiume_handle_key(context, &y_macro); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &w_macro);
    assert(result && std::strcmp(result->preedit, "k") == 0); // Longer subset chords are still possible.
    kakiume_result_destroy(result);
    w_macro.kind = KAKIUME_KEY_UP;
    result = kakiume_handle_key(context, &w_macro);
    assert(result && result->status == 0 && !*result->commit && std::strcmp(result->preedit, "かない") == 0);
    kakiume_result_destroy(result);
    y_macro.kind = KAKIUME_KEY_UP;
    result = kakiume_handle_key(context, &y_macro); kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter); kakiume_result_destroy(result);
    auto insert_or = [&] {
        for (const auto& event : {KakiumeKeyEvent{KAKIUME_KEY_DOWN, 'Y', 0},
                                 KakiumeKeyEvent{KAKIUME_KEY_DOWN, 'Q', 0},
                                 KakiumeKeyEvent{KAKIUME_KEY_UP, 'Q', 0},
                                 KakiumeKeyEvent{KAKIUME_KEY_UP, 'Y', 0}}) {
            result = kakiume_handle_key(context, &event);
            assert(result && !*result->commit);
            kakiume_result_destroy(result);
        }
    };
    insert_or();
    result = kakiume_handle_key(context, &symbol_space);
    assert(result && std::strcmp(result->preedit, "かえりたい") == 0 && result->candidate_count == 2);
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &symbol_space);
    assert(result && std::strcmp(result->preedit, "かえたい") == 0 && result->focus_len == std::strlen("かえ"));
    kakiume_result_destroy(result);
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "かえたい") == 0);
    kakiume_result_destroy(result);
    insert_or();
    result = kakiume_handle_key(context, &enter);
    assert(result && std::strcmp(result->commit, "かえりたい") == 0);
    kakiume_result_destroy(result);
    insert_or();
    for (const char* preedit : {"かえりた", "かえり", ""}) {
        result = kakiume_handle_key(context, &delete_char);
        assert(result && std::strcmp(result->preedit, preedit) == 0);
        kakiume_result_destroy(result);
    }
    kakiume_context_destroy(context);
    path = (dir / "missing.lua").u8string();
    assert(kakiume_context_create_with_settings(path.c_str()) == nullptr);
    assert(std::strstr(kakiume_last_error(), "missing.lua"));
    std::filesystem::remove_all(dir);
}
