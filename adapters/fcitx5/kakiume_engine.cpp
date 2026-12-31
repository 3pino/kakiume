// fcitx5 input method engine for kakiume. All conversion logic lives in the Rust
// core (C ABI, include/kakiume.h); this file only translates between fcitx5 and it.
#include <dlfcn.h>
#include <cstdarg>
#include <cstdio>
#include <string.h>
#include <unistd.h>
#include <time.h>

#include <memory>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/event.h>
#include <fcitx-utils/eventloopinterface.h>
#include <fcitx-utils/log.h>
#include <fcitx-utils/misc.h>
#include <fcitx/action.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputcontextproperty.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx/statusarea.h>
#include <fcitx/userinterfacemanager.h>
#include <notifications_public.h>

#include "candidate_window.h"
#include "key_mapping.h"
#include "preedit_text.h"

namespace {

FCITX_DEFINE_LOG_CATEGORY(kakiume_log, "kakiume");
#define KAKIUME_ERROR() FCITX_LOGC(kakiume_log, Error)
// Debug logs (off unless `--verbose 'kakiume=5'`) never contain typed text or preedit contents, only masked
// codes and sizes. They are also the only log with the core's error messages, which can quote the user's files.
#define KAKIUME_DEBUG() FCITX_LOGC(kakiume_log, Debug)

void diag_log(uint32_t level, const char* format, ...) {
    char msg[512]{};
    va_list args;
    va_start(args, format);
    int n = std::vsnprintf(msg, sizeof(msg), format, args);
    va_end(args);
    if (n > 0) kakiume_diag_log(level, msg);
}

// The yen and ISO backslash keys are numbered among the named keys but type a character.
bool diag_control_code(uint32_t code) {
    return code == ' ' || code < 0x20u ||
        (code >= 0x110000u && code != KAKIUME_KEY_YEN && code != KAKIUME_KEY_INTL_BACKSLASH);
}

const char* diag_code(uint32_t code, char (&buf)[24]) {
    if (diag_control_code(code)) {
        std::snprintf(buf, sizeof(buf), "%u", static_cast<unsigned>(code));
        return buf;
    }
    return "char";
}

constexpr uint64_t kPollIntervalUs = 16000; // Same cadence as the Windows adapter.
constexpr int kPageSize = KAKIUME_CANDIDATE_PAGE;
#ifndef KAKIUME_TOOL_PATH
#define KAKIUME_TOOL_PATH "kakiume-tool"
#endif

// The tool sits at <prefix>/bin/kakiume-tool; the addon at <prefix>/lib/fcitx5/kakiume.so, or at
// <prefix>/lib/<multiarch>/fcitx5/kakiume.so in a distribution package. Look for it above the addon
// (the release tarball is unpacked anywhere), then at the prefix given to cmake.
std::string tool_path() {
    Dl_info info{};
    if (dladdr(reinterpret_cast<void*>(&tool_path), &info) && info.dli_fname) {
        std::string path = info.dli_fname;
        for (int up = 0; up < 4; ++up) {
            const auto slash = path.rfind('/');
            if (slash == std::string::npos) break;
            path.resize(slash);
            const std::string tool = path + "/bin/kakiume-tool";
            if (access(tool.c_str(), X_OK) == 0) return tool;
        }
    }
    return KAKIUME_TOOL_PATH;
}

struct ResultDeleter {
    void operator()(KakiumeResult* result) const { kakiume_result_destroy(result); }
};
using ResultPtr = std::unique_ptr<KakiumeResult, ResultDeleter>;

// What Kakiume's own window shows as a mode's name, or why a mode could not be entered.
// The window as the shared theme has it.
kakiume::CandidateView themed_view(const KakiumeContext* core) {
    kakiume::CandidateView view;
    if (core) view.style = kakiume::candidate_style(kakiume_shared_theme(core));
    return view;
}

kakiume::CandidateView label_view(const KakiumeContext* core) {
    kakiume::CandidateView view = themed_view(core);
    const char* label = core ? kakiume_mode_label(core) : nullptr;
    if (!label || !*label) return view;
    view.failed = kakiume_mode_failed(core) != 0;
    view.mode = !view.failed;
    (view.failed ? view.message : view.title) = label;
    return view;
}

// What it shows for the core's state: a question, else the page of candidates of the selection under
// the focused reading or the mode's name, else the mode's name. `result` is the output the state comes
// with while something is typed, else null.
kakiume::CandidateView candidate_view(const KakiumeContext* core, const KakiumeResult* result) {
    if (!core) return {};
    if (const char* question = kakiume_notice_question(core); question && *question) {
        kakiume::CandidateView view = themed_view(core);
        view.message = question;
        view.question = true;
        return view;
    }
    if (!result || !result->candidate_count) return label_view(core);
    kakiume::CandidateView view = themed_view(core);
    const char* label = kakiume_mode_label(core);
    const bool labelled = label && *label;
    view.failed = labelled && kakiume_mode_failed(core) != 0;
    view.mode = labelled && !view.failed;
    view.title = labelled ? label : result->reading;
    constexpr uintptr_t page = kPageSize;
    const uintptr_t total = result->candidate_count;
    const uintptr_t selected = result->selected < total ? result->selected : 0;
    const uintptr_t first = selected / page * page;
    if (total > page) view.count = std::to_string(selected + 1) + "/" + std::to_string(total);
    for (uintptr_t i = first; i < std::min<uintptr_t>(total, first + page); ++i)
        view.rows.push_back({result->keys[i], result->candidates[i], result->notes[i]});
    view.selected = selected - first;
    return view;
}

// Selection is driven by the core (Space / arrow keys); the candidate window is display only.
class Candidate : public fcitx::CandidateWord {
public:
    // `note` is shown after the text: 半/全, or a dictionary mode's reading.
    Candidate(std::string text, std::string note) : fcitx::CandidateWord(fcitx::Text(std::move(text))) {
        if (!note.empty()) setComment(fcitx::Text(std::move(note)));
    }
    void select(fcitx::InputContext*) const override {}
};

class KakiumeState : public fcitx::InputContextProperty {
public:
    ~KakiumeState() override { reset_core(); }
    void reset_core() {
        if (core) kakiume_context_destroy(core);
        core = nullptr;
        has_preedit = false;
        has_notice = false;
        has_label = false;
        captured.clear();
    }
    KakiumeContext* core = nullptr;
    bool has_preedit = false;
    bool has_notice = false;
    bool has_label = false; // The name of a dictionary mode (or why it could not be entered) is shown.
    bool enabled = false; // Japanese input starts off; survives a fresh core after reset.
    std::string mode;     // The dictionary mode that stays on; survives a fresh core after reset.
    // Physical token -> key as pressed, to rebuild keys the core asks to forward.
    std::unordered_map<uint32_t, fcitx::Key> captured;
};

class KakiumeEngine : public fcitx::InputMethodEngineV2 {
public:
    explicit KakiumeEngine(fcitx::Instance* instance)
        : instance_(instance),
          factory_([](fcitx::InputContext&) { return new KakiumeState(); }),
          window_(instance) {
        instance_->inputContextManager().registerProperty("kakiumeState", &factory_);
        // One status area item: the mode logo (あ/A); clicking it switches the mode. The panel (kimpanel) has
        // one click per item and opens the menu of an item that has one, so the editor pages are not here:
        // they are the actions of kakiume-tool.desktop (right click on the launcher), and the learning pause
        // is on the history page of the tool.
        mode_action_.connect<fcitx::SimpleAction::Activated>([this](fcitx::InputContext* ic) {
            auto* state = ic->propertyFor(&factory_);
            if (!ensure_core(state)) return;
            ResultPtr result(kakiume_set_ime_enabled(state->core, state->enabled ? 0 : 1));
            if (result && result->status == 0) apply(ic, state, *result);
            update_mode(ic, state);
        });
        instance_->userInterfaceManager().registerAction("kakiume-mode", &mode_action_);
        // Keeps the shared worker and model alive while no input context exists.
        keepalive_ = kakiume_context_create();
        if (!keepalive_) {
            KAKIUME_ERROR() << "settings error";
            KAKIUME_DEBUG() << "settings error: " << kakiume_last_error();
            diag_log(KAKIUME_LOG_ERROR, "settings error");
        }
        else if (ResultPtr warmup{kakiume_set_ime_enabled(keepalive_, 1)}) {}
    }
    ~KakiumeEngine() override {
        timer_.reset();
        // The panels' callbacks are this addon's code.
        instance_->inputContextManager().foreach([](fcitx::InputContext* ic) {
            ic->inputPanel().setCustomInputPanelCallback(nullptr);
            return true;
        });
        if (keepalive_) kakiume_context_destroy(keepalive_); // Last context joins the worker.
    }

