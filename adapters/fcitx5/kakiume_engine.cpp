// fcitx5 input method engine for kakiume. All conversion logic lives in the Rust
// core (C ABI, include/kakiume.h); this file only translates between fcitx5 and it.
#include <dlfcn.h>
#include <string.h>
#include <unistd.h>
#include <time.h>

#include <memory>
#include <string>
#include <unordered_map>
#include <utility>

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
#include <fcitx/menu.h>
#include <fcitx/statusarea.h>
#include <fcitx/userinterfacemanager.h>

#include "key_mapping.h"
#include "preedit_text.h"

namespace {

FCITX_DEFINE_LOG_CATEGORY(kakiume_log, "kakiume");
#define KAKIUME_ERROR() FCITX_LOGC(kakiume_log, Error)
// Debug logs never contain typed text or preedit contents, only codes and sizes.
#define KAKIUME_DEBUG() FCITX_LOGC(kakiume_log, Debug)

constexpr uint64_t kPollIntervalUs = 16000; // Same cadence as the Windows adapter.
constexpr int kPageSize = 10;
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

// Selection is driven by the core (Space / arrow keys); the candidate window is display only.
class Candidate : public fcitx::CandidateWord {
public:
    explicit Candidate(std::string text) : fcitx::CandidateWord(fcitx::Text(std::move(text))) {}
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
        captured.clear();
    }
    KakiumeContext* core = nullptr;
    bool has_preedit = false;
    bool has_notice = false;
    bool enabled = false; // Japanese input starts off; survives a fresh core after reset.
    // Physical token -> key as pressed, to rebuild keys the core asks to forward.
    std::unordered_map<uint32_t, fcitx::Key> captured;
};

class KakiumeEngine : public fcitx::InputMethodEngineV2 {
public:
    explicit KakiumeEngine(fcitx::Instance* instance)
        : instance_(instance),
          factory_([](fcitx::InputContext&) { return new KakiumeState(); }) {
        instance_->inputContextManager().registerProperty("kakiumeState", &factory_);
        // One status area item: the mode logo (あ/A), whose menu holds the mode switch, the editor pages and
        // the learning pause. (Two items, one to switch and one for the menu, crowded the tray.)
        mode_switch_.setCheckable(true);
        mode_switch_.connect<fcitx::SimpleAction::Activated>([this](fcitx::InputContext* ic) {
            auto* state = ic->propertyFor(&factory_);
            if (!ensure_core(state)) return;
            ResultPtr result(kakiume_set_ime_enabled(state->core, state->enabled ? 0 : 1));
            if (result && result->status == 0) apply(ic, state, *result);
            update_mode(ic, state);
        });
        instance_->userInterfaceManager().registerAction("kakiume-mode-switch", &mode_switch_);
        tool_menu_.addAction(&mode_switch_);
        separator_.setSeparator(true);
        instance_->userInterfaceManager().registerAction("kakiume-separator", &separator_);
        tool_menu_.addAction(&separator_);
        // The history / user dictionary editor.
        const std::pair<fcitx::SimpleAction*, const char*> tools[] = {
            {&history_action_, "history"}, {&dictionary_action_, "dictionary"}, {&settings_action_, "settings"}};
        history_action_.setShortText("学習履歴...");
        dictionary_action_.setShortText("ユーザー辞書...");
        settings_action_.setShortText("設定...");
        for (const auto& [action, page] : tools) {
            std::string name = page;
            action->connect<fcitx::SimpleAction::Activated>([name](fcitx::InputContext*) {
                fcitx::startProcess({tool_path(), "--page", name});
            });
            instance_->userInterfaceManager().registerAction("kakiume-tool-" + name, action);
            tool_menu_.addAction(action);
        }
        // Pause learning for every app sharing the history; unavailable while
        // learning is disabled.
        pause_action_.setShortText("学習を一時停止");
        pause_action_.setCheckable(true);
        pause_action_.connect<fcitx::SimpleAction::Activated>([this](fcitx::InputContext* ic) {
            auto* state = ic->propertyFor(&factory_);
            if (!ensure_core(state)) return;
            uint8_t paused = kakiume_learning_paused(state->core);
            if (paused > 1) return;
            if (!kakiume_set_learning_paused(state->core, paused ? 0 : 1))
                KAKIUME_ERROR() << "cannot change learning pause: " << kakiume_last_error();
            update_pause(ic, state);
        });
        instance_->userInterfaceManager().registerAction("kakiume-pause-learning", &pause_action_);
        tool_menu_.addAction(&pause_action_);
        mode_action_.setMenu(&tool_menu_);
        instance_->userInterfaceManager().registerAction("kakiume-mode", &mode_action_);
        // Keeps the shared worker and model alive while no input context exists.
        keepalive_ = kakiume_context_create();
        if (!keepalive_) KAKIUME_ERROR() << "settings error: " << kakiume_last_error();
    }
    ~KakiumeEngine() override {
        timer_.reset();
        if (keepalive_) kakiume_context_destroy(keepalive_); // Last context joins the worker.
    }

