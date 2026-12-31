#include "kakiume.h"
#include <cassert>
#include <chrono>
#include <cstddef>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>
#include <thread>
#include <vector>

// The settings name romaji.tsv, which main() writes next to them.
static constexpr const char* romaji_table = "a あ\nka か\nko こ\nnn ん\nni に\nchi ち\nha は\nnj ん j\nji じ\n";
static constexpr const char* final_table = "n ん\n";
// Release-order recognition: the standard bindings with trigger = "release".
static constexpr const char* release_script = R"lua(
trigger = "release"
function keyevent() default() end
)lua";
static_assert(sizeof(KakiumeStyle) == 12 && offsetof(KakiumeStyle, underline) == 10);
static_assert(sizeof(KakiumeKeyEvent) == 12 && sizeof(KakiumePhysicalKeyEvent) == 20);
struct Result {
    KakiumeResult* p;
    explicit Result(KakiumeResult* v) : p(v) { assert(p && p->status == 0); }
    ~Result() { kakiume_result_destroy(p); }
};
static KakiumeResult* key(KakiumeContext* c, uint32_t kind, uint32_t code, uint32_t mods=0) {
    KakiumeKeyEvent event{kind,code,mods}; return kakiume_handle_key(c,&event);
}
static KakiumeResult* tap(KakiumeContext* c, uint32_t code, uint32_t mods=0) {
    Result down(key(c,KAKIUME_KEY_DOWN,code,mods));
    return key(c,KAKIUME_KEY_UP,code,mods);
}
static void type(KakiumeContext* c,const std::string& text) {
    for (unsigned char ch:text) { Result r(key(c,KAKIUME_TEXT,ch)); assert(!*r.p->commit); }
}
static std::vector<KakiumeForwardEvent> drain(KakiumeContext* c) {
    std::vector<KakiumeForwardEvent> out; KakiumeForwardEvent e{};
    while(kakiume_take_forward_event(c,&e)) out.push_back(e);
    return out;
}
static void underlines(const std::filesystem::path& dir) {
    assert(kakiume_get_style(nullptr,0).underline == KAKIUME_UNDERLINE_NONE);
    const char* names[]={"none","solid","dotted","bold","wavy","bold_wavy"};
    for(uint8_t i=0;i<6;++i) {
        std::ofstream(dir/"underline.jsonc") << "{\"romaji\":\"romaji.tsv\",\"appearance\":{\"preedit\":{\"underline\":\"" << names[i]
            << "\"},\"converting\":{\"underline\":\"" << names[5-i] << "\"}}}";
        auto path=(dir/"underline.jsonc").u8string(); auto c=kakiume_context_create_with_settings(path.c_str()); assert(c);
        auto a=kakiume_get_style(c,0),b=kakiume_get_style(c,1);
        assert(a.underline==i && b.underline==5-i && !a.has_background && !a.has_foreground);
        kakiume_context_destroy(c);
    }
}
int main() {
    auto dir=std::filesystem::temp_directory_path()/"kakiume-ffi-keyevent-smoke";
    std::filesystem::create_directories(dir);
    std::ofstream(dir/"romaji.tsv") << romaji_table;
    std::ofstream(dir/"final.tsv") << final_table;
    underlines(dir);
    std::ofstream(dir/"release.lua") << release_script;
    std::ofstream(dir/"settings.jsonc") << "{\"romaji\":\"romaji.tsv\",\"final\":\"final.tsv\",\"keyevent\":\"release.lua\"}";
    auto path=(dir/"settings.jsonc").u8string(); auto c=kakiume_context_create_with_settings(path.c_str()); assert(c);
    type(c,"konnnichiha"); { Result r(tap(c,KAKIUME_KEY_ENTER)); assert(std::strcmp(r.p->commit,"こんにちは")==0); }
    { Result r(key(c,KAKIUME_KEY_DOWN,'A')); assert(!*r.p->preedit); }
    { Result r(key(c,KAKIUME_KEY_DOWN,'B')); assert(!*r.p->preedit); }
    { Result r(key(c,KAKIUME_KEY_UP,'A')); assert(std::strcmp(r.p->preedit,"あ")==0); }
    { Result r(key(c,KAKIUME_KEY_UP,'B')); assert(std::strcmp(r.p->preedit,"あb")==0); }
    { Result r(tap(c,KAKIUME_KEY_ENTER)); assert(std::strcmp(r.p->commit,"あb")==0); }
    { Result r(key(c,KAKIUME_KEY_DOWN,'A')); }
    { Result r(key(c,KAKIUME_KEY_DOWN,'B')); }
    { Result r(key(c,KAKIUME_KEY_UP,'B')); assert(std::strcmp(r.p->preedit,"あb")==0); }
    { Result r(key(c,KAKIUME_KEY_UP,'A')); assert(std::strcmp(r.p->preedit,"あb")==0); }
    { Result r(tap(c,KAKIUME_KEY_ENTER)); }
    type(c,"kakaka");
    { Result r(key(c,KAKIUME_KEY_DOWN,KAKIUME_KEY_BACKSPACE)); assert(std::strcmp(r.p->preedit,"かかか")==0); }
    { Result r(key(c,KAKIUME_KEY_DOWN,KAKIUME_KEY_BACKSPACE)); assert(std::strcmp(r.p->preedit,"かか")==0); }
    { Result r(key(c,KAKIUME_KEY_DOWN,KAKIUME_KEY_BACKSPACE)); assert(std::strcmp(r.p->preedit,"か")==0); }
    { Result r(key(c,KAKIUME_KEY_UP,KAKIUME_KEY_BACKSPACE)); assert(std::strcmp(r.p->preedit,"か")==0); }
    { Result r(tap(c,KAKIUME_KEY_ENTER)); }
    // A physical shortcut is queued in order, never translated into a commit.
    KakiumePhysicalKeyEvent ctrl{KAKIUME_KEY_DOWN,KAKIUME_KEY_LCTRL,0,0x1da2};
    KakiumePhysicalKeyEvent copy{KAKIUME_KEY_DOWN,'C',KAKIUME_MOD_CTRL,0x2e43};
    { Result r(kakiume_handle_physical_key(c,&ctrl)); assert(r.p->consumed); }
    { Result r(kakiume_handle_physical_key(c,&copy)); assert(r.p->consumed); }
    copy.kind=KAKIUME_KEY_UP;
    { Result r(kakiume_handle_physical_key(c,&copy)); assert(r.p->consumed && !*r.p->commit); }
    auto forwarded=drain(c); assert(forwarded.size()==3);
    assert(forwarded[0].physical==ctrl.physical && forwarded[1].physical==copy.physical);
    assert(forwarded[0].kind==KAKIUME_KEY_DOWN && forwarded[1].kind==KAKIUME_KEY_DOWN && forwarded[2].kind==KAKIUME_KEY_UP);
    ctrl.kind=KAKIUME_KEY_UP;
    { Result r(kakiume_handle_physical_key(c,&ctrl)); assert(r.p->consumed); }
    forwarded=drain(c); assert(forwarded.size()==1 && forwarded[0].kind==KAKIUME_KEY_UP);
    kakiume_context_destroy(c);

    // The bundled script runs plain keys when pressed; the release does nothing more.
    std::ofstream(dir/"settings.jsonc") << "{\"romaji\":\"romaji.tsv\",\"final\":\"final.tsv\"}";
    c=kakiume_context_create_with_settings(path.c_str()); assert(c);
    { Result r(key(c,KAKIUME_KEY_DOWN,'A')); assert(std::strcmp(r.p->preedit,"あ")==0); }
    { Result r(key(c,KAKIUME_KEY_UP,'A')); assert(std::strcmp(r.p->preedit,"あ")==0); }
    { Result r(key(c,KAKIUME_KEY_DOWN,KAKIUME_KEY_ENTER)); assert(std::strcmp(r.p->commit,"あ")==0); }
    { Result r(key(c,KAKIUME_KEY_UP,KAKIUME_KEY_ENTER)); assert(!*r.p->commit); }
    assert(drain(c).empty());

    // The window's parts: the focused reading, the key of each candidate, and picking with it.
    type(c,"ka");
    // Without a dictionary the clause has its reading alone.
    { Result r(tap(c,' '));
      assert(r.p->candidate_count==1 && std::strcmp(r.p->reading,"か")==0);
      assert(std::strcmp(r.p->keys[0],"1")==0 && !*r.p->notes[0]); }
    { Result r(key(c,KAKIUME_KEY_DOWN,'1')); assert(r.p->consumed && r.p->selected==0 && r.p->candidate_count==1 && !*r.p->commit); }
    { Result r(key(c,KAKIUME_KEY_UP,'1')); assert(!*r.p->commit); }
    { Result r(key(c,KAKIUME_KEY_DOWN,KAKIUME_KEY_ENTER)); assert(*r.p->commit && !r.p->candidate_count && !*r.p->reading && !r.p->keys); }
    { Result r(key(c,KAKIUME_KEY_UP,KAKIUME_KEY_ENTER)); assert(!*r.p->commit); }
    kakiume_context_destroy(c);

    std::ofstream(dir/"keys.tsv") << "input Space convert\ninput Enter commit\ninput Backspace delete_char\ninput F2 modifiers_pass\n"
        "conversion Space candidate_next\nconversion Enter commit\nconversion F6 hiragana\nconversion F7 katakana\nconversion Left segment_shorter\n";
    std::ofstream(dir/"keys.lua") << R"lua(
local mode=''
function before_bindings() if binding_command=='commit' then mode='' end end
function after_bindings() if binding_command=='modifiers_pass' then assert(binding_executed) end end
function keyevent()
  if key=='F1' then mode='p'
  elseif mode=='p' and key=='P' then insert{text='たい',convert=false}
  elseif key=='C' and modifiers.L then insert{text='行く',reading='いく',convert=false}
  elseif key=='V' then insert{alternatives={'かえり','かえ'}}; insert{text='たい',convert=false}
  elseif key=='N' then insert('かか'); insert{text='ない',reading='ない',restruct=true}
  elseif key=='Q' then command('commit'); insert('bad'); error('rollback')
  else default() end
end
)lua";
    std::ofstream(dir/"settings.jsonc") << "{\"romaji\":\"romaji.tsv\",\"final\":\"final.tsv\",\"bindings\":\"keys.tsv\",\"keyevent\":\"keys.lua\"}";
    c=kakiume_context_create_with_settings(path.c_str()); assert(c);
    { Result r(tap(c,KAKIUME_KEY_F1)); }
    { Result r(tap(c,'P')); assert(std::strcmp(r.p->preedit,"たい")==0); }
    { Result r(tap(c,KAKIUME_KEY_ENTER)); assert(std::strcmp(r.p->commit,"たい")==0); }
    { Result r(key(c,KAKIUME_KEY_DOWN,'L')); }
    { Result r(tap(c,'C')); assert(std::strcmp(r.p->preedit,"行く")==0); }
    { Result r(key(c,KAKIUME_KEY_UP,'L')); assert(std::strcmp(r.p->preedit,"行く")==0); }
    { Result r(tap(c,'Q')); assert(!*r.p->commit && std::strcmp(r.p->preedit,"行く")==0); assert(std::strstr(kakiume_last_error(),"rollback")); }
    { Result r(tap(c,KAKIUME_KEY_ENTER)); assert(std::strcmp(r.p->commit,"行く")==0); }
    { Result r(tap(c,'V')); assert(std::strcmp(r.p->preedit,"かえりたい")==0); }
    { Result r(tap(c,32)); assert(r.p->candidate_count==2); }
    { Result r(tap(c,32)); assert(std::strcmp(r.p->preedit,"かえたい")==0); }
    { Result r(tap(c,KAKIUME_KEY_ENTER)); assert(std::strcmp(r.p->commit,"かえたい")==0); }
    { Result r(tap(c,'N')); assert(std::strcmp(r.p->preedit,"かかない")==0); }
    { Result r(tap(c,32)); assert(r.p->candidate_count==1); }
    { Result r(tap(c,KAKIUME_KEY_F1+6)); assert(std::strcmp(r.p->preedit,"カカない")==0); }
    { Result r(tap(c,KAKIUME_KEY_F1+5)); assert(std::strcmp(r.p->preedit,"かかない")==0); }
    { Result r(tap(c,KAKIUME_KEY_LEFT_ARROW)); assert(std::strcmp(r.p->preedit,"かかない")==0); }
    { Result r(tap(c,KAKIUME_KEY_ENTER)); assert(std::strcmp(r.p->commit,"かかない")==0); }
    { Result r(tap(c,KAKIUME_KEY_F1+1)); }
    { Result r(key(c,KAKIUME_KEY_DOWN,KAKIUME_KEY_LCTRL)); assert(!r.p->consumed); }
    { Result r(key(c,KAKIUME_KEY_UP,KAKIUME_KEY_LCTRL)); assert(!r.p->consumed); }
    assert(drain(c).empty()); kakiume_context_destroy(c);

    // Real dictionary path, asynchronous poll, and default Enter share one editor.
    auto dictionary=dir/"dict"; std::filesystem::create_directories(dictionary);
    std::ofstream(dictionary/"matrix.def") << "2 2\n0 0 0\n1 0 -10\n0 1 5\n1 1 0\n";
    std::ofstream(dictionary/"noun.csv") << "漢字,1,1,10,名詞,一般,*,*,*,*,漢字,カンジ,カンジ\n感じ,1,1,20,名詞,一般,*,*,*,*,感じ,カンジ,カンジ\n";
    std::ofstream(dir/"settings.jsonc") << "{\"romaji\":\"romaji.tsv\",\"final\":\"final.tsv\",\"keyevent\":\"release.lua\",\"conversion\":{\"backend\":\"dictionary\"},\"dictionaries\":[{\"format\":\"mecab-ipadic\",\"path\":\"dict\"}]}";
    c=kakiume_context_create_with_settings(path.c_str()); assert(c); type(c,"kanji");
    bool updated=false; auto deadline=std::chrono::steady_clock::now()+std::chrono::seconds(5);
    while(kakiume_has_pending(c)) {
        assert(std::chrono::steady_clock::now()<deadline);
        if(auto result=kakiume_poll(c)) { Result r(result); assert(!r.p->consumed && !*r.p->commit); assert(std::strcmp(r.p->preedit,"漢字")==0); updated=true; }
        std::this_thread::sleep_for(std::chrono::milliseconds(1));
    }
    assert(updated); { Result r(tap(c,KAKIUME_KEY_ENTER)); assert(std::strcmp(r.p->commit,"漢字")==0); }
    for (uint32_t cancel : {KAKIUME_KEY_ESCAPE,KAKIUME_KEY_BACKSPACE}) {
        type(c,"kanji");
        { Result r(tap(c,32)); }
        auto until=std::chrono::steady_clock::now()+std::chrono::seconds(5);
        while(kakiume_has_pending(c)) {
            assert(std::chrono::steady_clock::now()<until);
            if(auto update=kakiume_poll(c)) { Result r(update); }
            std::this_thread::sleep_for(std::chrono::milliseconds(1));
        }
        { Result r(tap(c,cancel)); assert(r.p->candidate_count==0 && !*r.p->commit); }
        { Result r(tap(c,KAKIUME_KEY_BACKSPACE)); assert(r.p->consumed && std::strcmp(r.p->preedit,"かん")==0 && !*r.p->commit); }
        { Result r(tap(c,KAKIUME_KEY_BACKSPACE)); assert(r.p->consumed && std::strcmp(r.p->preedit,"か")==0); }
        { Result r(tap(c,KAKIUME_KEY_BACKSPACE)); assert(r.p->consumed && !*r.p->preedit); }
        assert(drain(c).empty());
    }
    kakiume_context_destroy(c);
    assert(!kakiume_poll(nullptr) && !kakiume_has_pending(nullptr)); kakiume_suspend(nullptr);
    assert(!kakiume_handle_physical_key(nullptr,nullptr)); assert(!kakiume_take_forward_event(nullptr,nullptr));
    kakiume_cancel_physical_key(nullptr,0);
    std::ofstream(dir/"settings.jsonc") << "{\"romaji\":\"romaji.tsv\",\"final\":\"final.tsv\",\"bindings\":\"keys.tsv\",\"keyevent\":\"keys.lua\"}";
    std::ofstream(dir/"keys.tsv") << "input Y>W|E ime_on\n";
    std::ofstream(dir/"keys.lua") << "function keyevent() end";
    assert(!kakiume_context_create_with_settings(path.c_str())); assert(std::strstr(kakiume_last_error(),"removed"));
    std::filesystem::remove_all(dir);
}