    void activate(const fcitx::InputMethodEntry&, fcitx::InputContextEvent& event) override {
        auto* ic = event.inputContext();
        ic->statusArea().addAction(fcitx::StatusGroup::InputMethod, &mode_action_);
        update_mode(ic, ic->propertyFor(&factory_));
        restore_label(ic, ic->propertyFor(&factory_));
        diag_log(KAKIUME_LOG_INFO, "activate enabled=%d", ic->propertyFor(&factory_)->enabled ? 1 : 0);
    }

    // The tray shows the mode as the logo (hiragana / direct input); the text stays for the label-only UIs.
    std::string subModeIconImpl(const fcitx::InputMethodEntry&, fcitx::InputContext& ic) override {
        return mode_icon(ic.propertyFor(&factory_)->enabled);
    }

    std::string subModeLabelImpl(const fcitx::InputMethodEntry&, fcitx::InputContext& ic) override {
        return ic.propertyFor(&factory_)->enabled ? "あ" : "A";
    }

    void keyEvent(const fcitx::InputMethodEntry&, fcitx::KeyEvent& event) override {
        auto* ic = event.inputContext();
        follow_settings();
        auto* state = ic->propertyFor(&factory_);
        if (!ensure_core(state)) return; // Host handles keys while the IME is unusable.
        KakiumePhysicalKeyEvent input{};
        if (!kakiume_event_for_key(event.rawKey(), event.isRelease(), &input)) return;
        if (!event.isRelease()) state->captured[input.physical] = event.rawKey();
        // Password/private fields commit without recording conversion history.
        const auto flags = ic->capabilityFlags();
        kakiume_set_sensitive(state->core, flags.test(fcitx::CapabilityFlag::Password) ||
                                               flags.test(fcitx::CapabilityFlag::Sensitive));
        ResultPtr result(kakiume_handle_physical_key(state->core, &input));
        if (!result) {
            KAKIUME_ERROR() << "key dispatch failed";
            KAKIUME_DEBUG() << "key dispatch failed: " << kakiume_last_error();
            diag_log(KAKIUME_LOG_ERROR, "key dispatch failed");
            return;
        }
        bool consumed = result->consumed != 0 && result->status == 0;
        char code_buf[24]{};
        char phys_buf[24]{};
        const char* code_str = diag_code(input.codepoint, code_buf);
        const char* phys_str = diag_code(input.codepoint, phys_buf);
        if (diag_control_code(input.codepoint)) {
            std::snprintf(phys_buf, sizeof(phys_buf), "%u", static_cast<unsigned>(input.physical));
            phys_str = phys_buf;
        }
        diag_log(KAKIUME_LOG_INFO,
                 "key ime=%d kind=%u code=%s mods=%u physical=%s status=%u consumed=%d preedit_bytes=%zu commit_bytes=%zu candidates=%zu",
                 state->enabled ? 1 : 0, input.kind, code_str, input.modifiers, phys_str,
                 result->status, int(result->consumed), strlen(result->preedit), strlen(result->commit), result->candidate_count);
        KAKIUME_DEBUG() << "key kind=" << input.kind << " code=" << code_str << " mods=" << input.modifiers
                        << " physical=" << phys_str << " status=" << result->status
                        << " consumed=" << int(result->consumed) << " preedit_bytes=" << strlen(result->preedit)
                        << " commit_bytes=" << strlen(result->commit) << " candidates=" << result->candidate_count;
        if (result->status == 0) apply(ic, state, *result);
        flush_forward(ic, state);
        if (event.isRelease()) state->captured.erase(input.physical);
        update_mode(ic, state); // ime_on / ime_off bindings.
        schedule_poll(ic, state);
        if (consumed) event.filterAndAccept();
    }

