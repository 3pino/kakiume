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
    KAKIUME_BACKSPACE = 1,
    KAKIUME_ENTER = 2
};

typedef struct KakiumeKeyEvent {
    uint32_t kind;
    uint32_t codepoint;
    uint32_t modifiers; /* nonzero TEXT events pass through unchanged */
} KakiumeKeyEvent;

typedef struct KakiumeResult {
    uint32_t status;    /* 0: success, 1: invalid event */
    uint8_t consumed;   /* 0: host should handle key, 1: handled */
    char *preedit;      /* current preedit; empty string if none */
    char *commit;       /* text to commit now; empty string if none */
} KakiumeResult;

/* Returns NULL on allocation failure or internal error. */
KakiumeContext *kakiume_context_create(void);
void kakiume_context_destroy(KakiumeContext *context);
/* Requires valid pointers; returns NULL on internal error. */
KakiumeResult *kakiume_handle_key(KakiumeContext *context, const KakiumeKeyEvent *event);
void kakiume_result_destroy(KakiumeResult *result);

#ifdef __cplusplus
}
#endif
#endif