    void activate(const fcitx::InputMethodEntry&, fcitx::InputContextEvent& event) override {
        auto* ic = event.inputContext();
        ic->statusArea().addAction(fcitx::StatusGroup::InputMethod, &mode_action_);
        update_mode(ic, ic->propertyFor(&factory_));
        update_pause(ic, ic->propertyFor(&factory_));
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
            KAKIUME_ERROR() << "key dispatch failed: " << kakiume_last_error();
            return;
        }
        bool consumed = result->consumed != 0 && result->status == 0;
        KAKIUME_DEBUG() << "key kind=" << input.kind << " code=" << input.codepoint << " mods=" << input.modifiers
                        << " physical=" << input.physical << " status=" << result->status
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
        if (state->has_preedit) {
            state->reset_core();
            clear_panel(ic);
        } else {
            for (auto& entry : state->captured) kakiume_cancel_physical_key(state->core, entry.first);
            state->captured.clear();
            kakiume_suspend(state->core);
            if (state->has_notice) {
                state->has_notice = false;
                ic->inputPanel().reset();
                ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
            }
        }
    }

private:
    bool ensure_core(KakiumeState* state) {
        if (state->core) return true;
        state->core = kakiume_context_create();
        if (!state->core) KAKIUME_ERROR() << "cannot create context: " << kakiume_last_error();
        else if (!state->enabled) {
            ResultPtr off(kakiume_set_ime_enabled(state->core, 0)); // Nothing to commit yet.
        }
        return state->core != nullptr;
    }

    void update_pause(fcitx::InputContext* ic, KakiumeState* state) {
        // Before the first key there is no core yet: show the plain item.
        uint8_t paused = state->core ? kakiume_learning_paused(state->core) : 0;
        pause_action_.setChecked(paused == 1);
        pause_action_.setShortText(paused > 1 ? "学習を一時停止（学習は無効）" : "学習を一時停止");
        pause_action_.update(ic);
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
        mode_switch_.setChecked(state->enabled);
        mode_switch_.setShortText("日本語で入力する");
        mode_switch_.update(ic);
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
        if (noticing) panel.setAuxUp(fcitx::Text(notice));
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
                list->setLabels({""}); // Numbers are typed into the core, never used to pick candidates.
                for (uintptr_t i = 0; i < result.candidate_count; ++i)
                    list->append<Candidate>(result.candidates[i]);
                if (result.selected < result.candidate_count) list->setCursorIndex(static_cast<int>(result.selected));
                panel.setCandidateList(std::move(list));
            }
        }
        // Leave the client's text input alone when there was and is no composition;
        // empty preedit updates on idle keys can make Wayland/IM clients reset.
        if (was_composing || composing) ic->updatePreedit();
        if (was_composing || composing || was_noticing || noticing)
            ic->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
    }

    // Core-requested replays (held modifiers, passthrough shortcuts) go back to the
    // client after the result has been applied. fcitx5 does not re-deliver them to the IME.
    void flush_forward(fcitx::InputContext* ic, KakiumeState* state) {
        KakiumeForwardEvent forward{};
        while (kakiume_take_forward_event(state->core, &forward)) {
            if (forward.physical == 0) { // A key the core made up (chord layouts' Enter/Tab).
                fcitx::Key key = kakiume_virtual_key(forward.codepoint, forward.modifiers);
                if (key.isValid()) ic->forwardKey(key, forward.kind == KAKIUME_KEY_UP);
                else KAKIUME_ERROR() << "no key for virtual code " << forward.codepoint;
                continue;
            }
            auto it = state->captured.find(forward.physical);
            if (it == state->captured.end()) {
                KAKIUME_ERROR() << "forward for unknown key token " << forward.physical;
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
    fcitx::SimpleAction mode_action_, mode_switch_;
    fcitx::SimpleAction separator_, history_action_, dictionary_action_, settings_action_, pause_action_;
    fcitx::Menu tool_menu_;
    KakiumeContext* keepalive_ = nullptr;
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