    // Focus loss and input method switches both end here. Clients drop their preedit
    // then, so the core's composition is discarded with a fresh context.
    void reset(const fcitx::InputMethodEntry&, fcitx::InputContextEvent& event) override {
        auto* ic = event.inputContext();
        auto* state = ic->propertyFor(&factory_);
        if (!state->core) return;
        // The mode name stays beside the caret, except when another input method takes over.
        const bool switching = event.type() == fcitx::EventType::InputContextSwitchInputMethod;
        if (state->has_preedit) {
            state->reset_core();
            clear_panel(ic);
            if (!switching) restore_label(ic, state);
        } else {
            for (auto& entry : state->captured) kakiume_cancel_physical_key(state->core, entry.first);
            state->captured.clear();
            kakiume_suspend(state->core);
            if (state->has_notice || state->has_label) {
                state->has_notice = false;
                ic->inputPanel().reset();
                state->has_label = !switching && set_label(ic, state);
                ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
            }
        }
    }

private:
    FCITX_ADDON_DEPENDENCY_LOADER(notifications, instance_->addonManager());
    bool told_settings_error_ = false;

    // Why Kakiume takes no input (a mistake in settings.jsonc, a table or keyevent.lua), once per fcitx5. The
    // reason can quote the user's files: it is shown on screen, not written to the logs.
    void notify_settings_error() {
        if (told_settings_error_) return;
        told_settings_error_ = true;
        // The notification body takes markup ("near <eof>" would vanish).
        std::string reason;
        for (const char c : std::string(kakiume_last_error())) {
            if (c == '&') reason += "&amp;";
            else if (c == '<') reason += "&lt;";
            else if (c == '>') reason += "&gt;";
            else reason += c;
        }
        if (auto* addon = notifications())
            addon->call<fcitx::INotifications::sendNotification>(
                "Kakiume", 0, "fcitx_kakiume_direct", "Kakiume の設定を読み込めません", reason,
                std::vector<std::string>{}, -1, fcitx::NotificationActionCallback{},
                fcitx::NotificationClosedCallback{});
    }

