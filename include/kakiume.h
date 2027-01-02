#ifndef KAKIUME_H
#define KAKIUME_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Keep declarations in sync with core/src/lib.rs and core/src/keyboard.rs.
 * Strings are UTF-8. A context must not be used concurrently or after destruction.
 * Result and its strings are valid until kakiume_result_destroy; do not free them yourself.
 */
typedef struct KakiumeContext KakiumeContext;

enum {
    KAKIUME_TEXT = 0,       /* Decoded character; bypasses bindings. See handle_key below. */
    KAKIUME_KEY_DOWN = 3, /* codepoint: A-Z, digit, layout-resolved Unicode symbol, or named key */
    KAKIUME_KEY_UP = 4
};
/* Enter/Backspace/etc. are named physical keys, not dedicated event kinds.
 * Lua bindings/commands decide editing actions; default may forward to the host. */
/* Symbol names refer to characters, not physical OEM key positions. */
#define KAKIUME_KEY_INTL_BACKSLASH 0x110000u
#define KAKIUME_KEY_YEN 0x110030u /* The yen key of a JIS keyboard, not the backslash (ro) key */
#define KAKIUME_KEY_ENTER 0x110001u
#define KAKIUME_KEY_BACKSPACE 0x110002u
#define KAKIUME_KEY_ESCAPE 0x110003u
#define KAKIUME_KEY_UP_ARROW 0x110004u
#define KAKIUME_KEY_DOWN_ARROW 0x110005u
#define KAKIUME_KEY_LEFT_ARROW 0x110006u
#define KAKIUME_KEY_RIGHT_ARROW 0x110007u
#define KAKIUME_KEY_MUHENKAN 0x110008u /* Windows VK_NONCONVERT */
#define KAKIUME_KEY_HENKAN 0x110009u /* Windows VK_CONVERT */
#define KAKIUME_KEY_TAB 0x11000au
#define KAKIUME_KEY_DELETE 0x11000bu
#define KAKIUME_KEY_HOME 0x11000cu
#define KAKIUME_KEY_END 0x11000du
#define KAKIUME_KEY_PAGEUP 0x11000eu
#define KAKIUME_KEY_PAGEDOWN 0x11000fu
#define KAKIUME_KEY_INSERT 0x110010u
#define KAKIUME_KEY_ZENHAN 0x110011u
#define KAKIUME_KEY_SHIFT 0x110020u
#define KAKIUME_KEY_CTRL 0x110021u
#define KAKIUME_KEY_ALT 0x110022u
#define KAKIUME_KEY_WIN 0x110023u
#define KAKIUME_KEY_LSHIFT 0x110024u
#define KAKIUME_KEY_RSHIFT 0x110025u
#define KAKIUME_KEY_LCTRL 0x110026u
#define KAKIUME_KEY_RCTRL 0x110027u
#define KAKIUME_KEY_LALT 0x110028u
#define KAKIUME_KEY_RALT 0x110029u
#define KAKIUME_KEY_LWIN 0x11002au
#define KAKIUME_KEY_RWIN 0x11002bu
#define KAKIUME_KEY_F1 0x110100u /* F2..F24 = F1 + 1..23 */

enum {
    KAKIUME_MOD_SHIFT = 1,
    KAKIUME_MOD_CTRL = 2,
    KAKIUME_MOD_ALT = 4,
    KAKIUME_MOD_WIN = 8
};

typedef struct KakiumeKeyEvent {
    uint32_t kind;
    uint32_t codepoint;
    uint32_t modifiers; /* KAKIUME_MOD_* bitmask. Nonzero TEXT passes through. */
} KakiumeKeyEvent;

/* Physical is an opaque stable adapter token, retained until key-up even if
 * layout/modifiers change. A known token reuses the original down's key code.
 * Base is the key without Shift (the key that types `#` with Shift has base '3'); 0 when the
 * adapter does not know it. A kana table that tells Shift+3 from 3 needs it (shiftMode). */
typedef struct KakiumePhysicalKeyEvent {
    uint32_t kind;
    uint32_t codepoint;
    uint32_t modifiers;
    uint32_t physical;
    uint32_t base;
} KakiumePhysicalKeyEvent;
typedef KakiumePhysicalKeyEvent KakiumeForwardEvent;

/* The candidates one page of the window shows; candidate_1.. count in that page. */
#define KAKIUME_CANDIDATE_PAGE 10

