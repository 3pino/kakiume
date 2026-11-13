// fcitx5 input method engine for kakiume. All conversion logic lives in the Rust
// core (C ABI, include/kakiume.h); this file only translates between fcitx5 and it.
#include <string.h>
#include <time.h>

#include <memory>
#include <unordered_map>
#include <utility>

#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/event.h>
#include <fcitx-utils/eventloopinterface.h>
#include <fcitx-utils/log.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputcontextproperty.h>
#include <fcitx/inputmethodengine.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>

#include "key_mapping.h"
#include "preedit_text.h"

namespace {

FCITX_DEFINE_LOG_CATEGORY(kakiume_log, "kakiume");
#define KAKIUME_ERROR() FCITX_LOGC(kakiume_log, Error)
// Debug logs never contain typed text or preedit contents, only codes and sizes.
#define KAKIUME_DEBUG() FCITX_LOGC(kakiume_log, Debug)

constexpr uint64_t kPollIntervalUs = 16000; // Same cadence as the Windows adapter.
constexpr int kPageSize = 9;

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
        captured.clear();
    }
    KakiumeContext* core = nullptr;
    bool has_preedit = false;
    // Physical token -> key as pressed, to rebuild keys the core asks to forward.
    std::unordered_map<uint32_t, fcitx::Key> captured;
};

class KakiumeEngine : public fcitx::InputMethodEngineV2 {
public:
    explicit KakiumeEngine(fcitx::Instance* instance)
        : instance_(instance),
          factory_([](fcitx::InputContext&) { return new KakiumeState(); }) {
        instance_->inputContextManager().registerProperty("kakiumeState", &factory_);
        // Keeps the shared worker and model alive while no input context exists.
        keepalive_ = kakiume_context_create();
        if (!keepalive_) KAKIUME_ERROR() << "settings error: " << kakiume_last_error();
    }
    ~KakiumeEngine() override {
        timer_.reset();
        if (keepalive_) kakiume_context_destroy(keepalive_); // Last context joins the worker.
    }

    void keyEvent(const fcitx::InputMethodEntry&, fcitx::KeyEvent& event) override {
        auto* ic = event.inputContext();
        auto* state = ic->propertyFor(&factory_);
        if (!ensure_core(state)) return; // Host handles keys while the IME is unusable.
        KakiumePhysicalKeyEvent input{};
        if (!kakiume_event_for_key(event.rawKey(), event.isRelease(), &input)) return;
        if (!event.isRelease()) state->captured[input.physical] = event.rawKey();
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
        }
    }

private:
    bool ensure_core(KakiumeState* state) {
        if (state->core) return true;
        state->core = kakiume_context_create();
        if (!state->core) KAKIUME_ERROR() << "cannot create context: " << kakiume_last_error();
        return state->core != nullptr;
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
        const bool composing = result.preedit && *result.preedit;
        state->has_preedit = composing;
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
        ic->updatePreedit();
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