    // Changed settings were read: the cores in which nothing is typed take them too, so that none keeps a
    // replaced dictionary or model. The others do at their next input.
    void follow_settings() {
        const uint64_t generation = kakiume_settings_generation();
        if (generation == settings_generation_) return;
        settings_generation_ = generation;
        if (!keepalive_) keepalive_ = kakiume_context_create(); // Started while the settings could not be read.
        kakiume_context_follow(keepalive_);
        instance_->inputContextManager().foreach([this](fcitx::InputContext* ic) {
            kakiume_context_follow(ic->propertyFor(&factory_)->core);
            return true;
        });
    }

    bool ensure_core(KakiumeState* state) {
        if (state->core) return true;
        state->core = kakiume_context_create();
        if (!state->core) {
            KAKIUME_ERROR() << "cannot create context";
            KAKIUME_DEBUG() << "cannot create context: " << kakiume_last_error();
            diag_log(KAKIUME_LOG_ERROR, "cannot create context");
            notify_settings_error();
        }
        else {
            if (!state->enabled) {
                ResultPtr off(kakiume_set_ime_enabled(state->core, 0)); // Nothing to commit yet.
            }
            if (!state->mode.empty() && !kakiume_set_mode(state->core, state->mode.c_str()))
                state->mode.clear();
        }
        return state->core != nullptr;
    }

    // Shows the panel in Kakiume's own window where there is one; fcitx5's window shows the panel elsewhere.
    // Set each time the panel is filled: InputPanel::reset() drops it.
    void use_own_window(fcitx::InputContext* ic, kakiume::CandidateView view) {
        if (!window_.usable(ic)) return;
        ic->inputPanel().setCustomInputPanelCallback(
            [this, view = std::move(view)](fcitx::InputContext* shown) { window_.show(shown, view); });
    }