typedef struct KakiumeResult {
    uint32_t status;    /* 0: success, 1: invalid event */
    uint8_t consumed;   /* 0: host should handle key, 1: handled */
    char *preedit;      /* current preedit; empty string if none */
    char *commit;       /* text to commit now; empty string if none */
    char **candidates;  /* alternatives for the focused segment, NULL if none */
    uintptr_t candidate_count;
    uintptr_t selected; /* index in candidates */
    char *segment;      /* Reading boundary metadata. */
    uintptr_t focus_start; /* UTF-8 byte offset of focused conversion text in preedit; 0 otherwise. */
    uintptr_t focus_len;   /* UTF-8 byte length; 0 outside conversion. */
    char *reading;         /* reading of the focused clause; empty outside conversion */
    char **notes;          /* candidate_count entries to show beside them: "半", "全", a dictionary
                              mode's reading, or empty */
    char **keys;           /* candidate_count entries: the key that selects each, as assigned in
                              bindings.tsv (candidate_1..); empty when none is */
} KakiumeResult;

typedef enum KakiumeUnderline {
    KAKIUME_UNDERLINE_NONE = 0,
    KAKIUME_UNDERLINE_SOLID = 1,
    KAKIUME_UNDERLINE_DOTTED = 2,
    KAKIUME_UNDERLINE_BOLD = 3,
    KAKIUME_UNDERLINE_WAVY = 4,
    KAKIUME_UNDERLINE_BOLD_WAVY = 5
} KakiumeUnderline;

typedef struct KakiumeStyle {
    uint32_t foreground; /* #RRGGBB */
    uint32_t background;
    uint8_t has_foreground;
    uint8_t has_background;
    uint8_t underline; /* KakiumeUnderline. Reuses tail padding; sizeof remains 12. */
} KakiumeStyle;

KakiumeStyle kakiume_get_style(const KakiumeContext *context, uint8_t converting);

/* Loads settings.jsonc of the data folder (~/.3pino-works/kakiume, or ~/.kakiume until the tool has moved it)
 * once per process. A romaji table/path is required.
 * Returns NULL if configuration/files are missing or invalid, or on internal error.
 */
KakiumeContext *kakiume_context_create(void);
/* Explicit UTF-8 settings path; missing file is an error. */
KakiumeContext *kakiume_context_create_with_settings(const char *path);
/* UTF-8 error text for failed context creation, Lua execution, or backend
 * fallback after polling; valid until the next creation, key dispatch or poll on this thread. Empty on success; do not free.
 */
const char *kakiume_last_error(void);
void kakiume_context_destroy(KakiumeContext *context);
/* A context of kakiume_context_create takes changed settings, tables and
 * dictionaries at the input which starts next. The generation counts how often
 * other settings took the place of those read before: when it has changed, call
 * kakiume_context_follow for the other contexts, so that none keeps a replaced
 * dictionary or model. It leaves a context in which something is typed. */
uint64_t kakiume_settings_generation(void);
void kakiume_context_follow(KakiumeContext *context);
/* Pure delivery preflight; does not run Lua. Pass-through events must ALSO be
 * delivered to handle_key for ownership tracking. TSF should request actual
 * callbacks for all supported events, not execute Lua in its test callbacks. */
uint8_t kakiume_would_consume(const KakiumeContext *context, const KakiumeKeyEvent *event);
/* Valid pointers and serialized calls are required; NULL on internal error.
 * KEY_DOWN/KEY_UP without physical tokens identify presses by key code.
 * TEXT: no bindings or held-key synthesis. With IME on and modifiers==0 it
 * calls before/after/keyevent; otherwise it passes through without Lua.
 * Lua callback errors preserve editor state, return status 0, and set last_error.
 * Do not send both physical input and its decoded TEXT as duplicate input. */
KakiumeResult *kakiume_handle_key(KakiumeContext *context, const KakiumeKeyEvent *event);
KakiumeResult *kakiume_handle_physical_key(KakiumeContext *, const KakiumePhysicalKeyEvent *);
/* Collect after applying a successful result; deliver outside the host edit lock.
 * Preserve order, tag injections to bypass recapture, never replay twice. Returns 0
 * when empty or given NULL. The adapter owns delivery/UIPI failure handling. */
uint8_t kakiume_take_forward_event(KakiumeContext *, KakiumeForwardEvent *);
/* Lost release: discard without firing Lua/bindings or committing text. */
void kakiume_cancel_physical_key(KakiumeContext *, uint32_t physical);
/* Poll on the UI thread (e.g. every 16 ms while has_pending is true).
 * NULL means no display change, not failure. Updates never commit or consume keys.
 * Destroy returned results normally. Backend fallback diagnostics use last_error().
 */
KakiumeResult *kakiume_poll(KakiumeContext *context);
uint8_t kakiume_has_pending(const KakiumeContext *context);
/* Invalidate inference and pending strokes/repeats on focus loss; keeps preedit.
 * Delivery obligations for already forwarded presses are retained. */
void kakiume_suspend(KakiumeContext *context);
/* Password/PIN/private field: while nonzero, commits do not record conversion
 * history. Default 0. */
void kakiume_set_sensitive(KakiumeContext *context, uint8_t sensitive);
/* The host committed the composition on its own (Windows applications whose IMM
 * layer takes Enter before the IME): learns it like an Enter commit and discards
 * the composition. A reading a table mode shows as typed is not learned. The
 * committed text is not returned. */
