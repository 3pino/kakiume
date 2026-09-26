#include "kakiume.h"

#include <cassert>
#include <cstring>
#include <string>

int main() {
    KakiumeContext *context = kakiume_context_create();
    assert(context);
    for (char ch : std::string("konnichiha")) {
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
    kakiume_context_destroy(context);
}