    // Puts the name of the dictionary mode above the candidates; false when there is none.
    bool set_label(fcitx::InputContext* ic, KakiumeState* state) {
        const char* label = state->core ? kakiume_mode_label(state->core) : nullptr;
        if (!label || !*label) return false;
        ic->inputPanel().setAuxUp(fcitx::Text(label));
        use_own_window(ic, label_view(state->core));
        return true;
    }

    // Shows the mode name of an input context that is not composing (focus gained again).
    void restore_label(fcitx::InputContext* ic, KakiumeState* state) {
        if (state->has_preedit || state->has_notice) return;
        if (!state->core && (state->mode.empty() || !ensure_core(state))) return;
        if (!set_label(ic, state)) return;
        state->has_label = true;
        ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
    }

    static std::string mode_icon(bool enabled) {
        return enabled ? "fcitx_kakiume_hiragana" : "fcitx_kakiume_direct";
    }

    void update_mode(fcitx::InputContext* ic, KakiumeState* state) {
        if (state->core) state->enabled = kakiume_ime_enabled(state->core) != 0;
        mode_action_.setIcon(mode_icon(state->enabled));
        mode_action_.setShortText(state->enabled ? "あ" : "A");
        mode_action_.setLongText(state->enabled ? "ひらがな" : "英数");
        mode_action_.update(ic);
        ic->updateUserInterface(fcitx::UserInterfaceComponent::StatusArea);
    }

    void clear_panel(fcitx::InputContext* ic) {
        ic->inputPanel().reset();
        ic->updatePreedit();
        ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
    }

    void apply(fcitx::InputContext* ic, KakiumeState* state, const KakiumeResult& result) {
        if (result.commit && *result.commit) ic->commitString(result.commit);
        auto& panel = ic->inputPanel();
        panel.reset();
        // A question from the core (the forget_last confirmation) goes above the
        // candidates; the core takes the next key as the answer.
        const char* notice = state->core ? kakiume_notice(state->core) : nullptr;
        const bool noticing = notice && *notice;
        const bool was_labelled = state->has_label;
        state->has_label = !noticing && set_label(ic, state);
        if (noticing) panel.setAuxUp(fcitx::Text(notice));
        if (state->core) state->mode = kakiume_current_mode(state->core);
        // register_word (Ctrl>F7): the tool's small window, with the word filled in.
        if (const char* reading = nullptr, *surface = nullptr;
            state->core && kakiume_take_registration(state->core, &reading, &surface))
            fcitx::startProcess({tool_path(), "--register", "--reading", reading, "--surface", surface});
        const bool was_composing = state->has_preedit;
        const bool was_noticing = state->has_notice;
        const bool composing = result.preedit && *result.preedit;
        state->has_preedit = composing;
        state->has_notice = noticing;
        if (composing) {
            fcitx::Text text = kakiume_preedit_text(result);
            if (ic->capabilityFlags().test(fcitx::CapabilityFlag::Preedit)) panel.setClientPreedit(text);
            else panel.setPreedit(text);
            if (result.candidate_count) {
                auto list = std::make_unique<fcitx::CommonCandidateList>();
                list->setPageSize(kPageSize);
                list->setLayoutHint(fcitx::CandidateLayoutHint::Vertical); // One candidate per line.
                // The keys the core picks candidates with (candidate_1..), by place on the page.
                std::vector<std::string> labels;
                for (uintptr_t i = 0; i < std::min<uintptr_t>(result.candidate_count, kPageSize); ++i)
                    labels.push_back(*result.keys[i] ? std::string(result.keys[i]) + " " : std::string());
                list->setLabels(labels);
                for (uintptr_t i = 0; i < result.candidate_count; ++i)
                    list->append<Candidate>(result.candidates[i], result.notes[i]);
                // `setCursorIndex` is an index within the current page and throws (fcitx5 then aborts) for
                // kPageSize or more, which F6-F10 reach by choosing a script far down the list: show the
                // page that holds the selection first.
                if (result.selected < result.candidate_count) {
                    const int selected = static_cast<int>(result.selected);
                    list->setPage(selected / kPageSize);
                    list->setCursorIndex(selected % kPageSize);
                }
                panel.setCandidateList(std::move(list));
            }
        }
        // Leave the client's text input alone when there was and is no composition;
        // empty preedit updates on idle keys can make Wayland/IM clients reset.
        if (was_composing || composing) ic->updatePreedit();
        if (was_composing || composing || was_noticing || noticing || was_labelled || state->has_label) {
            use_own_window(ic, candidate_view(state->core, composing ? &result : nullptr));
            ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
        }
    }

