use std::ffi::{c_char, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// One context per focused input session. Calls to the same context must be serialized.
#[derive(Default)]
pub struct KakiumeContext {
    raw: String,
}

#[repr(C)]
pub struct KakiumeKeyEvent {
    pub kind: u32,
    pub codepoint: u32,
    pub modifiers: u32,
}

#[repr(C)]
pub struct KakiumeResult {
    pub status: u32, // 0: success, 1: invalid event
    pub consumed: u8,
    pub preedit: *mut c_char,
    pub commit: *mut c_char,
}

const TEXT: u32 = 0;
const BACKSPACE: u32 = 1;
const ENTER: u32 = 2;

fn syllable(s: &str) -> Option<&'static str> {
    Some(match s {
        "a" => "あ",
        "i" => "い",
        "u" => "う",
        "e" => "え",
        "o" => "お",
        "ka" => "か",
        "ki" => "き",
        "ku" => "く",
        "ke" => "け",
        "ko" => "こ",
        "sa" => "さ",
        "si" | "shi" => "し",
        "su" => "す",
        "se" => "せ",
        "so" => "そ",
        "ta" => "た",
        "ti" | "chi" => "ち",
        "tu" | "tsu" => "つ",
        "te" => "て",
        "to" => "と",
        "na" => "な",
        "ni" => "に",
        "nu" => "ぬ",
        "ne" => "ね",
        "no" => "の",
        "ha" => "は",
        "hi" => "ひ",
        "hu" | "fu" => "ふ",
        "he" => "へ",
        "ho" => "ほ",
        "ma" => "ま",
        "mi" => "み",
        "mu" => "む",
        "me" => "め",
        "mo" => "も",
        "ya" => "や",
        "yu" => "ゆ",
        "yo" => "よ",
        "ra" => "ら",
        "ri" => "り",
        "ru" => "る",
        "re" => "れ",
        "ro" => "ろ",
        "wa" => "わ",
        "wo" => "を",
        "ga" => "が",
        "gi" => "ぎ",
        "gu" => "ぐ",
        "ge" => "げ",
        "go" => "ご",
        "za" => "ざ",
        "zi" | "ji" => "じ",
        "zu" => "ず",
        "ze" => "ぜ",
        "zo" => "ぞ",
        "da" => "だ",
        "di" => "ぢ",
        "du" => "づ",
        "de" => "で",
        "do" => "ど",
        "ba" => "ば",
        "bi" => "び",
        "bu" => "ぶ",
        "be" => "べ",
        "bo" => "ぼ",
        "pa" => "ぱ",
        "pi" => "ぴ",
        "pu" => "ぷ",
        "pe" => "ぺ",
        "po" => "ぽ",
        "kya" => "きゃ",
        "kyu" => "きゅ",
        "kyo" => "きょ",
        "sha" | "sya" => "しゃ",
        "shu" | "syu" => "しゅ",
        "sho" | "syo" => "しょ",
        "cha" | "tya" => "ちゃ",
        "chu" | "tyu" => "ちゅ",
        "cho" | "tyo" => "ちょ",
        "nya" => "にゃ",
        "nyu" => "にゅ",
        "nyo" => "にょ",
        "hya" => "ひゃ",
        "hyu" => "ひゅ",
        "hyo" => "ひょ",
        "mya" => "みゃ",
        "myu" => "みゅ",
        "myo" => "みょ",
        "rya" => "りゃ",
        "ryu" => "りゅ",
        "ryo" => "りょ",
        "gya" => "ぎゃ",
        "gyu" => "ぎゅ",
        "gyo" => "ぎょ",
        "ja" | "jya" | "zya" => "じゃ",
        "ju" | "jyu" | "zyu" => "じゅ",
        "jo" | "jyo" | "zyo" => "じょ",
        "bya" => "びゃ",
        "byu" => "びゅ",
        "byo" => "びょ",
        "pya" => "ぴゃ",
        "pyu" => "ぴゅ",
        "pyo" => "ぴょ",
        "xa" | "la" => "ぁ",
        "xi" | "li" => "ぃ",
        "xu" | "lu" => "ぅ",
        "xe" | "le" => "ぇ",
        "xo" | "lo" => "ぉ",
        "xtu" | "ltu" | "xtsu" | "ltsu" => "っ",
        "xya" | "lya" => "ゃ",
        "xyu" | "lyu" => "ゅ",
        "xyo" | "lyo" => "ょ",
        "-" => "ー",
        _ => return None,
    })
}

