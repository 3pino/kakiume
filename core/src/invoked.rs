//! The names of the programs in what they print.

/// Set by Pinohub's `3pino-works kakiume` for the program it runs. Without it (an older Pinohub, or none) the
/// programs name themselves, so that what they tell to run can always be run.
pub fn through_pinohub() -> bool {
    std::env::var_os("THREEPINO_WORKS_CLI").is_some()
}

/// `text` with the programs named as `3pino-works` runs them.
pub fn pinohub_names(text: &str) -> String {
    text.replace("kakiume-preview", "3pino-works kakiume preview").replace("kakiume-dict", "3pino-works kakiume")
}

/// `text` with the programs named as the user ran them.
pub fn as_invoked(text: &str) -> String {
    if through_pinohub() {
        pinohub_names(text)
    } else {
        text.to_owned()
    }
}
