#ifndef KAKIUME_H
#define KAKIUME_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ABI v0: keep declarations in sync with core/src/lib.rs.
 * Strings are UTF-8. A context must not be used concurrently or after destruction.
 * Result and its strings are valid until kakiume_result_destroy; do not free them yourself.
 */
typedef struct KakiumeContext KakiumeContext;

enum {
    KAKIUME_TEXT = 0,       /* codepoint: Unicode scalar value */
    KAKIUME_KEY_DOWN = 3, /* codepoint: A-Z, digit, layout-resolved Unicode symbol, or named key */
    KAKIUME_KEY_UP = 4
};
/* Enter and Backspace use KEY_DOWN/KEY_UP with the named key codes below;
 * their actions come exclusively from Lua bindings (event kinds 1/2 are obsolete). */
/* Symbol names refer to characters, not physical OEM key positions. */
#define KAKIUME_KEY_INTL_BACKSLASH 0x110000u
#define KAKIUME_KEY_ENTER 0x110001u
#define KAKIUME_KEY_BACKSPACE 0x110002u
#define KAKIUME_KEY_ESCAPE 0x110003u
#define KAKIUME_KEY_UP_ARROW 0x110004u
#define KAKIUME_KEY_DOWN_ARROW 0x110005u
#define KAKIUME_KEY_LEFT_ARROW 0x110006u
#define KAKIUME_KEY_RIGHT_ARROW 0x110007u
#define KAKIUME_KEY_MUHENKAN 0x110008u /* Windows VK_NONCONVERT */
#define KAKIUME_KEY_HENKAN 0x110009u /* Windows VK_CONVERT */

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

typedef struct KakiumeResult {
    uint32_t status;    /* 0: success, 1: invalid event */
    uint8_t consumed;   /* 0: host should handle key, 1: handled */
    char *preedit;      /* current preedit; empty string if none */
    char *commit;       /* text to commit now; empty string if none */
    char **candidates;  /* alternatives for the focused segment, NULL if none */
    uintptr_t candidate_count;
    uintptr_t selected; /* index in candidates */
    char *segment;      /* Reading boundary metadata; not shown by Windows candidate UI. */
    uintptr_t focus_start; /* UTF-8 byte offset of focused conversion text in preedit; 0 otherwise. */
    uintptr_t focus_len;   /* UTF-8 byte length; 0 outside conversion. */
} KakiumeResult;

typedef struct KakiumeStyle {
    uint32_t foreground; /* #RRGGBB */
    uint32_t background;
    uint8_t has_foreground;
    uint8_t has_background;
} KakiumeStyle;

KakiumeStyle kakiume_get_style(const KakiumeContext *context, uint8_t converting);

/* Loads ~/.kakiume/settings.lua once per process (missing file uses defaults).
 * Returns NULL if the configuration is invalid or an internal error occurs.
 */
KakiumeContext *kakiume_context_create(void);
/* Explicit UTF-8 settings path; missing file is an error. */
KakiumeContext *kakiume_context_create_with_settings(const char *path);
/* UTF-8 error text for failed context creation or macro execution, valid until
 * the next creation or macro call on this thread. Empty on success; do not free.
 */
const char *kakiume_last_error(void);
void kakiume_context_destroy(KakiumeContext *context);
/* Returns 1 if handle_key would consume this event, without changing the context. */
uint8_t kakiume_would_consume(const KakiumeContext *context, const KakiumeKeyEvent *event);
/* Requires valid pointers; returns NULL on internal error. */
KakiumeResult *kakiume_handle_key(KakiumeContext *context, const KakiumeKeyEvent *event);
void kakiume_result_destroy(KakiumeResult *result);

#ifdef __cplusplus
}
#endif
#endif
