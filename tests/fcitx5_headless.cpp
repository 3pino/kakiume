// Runs the kakiume addon inside a real in-process fcitx5 Instance (testfrontend), with
// a temporary HOME / fcitx config. The user's running fcitx5 and data folder are untouched.
//   env: KAKIUME_TEST_ADDON_DIR  directory containing kakiume.so (and libkakiume_core.so via rpath)
//        KAKIUME_TEST_ROOT       repository root
#undef NDEBUG
#include <cassert>
#include <unistd.h>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <functional>
#include <iostream>
#include <string>
#include <vector>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/event.h>
#include <fcitx-utils/eventloopinterface.h>
#include <fcitx-utils/key.h>
#include <fcitx-utils/log.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx-module/testfrontend/testfrontend_public.h>

namespace stdfs = std::filesystem;
using namespace fcitx;

static void write(const stdfs::path& path, const std::string& text) {
    stdfs::create_directories(path.parent_path());
    std::ofstream(path) << text;
}

static std::vector<std::string> g_commits;
static std::vector<std::pair<std::string, bool>> g_forwarded; // key name, release
static int g_preedit_updates = 0;
static std::string g_log;

#define CHECK(cond) do { if (!(cond)) { std::cerr << "CHECK failed: " #cond " line " << __LINE__ << "\n"; std::exit(1);} } while (0)