fn render(raw: &str, finalize: bool) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < raw.len() {
        let rest = &raw[i..];
        let bytes = rest.as_bytes();
        if bytes[0] == b'n' {
            if rest.starts_with("n'") {
                out.push('ん');
                i += 2;
                continue;
            }
            if bytes.len() == 1 {
                if finalize {
                    out.push('ん');
                } else {
                    out.push('n');
                }
                i += 1;
                continue;
            }
            if bytes[1] == b'n' {
                out.push('ん');
                // "nna" => んな; "nn" => ん
                i += if bytes.len() > 2
                    && matches!(bytes[2], b'a' | b'i' | b'u' | b'e' | b'o' | b'y')
                {
                    1
                } else {
                    2
                };
                continue;
            }
            if !matches!(bytes[1], b'a' | b'i' | b'u' | b'e' | b'o' | b'y') {
                out.push('ん');
                i += 1;
                continue;
            }
        }
        if bytes.len() > 1
            && bytes[0] == bytes[1]
            && bytes[0].is_ascii_lowercase()
            && !matches!(bytes[0], b'a' | b'i' | b'u' | b'e' | b'o' | b'n')
        {
            out.push('っ');
            i += 1;
            continue;
        }
        // Longest match first; all romanization keys are at most 4 bytes.
        let mut found = None;
        for len in (1..=rest.len().min(4)).rev() {
            if let Some(kana) = syllable(&rest[..len]) {
                found = Some((len, kana));
                break;
            }
        }
        if let Some((len, kana)) = found {
            out.push_str(kana);
            i += len;
        } else {
            // Keep incomplete/unknown sequences visible and lossless.
            out.push(bytes[0] as char);
            i += 1;
        }
    }
    out
}

struct Output {
    status: u32,
    consumed: bool,
    preedit: String,
    commit: String,
}

impl KakiumeContext {
    fn handle(&mut self, event: &KakiumeKeyEvent) -> Output {
        let mut status = 0;
        let mut consumed = false;
        let mut commit = String::new();
        match event.kind {
            TEXT if event.modifiers == 0 => {
                if let Some(ch) = char::from_u32(event.codepoint) {
                    if ch.is_ascii_lowercase() || ch == '-' || ch == '\'' {
                        self.raw.push(ch);
                        consumed = true;
                    } else if !ch.is_control() {
                        // Non-roman text commits the current composition first.
                        commit = render(&self.raw, true);
                        self.raw.clear();
                        commit.push(ch);
                        consumed = true;
                    } else {
                        status = 1;
                    }
                } else {
                    status = 1;
                }
            }
            TEXT => {} // Modified keys belong to the host application.
            BACKSPACE => {
                if !self.raw.is_empty() {
                    self.raw.pop();
                    consumed = true;
                }
            }
            ENTER => {
                if !self.raw.is_empty() {
                    commit = render(&self.raw, true);
                    self.raw.clear();
                    consumed = true;
                }
            }
            _ => status = 1,
        }
        Output {
            status,
            consumed,
            preedit: render(&self.raw, false),
            commit,
        }
    }
}

fn ffi_result(out: Output) -> *mut KakiumeResult {
    let preedit = CString::new(out.preedit)
        .expect("no NUL in preedit")
        .into_raw();
    let commit = CString::new(out.commit)
        .expect("no NUL in commit")
        .into_raw();
    Box::into_raw(Box::new(KakiumeResult {
        status: out.status,
        consumed: u8::from(out.consumed),
        preedit,
        commit,
    }))
}