    // Core-requested replays (held modifiers, passthrough shortcuts) go back to the
    // client after the result has been applied. fcitx5 does not re-deliver them to the IME.
    void flush_forward(fcitx::InputContext* ic, KakiumeState* state) {
        KakiumeForwardEvent forward{};
        while (kakiume_take_forward_event(state->core, &forward)) {
            if (forward.physical == 0) { // A key the core made up (chord layouts' Enter/Tab).
                fcitx::Key key = kakiume_virtual_key(forward.codepoint, forward.modifiers);
                if (key.isValid()) ic->forwardKey(key, forward.kind == KAKIUME_KEY_UP);
                else {
                    KAKIUME_ERROR() << "no key for virtual code";
                    diag_log(KAKIUME_LOG_WARN, "no key for virtual code");
                }
                continue;
            }
            auto it = state->captured.find(forward.physical);
            if (it == state->captured.end()) {
                KAKIUME_ERROR() << "forward for unknown key token";
                diag_log(KAKIUME_LOG_WARN, "forward for unknown key token");
                continue;
            }
            fcitx::Key base = it->second;
            ic->forwardKey(fcitx::Key(base.sym(), kakiume_key_states(forward.modifiers), base.code()),
                           forward.kind == KAKIUME_KEY_UP);
        }
    }

    // Poll on the UI thread while the core waits for inference (focused context only).
    void schedule_poll(fcitx::InputContext* ic, KakiumeState* state) {
        if (!state->core || !kakiume_has_pending(state->core)) return;
        pending_ = ic->uuid();
        if (timer_) {
            timer_->setNextInterval(kPollIntervalUs);
            timer_->setOneShot();
            return;
        }
        timer_ = instance_->eventLoop().addTimeEvent(
            CLOCK_MONOTONIC, fcitx::now(CLOCK_MONOTONIC) + kPollIntervalUs, 0,
            [this](fcitx::EventSourceTime* source, uint64_t) {
                poll();
                (void)source;
                return true;
            });
        timer_->setOneShot();
    }

    void poll() {
        auto* ic = instance_->inputContextManager().findByUUID(pending_);
        if (!ic || !ic->hasFocus()) return;
        auto* state = ic->propertyFor(&factory_);
        if (!state->core) return;
        ResultPtr result(kakiume_poll(state->core));
        if (result && result->status == 0) apply(ic, state, *result);
        if (kakiume_has_pending(state->core)) {
            timer_->setNextInterval(kPollIntervalUs);
            timer_->setOneShot();
        }
    }

    fcitx::Instance* instance_;
    fcitx::LambdaInputContextPropertyFactory<KakiumeState> factory_;
    kakiume::CandidateWindow window_;
    fcitx::SimpleAction mode_action_;
    KakiumeContext* keepalive_ = nullptr;
    uint64_t settings_generation_ = 0; // Of the settings the idle cores were last brought to.
    std::unique_ptr<fcitx::EventSourceTime> timer_;
    fcitx::ICUUID pending_{};
};

class KakiumeFactory : public fcitx::AddonFactory {
public:
    fcitx::AddonInstance* create(fcitx::AddonManager* manager) override {
        return new KakiumeEngine(manager->instance());
    }
};

} // namespace

FCITX_ADDON_FACTORY_V2_BACKWARDS(kakiume, KakiumeFactory)