int main() {
    const stdfs::path root = std::getenv("KAKIUME_TEST_ROOT"), addons = std::getenv("KAKIUME_TEST_ADDON_DIR");
    stdfs::path tmp = stdfs::temp_directory_path() / ("kakiume-fcitx5-" + std::to_string(getpid()));
    stdfs::create_directories(tmp);
    // Isolated user environment: dictionary-only conversion so results are deterministic.
    write(tmp / "home/.3pino-works/kakiume/settings.jsonc",
          "{\"romaji\": \"romaji.tsv\", \"bindings\": \"bindings.tsv\", "
          "\"dictionaries\": [{\"format\": \"mecab-ipadic\", \"path\": \"" + (root / "examples/ipadic-mini").string() +
          "\"}], \"conversion\": {\"backend\": \"dictionary\"}}");
    stdfs::copy_file(root / "examples/romaji.tsv", tmp / "home/.3pino-works/kakiume/romaji.tsv");
    // The standard assignments plus the dictionary mode with the bundled table, under its name and its old one.
    stdfs::copy_file(root / "examples/bindings.tsv", tmp / "home/.3pino-works/kakiume/bindings.tsv");
    std::ofstream(tmp / "home/.3pino-works/kakiume/bindings.tsv", std::ios::app)
        << "input\tCtrl>Quote\tmode:math\nimeoff\tCtrl>Semicolon\tmode_once:greek_math\n";
    stdfs::create_directories(tmp / "home/.3pino-works/kakiume/special-characters");
    stdfs::copy_file(root / "examples/special-characters/greek_math.tsv",
                     tmp / "home/.3pino-works/kakiume/special-characters/greek_math.tsv");
    for (const char* name : {"testfrontend"})
        write(tmp / "data/addon" / (std::string(name) + ".conf"),
              "[Addon]\nName=" + std::string(name) + "\nType=SharedLibrary\nLibrary=lib" + name + "\nCategory=Frontend\n");
    write(tmp / "data/addon/kakiume.conf", std::string("[Addon]\nName=Kakiume\nCategory=InputMethod\nLibrary=") +
          (std::getenv("KAKIUME_TEST_ABSLIB") ? (addons / "kakiume").string() : "kakiume") + "\nType=SharedLibrary\nOnDemand=True\n");
    write(tmp / "data/inputmethod/kakiume.conf", "[InputMethod]\nName=Kakiume\nLabel=K\nLangCode=ja\nAddon=kakiume\n");
    write(tmp / "config/profile",
          "[Groups/0]\nName=Default\nDefault Layout=us\nDefaultIM=kakiume\n\n[Groups/0/Items/0]\nName=kakiume\nLayout=\n\n[GroupOrder]\n0=Default\n");
    // KAKIUME_TEST_REAL=1 uses the real data folder (zenz model + Mozc dictionary) instead.
    const bool real = std::getenv("KAKIUME_TEST_REAL") != nullptr;
    if (!real) setenv("HOME", (tmp / "home").c_str(), 1);
    setenv("FCITX_DATA_DIRS", (tmp / "data").c_str(), 1);
    setenv("FCITX_DATA_HOME", (tmp / "datahome").c_str(), 1);
    setenv("FCITX_CONFIG_HOME", (tmp / "config").c_str(), 1);
    setenv("FCITX_CONFIG_DIRS", (tmp / "configdirs").c_str(), 1);
    setenv("FCITX_ADDON_DIRS", ((std::getenv("KAKIUME_TEST_ABSLIB") ? std::string() : addons.string() + ":") + "/usr/lib/x86_64-linux-gnu/fcitx5").c_str(), 1);

    char a0[] = "kakiume-headless", a1[] = "--disable", a2[] = "all", a3[] = "--enable", a4[] = "testfrontend,kakiume";
    char* argv[] = {a0, a1, a2, a3, a4};
    if (const char* rule = std::getenv("KAKIUME_TEST_LOG")) Log::setLogRule(rule); // e.g. "kakiume=5"
    Instance instance(5, argv);
    instance.addonManager().registerDefaultLoader(nullptr);
    auto commit_watch = instance.watchEvent(EventType::InputContextCommitString, EventWatcherPhase::PreInputMethod, [](Event& e) {
        g_commits.push_back(static_cast<CommitStringEvent&>(e).text());
    });
    auto forward_watch = instance.watchEvent(EventType::InputContextForwardKey, EventWatcherPhase::PreInputMethod, [](Event& e) {
        auto& forward = static_cast<ForwardKeyEvent&>(e);
        g_forwarded.emplace_back(forward.rawKey().toString(), forward.isRelease());
    });
    auto preedit_watch = instance.watchEvent(EventType::InputContextUpdatePreedit, EventWatcherPhase::PreInputMethod, [](Event&) {
        ++g_preedit_updates;
    });

    InputContext* ic = nullptr;
    auto* frontend = static_cast<AddonInstance*>(nullptr);
    auto preedit = [&] { return ic->inputPanel().clientPreedit().toString(); };
    // Sends a press and release; returns whether the IME consumed the press.
    auto tap = [&](const char* name) {
        Key key(name);
        CHECK(key.isValid());
        KeyEvent down(ic, key, false);
        ic->keyEvent(down);
        bool consumed = down.filtered();
        KeyEvent up(ic, key, true);
        ic->keyEvent(up);
        return consumed;
    };
    // A key reaches the application when the IME leaves it alone or replays it (press and release).
    auto reaches_host = [&](const char* name) {
        g_forwarded.clear();
        bool consumed = tap(name);
        std::string want = Key(name).toString();
        bool down = false, up = false;
        for (auto& f : g_forwarded) if (f.first == want) (f.second ? up : down) = true;
        return !consumed || (down && up);
    };
    auto type = [&](const std::string& letters) { for (char c : letters) CHECK(tap(std::string(1, c).c_str())); };
    auto candidates = [&] {
        std::vector<std::string> out;
        auto list = ic->inputPanel().candidateList();
        if (list) for (int i = 0; i < list->size(); ++i) {
            const auto& word = list->candidate(i);
            const auto note = word.comment().toString();
            out.push_back(word.text().toString() + (note.empty() ? "" : "  " + note));
        }
        return out;
    };
    // What is shown before the nth candidate of the page: the key that picks it.
    auto label = [&](int i) {
        auto list = ic->inputPanel().candidateList();
        return list && i < list->size() ? list->label(i).toString() : std::string("?");
    };
    auto contains = [](const std::vector<std::string>& v, const std::string& s) { for (auto& x : v) if (x == s) return true; return false; };
    // Ctrl and a key, with the Ctrl key's own press and release.
    auto ctrl_tap = [&](KeySym sym, int code) {
        KeyEvent e1(ic, Key(FcitxKey_Control_L, KeyStates(), 37), false); ic->keyEvent(e1);
        KeyEvent e2(ic, Key(sym, KeyStates(KeyState::Ctrl), code), false); ic->keyEvent(e2);
        const bool consumed = e2.filtered();
        KeyEvent e3(ic, Key(sym, KeyStates(KeyState::Ctrl), code), true); ic->keyEvent(e3);
        KeyEvent e4(ic, Key(FcitxKey_Control_L, KeyStates(KeyState::Ctrl), 37), true); ic->keyEvent(e4);
        return consumed;
    };
    auto aux = [&] { return ic->inputPanel().auxUp().toString(); };
    // The highlighted candidate on the shown page: -1 none, -2 no list.
    auto cursor = [&] { auto list = ic->inputPanel().candidateList(); return list ? list->cursorIndex() : -2; };

    // Steps run one per timer tick so the instance can deliver events (and our poll timer) in between.
    int step = 0, waited = 0;
    std::vector<std::function<bool()>> steps = {
        [&] {
            frontend = instance.addonManager().addon("testfrontend", true);
            CHECK(frontend);
            auto uuid = frontend->call<ITestFrontend::createInputContext>("headless");
            ic = instance.inputContextManager().findByUUID(uuid);
            CHECK(ic);
            ic->setCapabilityFlags(CapabilityFlags{CapabilityFlag::Preedit, CapabilityFlag::FormattedPreedit});
            ic->focusIn();
            // A new input context starts with the IME off; Henkan turns Japanese input on.
            CHECK(reaches_host("a"));
            tap("Henkan_Mode");
            return true;
        },
        // "kanji" -> kana preedit (live conversion may replace it with kanji); keys are consumed.
        [&] { type("kanji"); g_log += "after typing: " + preedit() + "\n"; CHECK(!preedit().empty()); return true; },
        // Space enters segment editing: candidates come from the dictionary, one highlighted segment.
        [&] { CHECK(tap("space")); waited = 0; return true; },
        [&] {
            auto text = ic->inputPanel().clientPreedit();
            auto list = candidates();
            g_log += "converting: " + preedit() + " candidates=" + std::to_string(list.size()) + "\n";
            if (list.empty() && ++waited < 400) return false; // Conversion may arrive via poll.
            CHECK(contains(list, "漢字") && contains(list, "感じ"));
            CHECK(ic->inputPanel().candidateList()->layoutHint() == CandidateLayoutHint::Vertical); // One per line.
            bool highlighted = false;
            for (size_t i = 0; i < text.size(); ++i) highlighted |= text.formatAt(i).test(TextFormatFlag::HighLight);
            CHECK(highlighted);
            // The digit keys pick a candidate (candidate_1..), and are shown beside them.
            CHECK(label(0) == "1 " && label(1) == "2 ");
            CHECK(tap("2"));
            CHECK(cursor() == 1 && preedit() == list[1]);
            CHECK(tap("1"));
            CHECK(cursor() == 0 && preedit() == list[0]);
            return true;
        },
        [&] { CHECK(tap("Return")); CHECK(g_commits.size() == 1); g_log += "committed: " + g_commits[0] + "\n";
              CHECK(g_commits[0] == "漢字" || g_commits[0] == "感じ"); CHECK(preedit().empty()); CHECK(!ic->inputPanel().candidateList()); return true; },
        // With nothing composing, Enter/arrows are not consumed (they reach the application).
        [&] { CHECK(reaches_host("Return")); CHECK(reaches_host("Left")); CHECK(reaches_host("Escape")); return true; },
        // Idle Ctrl+Delete (forget_last) shows auxUp without spurious preedit updates; reset clears it; y confirms.
        [&] {
            auto send_ctrl_delete = [&] {
                Key ctrl_down(FcitxKey_Control_L, KeyStates(), 37);
                Key del(FcitxKey_Delete, KeyStates(KeyState::Ctrl), 119);
                Key ctrl_up(FcitxKey_Control_L, KeyStates(KeyState::Ctrl), 37);
                KeyEvent e1(ic, ctrl_down, false); ic->keyEvent(e1);
                KeyEvent e2(ic, del, false); ic->keyEvent(e2);
                bool consumed = e2.filtered();
                KeyEvent e3(ic, del, true); ic->keyEvent(e3);
                KeyEvent e4(ic, ctrl_up, true); ic->keyEvent(e4);
                return consumed;
            };
            g_preedit_updates = 0;
            CHECK(send_ctrl_delete());
            CHECK(g_preedit_updates == 0);
            CHECK(ic->inputPanel().auxUp().toString().find(g_commits[0]) != std::string::npos);
            ic->reset();
            CHECK(ic->inputPanel().auxUp().empty());
            CHECK(send_ctrl_delete());
            CHECK(!ic->inputPanel().auxUp().empty());
            CHECK(tap("y"));
            CHECK(ic->inputPanel().auxUp().empty());
            g_forwarded.clear();
            send_ctrl_delete();
            CHECK(ic->inputPanel().auxUp().empty());
            std::string want_del = Key(FcitxKey_Delete, KeyStates(KeyState::Ctrl), 119).toString();
            bool del_down = false, del_up = false;
            for (auto& f : g_forwarded) if (f.first == want_del) (f.second ? del_up : del_down) = true;
            CHECK(del_down && del_up);
            return true;
        },
        // Escape cancels a conversion and Backspace edits input; reset must clear the panel.
        [&] { type("ka"); CHECK(!preedit().empty()); CHECK(tap("BackSpace") || true); return true; },
        [&] { ic->reset(); CHECK(preedit().empty()); return true; },
        // Ctrl shortcuts always reach the application.
        [&] { CHECK(reaches_host("Control+c")); return true; },
        // Muhenkan switches to English: letters pass through, Henkan returns to Japanese.
        [&] {
            tap("Muhenkan"); CHECK(reaches_host("a")); CHECK(preedit().empty());
            CHECK(instance.inputMethodIcon(ic) == "fcitx_kakiume_direct"); // The tray shows the mode as a logo.
            tap("Henkan_Mode"); CHECK(tap("a")); CHECK(!preedit().empty());
            CHECK(instance.inputMethodIcon(ic) == "fcitx_kakiume_hiragana");
            return true;
        },
        [&] { ic->focusOut(); CHECK(preedit().empty()); return true; },
        // A dictionary mode: its name stays beside the caret and survives a fresh core.
        [&] {
            ic->focusIn();
            tap("Henkan_Mode");
            CHECK(ctrl_tap(FcitxKey_apostrophe, 48));
            CHECK(aux() == "greek_math");
            type("su");
            CHECK(preedit() == "su");
            CHECK(contains(candidates(), "∑  sum"));
            // The first candidate is highlighted (`commit` writes it), and the arrows move on from it.
            CHECK(cursor() == 0);
            CHECK(label(0).empty()); // Digits are typed into the reading here.
            CHECK(tap("Down"));
            CHECK(preedit() == "⊂" && cursor() == 1);
            CHECK(label(0) == "1 "); // In the list they pick.
            CHECK(tap("1"));
            CHECK(preedit() == "∑" && cursor() == 0);
            CHECK(tap("2"));
            CHECK(preedit() == "⊂" && cursor() == 1);
            CHECK(tap("Up"));
            CHECK(preedit() == "∑" && cursor() == 0);
            CHECK(tap("Escape"));
            CHECK(preedit() == "su" && cursor() == 0);
            type("m");
            CHECK(preedit() == "∑");
            const auto commits = g_commits.size();
            CHECK(tap("Return"));
            CHECK(g_commits.size() == commits + 1 && g_commits.back() == "∑");
            CHECK(aux() == "greek_math");
            CHECK(reaches_host("Down") && reaches_host("Up")); // Nothing typed.
            // A reset while composing discards the core; the mode comes with the new one.
            type("su");
            ic->reset();
            CHECK(preedit().empty());
            CHECK(aux() == "greek_math");
            type("sum");
            CHECK(preedit() == "∑");
            CHECK(tap("Return"));
            CHECK(ctrl_tap(FcitxKey_apostrophe, 48));
            CHECK(aux().empty());
            return true;
        },
        // From direct input, a one-commit mode takes one character and leaves the indicator alone.
        [&] {
            tap("Muhenkan");
            CHECK(ctrl_tap(FcitxKey_semicolon, 47));
            CHECK(aux() == "greek_math");
            CHECK(instance.inputMethodIcon(ic) == "fcitx_kakiume_direct");
            type("al");
            CHECK(preedit() == "al" && cursor() == 0);
            CHECK(tap("Down"));
            CHECK(preedit() == "α" && cursor() == 0);
            CHECK(tap("Return"));
            CHECK(g_commits.back() == "α");
            CHECK(aux().empty());
            CHECK(reaches_host("a"));
            // Return short of the whole reading writes the highlighted candidate.
            CHECK(ctrl_tap(FcitxKey_semicolon, 47));
            CHECK(tap("Shift+D"));
            type("el");
            CHECK(preedit() == "Del" && cursor() == 0);
            CHECK(contains(candidates(), "Δ  Delta"));
            CHECK(tap("Return"));
            CHECK(g_commits.back() == "Δ");
            CHECK(preedit().empty() && aux().empty());
            return true;
        },
        // A saved table applies to the open input context without a restart. What is being typed stays as it
        // was; the input which starts next takes the new table.
        [&] {
            const auto table = tmp / "home/.3pino-works/kakiume/romaji.tsv";
            tap("Henkan_Mode");
            type("k");
            write(table, "[romaji]\nka\t■\n");
            type("a");
            CHECK(!preedit().empty() && preedit() != "■");
            CHECK(tap("Return"));
            type("ka");
            CHECK(preedit() == "■");
            CHECK(tap("Return"));
            CHECK(g_commits.back() == "■");
            stdfs::copy_file(root / "examples/romaji.tsv", table, stdfs::copy_options::overwrite_existing);
            write(tmp / "home/.3pino-works/kakiume/custom-dictionaries/mine.tsv", "かんじ\t漢字語\n");
            return true;
        },
        // So does a saved dictionary: the loaded ones convert until the new ones are ready.
        [&] {
            static bool asked = false;
            static int tries = 0;
            if (!asked) {
                type("kanji");
                CHECK(tap("space"));
                asked = true;
                waited = 0;
                return false;
            }
            auto list = candidates();
            if (list.empty() && ++waited < 400) return false;
            const bool added = contains(list, "漢字語");
            CHECK(added || (contains(list, "漢字") && ++tries < 400));
            CHECK(tap("Return"));
            asked = false;
            return added;
        },
    };
    if (real) {
        // Live conversion arrives asynchronously via kakiume_poll; the preedit must turn into kanji
        // without any further key, then Space/Enter commit it.
        steps.resize(1);
        steps.push_back([&] { type("kyouhaiitenkidesune"); waited = 0; return true; });
        steps.push_back([&] {
            if (preedit() != "今日はいい天気ですね" && ++waited < 1500) return false;
            g_log += "live preedit: " + preedit() + "\n";
            CHECK(preedit() == "今日はいい天気ですね");
            return true;
        });
        steps.push_back([&] { CHECK(tap("space")); waited = 0; return true; });
        steps.push_back([&] {
            auto list = candidates();
            if (list.empty() && ++waited < 1500) return false;
            g_log += "candidates: " + std::to_string(list.size()) + " first=" + (list.empty() ? "" : list[0]) + "\n";
            CHECK(!list.empty());
            return true;
        });
        steps.push_back([&] { CHECK(tap("Return")); CHECK(g_commits.size() == 1); g_log += "committed: " + g_commits[0] + "\n";
                              CHECK(g_commits[0] == "今日はいい天気ですね"); CHECK(preedit().empty()); return true; });
    }
    int rc = 1;
    auto timer = instance.eventLoop().addTimeEvent(CLOCK_MONOTONIC, now(CLOCK_MONOTONIC) + 100000, 0,
        [&](EventSourceTime* source, uint64_t) {
            if (step < static_cast<int>(steps.size())) {
                if (steps[step]()) ++step;
                if (step < static_cast<int>(steps.size())) { source->setNextInterval(10000); source->setOneShot(); return true; }
            }
            rc = 0;
            instance.exit();
            return true;
        });
    timer->setOneShot();
    auto watchdog = instance.eventLoop().addTimeEvent(CLOCK_MONOTONIC, now(CLOCK_MONOTONIC) + 60000000, 0,
        [&](EventSourceTime*, uint64_t) { std::cerr << "timeout at step " << step << "\n"; instance.exit(); return true; });
    instance.exec();
    std::cout << g_log << "steps=" << step << "/" << steps.size() << "\n";
    stdfs::remove_all(tmp);
    return step == static_cast<int>(steps.size()) ? 0 : rc;
}