void kakiume_learn_external_commit(KakiumeContext *context);
/* A question waiting for an answer (UTF-8; "" when none), e.g. the confirmation of
 * the forget_last command. Adapters show it beside the caret after every result and
 * hide it when it is empty. The core takes the next key as the answer (Enter or Y
 * accept, anything else declines) and does not return it to the host. The pointer
 * is valid until the next call on this context; do not free it. */
const char *kakiume_notice(const KakiumeContext *context);
/* The question of kakiume_notice without how to answer it, for a window which draws
 * the keys (Enter, Y) itself. */
const char *kakiume_notice_question(const KakiumeContext *context);
/* What to show beside the caret about dictionary modes (UTF-8): the name of the
 * mode that is on, or why one could not be entered (until the next key); "" when
 * there is nothing to show. Adapters show it after every result, above the
 * candidates; a kakiume_notice question takes its place. The pointer is valid
 * until the next call on this context; do not free it. */
const char *kakiume_mode_label(const KakiumeContext *context);
/* The shared theme (~/.3pino-works/shared) for the candidate window: only what it changes of
 * the designed one. A colour is KAKIUME_SHARED_COLOR | 0xRRGGBB, or 0: as designed. */
#define KAKIUME_SHARED_COLOR 0x01000000u
typedef struct KakiumeSharedColors {
    uint32_t back, band, border, text, muted, accent, soft, danger, key;
} KakiumeSharedColors;
typedef struct KakiumeSharedTheme {
    KakiumeSharedColors light, dark;
    int32_t radius;       /* the window's corners in pixels; -1: as designed */
    int32_t radius_small; /* those of rows and keys; -1: as designed */
    const char *font;     /* UTF-8 family names, comma-separated, unquoted; "": as designed */
} KakiumeSharedTheme;
/* Read when the context is made and when an input starts; only contexts of
 * kakiume_context_create have one. The pointer is valid until the next call on this context;
 * NULL for a NULL context. */
const KakiumeSharedTheme *kakiume_shared_theme(const KakiumeContext *context);
/* For a program which draws the candidate window without a context (kakiume-preview): the shared theme as the
 * files say now, and what the window takes from it as lines of UTF-8 text. Each is valid until the next call of
 * the same function on this thread. */
const KakiumeSharedTheme *kakiume_theme_now(void);
const char *kakiume_theme_report(void);
/* 1 when `3pino-works kakiume` is there, for the names kakiume-preview prints. Starts a program. */
uint8_t kakiume_pinohub_commands(void);
/* 1 while kakiume_mode_label says why a mode could not be entered, not a mode's name. */
uint8_t kakiume_mode_failed(const KakiumeContext *context);
/* The mode that stays on until it is left ("" for none, a one-commit mode or a
 * held-key mode), and giving it to a context that replaces this one.
 * kakiume_set_mode takes an idle context; "" leaves the mode. 1 on success. */
const char *kakiume_current_mode(const KakiumeContext *context);
uint8_t kakiume_set_mode(KakiumeContext *context, const char *name);
/* A word the user asked to register (the register_word command, Ctrl>F7). Returns
 * 1 once per request and sets *reading and *surface (UTF-8, either may be ""); 0
 * when there is none. The strings are valid until the next call on this context;
 * do not free them. Adapters then run `kakiume-tool --register --reading ...
 * --surface ...`. */
uint8_t kakiume_take_registration(KakiumeContext *context, const char **reading, const char **surface);
/* Japanese input on (1) or off (0). A mode entered while it was off keeps it off. */
uint8_t kakiume_ime_enabled(const KakiumeContext *context);
/* Switch from outside the key bindings. Turning input off
 * commits the composition. Apply the result like a key result; NULL on error. */
KakiumeResult *kakiume_set_ime_enabled(KakiumeContext *context, uint8_t enabled);
/* Learning paused for every process sharing the history: 1 paused, 0 learning,
 * 2 learning disabled. The history is still used while paused. */
uint8_t kakiume_learning_paused(const KakiumeContext *context);
/* Returns 1 on success; 0 when learning is disabled or the journal cannot be
 * written (kakiume_last_error). */
uint8_t kakiume_set_learning_paused(KakiumeContext *context, uint8_t paused);
/* Diagnostic log levels matching kakiume_diag_log. */
enum {
    KAKIUME_LOG_INFO = 0,
    KAKIUME_LOG_WARN = 1,
    KAKIUME_LOG_ERROR = 2
};
/* Always-on bounded diagnostic log (~/.3pino-works/kakiume/app/logs). Never pass typed text,
 * error messages or secrets. */
void kakiume_diag_log(uint32_t level, const char *message);
void kakiume_result_destroy(KakiumeResult *result);

#ifdef __cplusplus
}
#endif
#endif
