//! An error message can quote a script (and through it the typed text). The message stays
//! available to the adapter, but only its origin reaches the diagnostic log.
//! One test: the log folder comes from an environment variable read once per process.

use std::ffi::{CStr, CString};

#[test]
fn error_messages_stay_out_of_the_log() {
    let dir = std::env::temp_dir().join(format!("kakiume-diag-content-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let logs = dir.join("logs");
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("KAKIUME_DIAG_DIR", &logs);
    std::fs::write(dir.join("romaji.tsv"), "a\tあ\n").unwrap();
    std::fs::write(dir.join("keys.lua"), "error('秘密の文章')\n").unwrap();
    let settings = dir.join("settings.jsonc");
    std::fs::write(
        &settings,
        r#"{ "romaji": "romaji.tsv", "keyevent": "keys.lua" }"#,
    )
    .unwrap();
    let path = CString::new(settings.to_str().unwrap()).unwrap();

    // Safety: a valid NUL-terminated path; the last error is read on the same thread.
    let (context, error) = unsafe {
        let context = kakiume_core::kakiume_context_create_with_settings(path.as_ptr());
        let error = CStr::from_ptr(kakiume_core::kakiume_last_error())
            .to_string_lossy()
            .into_owned();
        (context, error)
    };
    assert!(context.is_null());
    assert!(error.contains("秘密の文章"), "{error}");

    let text: String = std::fs::read_dir(&logs)
        .unwrap()
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    assert!(text.contains("core_error at=lib.rs:"), "{text}");
    assert!(!text.contains("秘密"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