#[no_mangle]
pub extern "C" fn kakiume_context_create() -> *mut KakiumeContext {
    catch_unwind(|| Box::into_raw(Box::new(KakiumeContext::default())))
        .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `context` must be null or a live pointer returned by kakiume_context_create, used once.
#[no_mangle]
pub unsafe extern "C" fn kakiume_context_destroy(context: *mut KakiumeContext) {
    if !context.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| drop(Box::from_raw(context))));
    }
}

/// # Safety
/// `context` must point to a live context, exclusively accessed during this call;
/// `event` must point to a valid event. Returns null only on panic/allocation failure.
#[no_mangle]
pub unsafe extern "C" fn kakiume_handle_key(
    context: *mut KakiumeContext,
    event: *const KakiumeKeyEvent,
) -> *mut KakiumeResult {
    if context.is_null() || event.is_null() {
        return std::ptr::null_mut();
    }
    catch_unwind(AssertUnwindSafe(|| ffi_result((*context).handle(&*event))))
        .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// `result` must be null or a live pointer returned by kakiume_handle_key, used once.
#[no_mangle]
pub unsafe extern "C" fn kakiume_result_destroy(result: *mut KakiumeResult) {
    if !result.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let result = Box::from_raw(result);
            drop(CString::from_raw(result.preedit));
            drop(CString::from_raw(result.commit));
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(ctx: &mut KakiumeContext, text: &str) -> Output {
        let mut out = ctx.handle(&KakiumeKeyEvent {
            kind: ENTER,
            codepoint: 0,
            modifiers: 0,
        });
        for ch in text.chars() {
            out = ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: ch as u32,
                modifiers: 0,
            });
        }
        out
    }

    #[test]
    fn romanization() {
        let mut ctx = KakiumeContext::default();
        assert_eq!(key(&mut ctx, "konnichiha").preedit, "こんにちは");
        assert_eq!(key(&mut ctx, "gakkou").preedit, "がっこう");
        assert_eq!(key(&mut ctx, "sha").preedit, "しゃ");
        assert_eq!(key(&mut ctx, "n").preedit, "n");
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: ENTER,
                codepoint: 0,
                modifiers: 0
            })
            .commit,
            "ん"
        );
    }

    #[test]
    fn edit_and_separate_contexts() {
        let mut a = KakiumeContext::default();
        let mut b = KakiumeContext::default();
        assert_eq!(key(&mut a, "ka").preedit, "か");
        assert_eq!(key(&mut b, "mi").preedit, "み");
        assert_eq!(
            a.handle(&KakiumeKeyEvent {
                kind: BACKSPACE,
                codepoint: 0,
                modifiers: 0
            })
            .preedit,
            "k"
        );
        assert_eq!(
            b.handle(&KakiumeKeyEvent {
                kind: ENTER,
                codepoint: 0,
                modifiers: 0
            })
            .commit,
            "み"
        );
        assert_eq!(
            a.handle(&KakiumeKeyEvent {
                kind: ENTER,
                codepoint: 0,
                modifiers: 0
            })
            .commit,
            "k"
        );
    }

    #[test]
    fn passthrough_and_invalid() {
        let mut ctx = KakiumeContext::default();
        let modified = ctx.handle(&KakiumeKeyEvent {
            kind: TEXT,
            codepoint: 'a' as u32,
            modifiers: 1,
        });
        assert!(!modified.consumed);
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: TEXT,
                codepoint: 0x110000,
                modifiers: 0
            })
            .status,
            1
        );
        assert_eq!(
            ctx.handle(&KakiumeKeyEvent {
                kind: ENTER,
                codepoint: 0,
                modifiers: 0
            })
            .consumed,
            false
        );
    }
}
