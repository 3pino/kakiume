//! Keep executable documentation examples and reference tables aligned with the
//! actual loaders. No model download, OS key injection, or user settings access.
use super::*;
use crate::config::{Chord, Command, KeyScript};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const DOCS: &[(&str, &str)] = &[
    (
        "configuration.md",
        include_str!("../../docs/configuration.md"),
    ),
    ("keyevent.md", include_str!("../../docs/keyevent.md")),
    ("modes.md", include_str!("../../docs/modes.md")),
    ("romaji.md", include_str!("../../docs/romaji.md")),
    ("symbols.md", include_str!("../../docs/symbols.md")),
    ("key-names.md", include_str!("../../docs/key-names.md")),
    ("windows.md", include_str!("../../docs/windows.md")),
    ("zenz.md", include_str!("../../docs/zenz.md")),
];

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "kakiume-docs-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        // Reuse the existing connection-test dictionary, not invented vocabulary.
        let dictionary = Dictionary::load_ipadic(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/ipadic-mini"),
        )
        .unwrap();
        fs::create_dir_all(path.join("dictionaries")).unwrap();
        for name in ["mozc.kdict", "ipadic.kdict"] {
            dictionary.write_compiled(&path.join(name)).unwrap();
            dictionary
                .write_compiled(&path.join("dictionaries").join(name))
                .unwrap();
        }
        for name in ["keyevent.lua", "mykeys.lua"] {
            fs::write(path.join(name), "function keyevent() default() end").unwrap();
        }
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn script(source: &str) -> KakiumeContext {
    keyed(None, source)
}
// With these key assignments (the text of a bindings.tsv) instead of the standard ones.
fn keyed(keys: Option<&str>, source: &str) -> KakiumeContext {
    let mut settings = config::test_settings().unwrap();
    if let Some(keys) = keys {
        (settings.bindings, settings.binding_sequences) =
            bindings_tsv::parse(keys, "documentation example").unwrap();
    }
    let script = KeyScript {
        source: Arc::from(source.as_bytes()),
        source_name: "documentation example".into(),
    };
    if let Some(passthrough) = keyscript::Runtime::load(&script).unwrap().passthrough() {
        settings.passthrough = passthrough.clone();
    }
    if let Some(ignore) = keyscript::Runtime::load(&script).unwrap().ignore() {
        settings.ignore = ignore.clone();
    }
    settings.trigger_on_press = keyscript::Runtime::load(&script)
        .unwrap()
        .trigger_on_press()
        .unwrap_or_default();
    settings.key_script = Some(script);
    KakiumeContext::with_settings(Arc::new(settings))
}
fn event(c: &mut KakiumeContext, kind: u32, codepoint: u32, modifiers: u32) -> Output {
    c.handle(&KakiumeKeyEvent {
        kind,
        codepoint,
        modifiers,
    })
}
fn tap(c: &mut KakiumeContext, key: u32) -> Output {
    event(c, KEY_DOWN, key, 0);
    event(c, KEY_UP, key, 0)
}

// The settings the documents show are read by the loader (a snippet without `romaji` gets one).
#[test]
fn json_fences_in_docs_are_settings_the_loader_accepts() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("romaji.tsv"), "# romaji\n").unwrap();
    fs::write(fixture.0.join("symbols.tsv"), "[symbols]\n").unwrap();
    fs::write(fixture.0.join("final.tsv"), "n\tん\n").unwrap();
    fs::write(fixture.0.join("bindings.tsv"), include_str!("../../examples/bindings.tsv")).unwrap();
    let mini = fixture.0.join("ipadic-utf8");
    fs::create_dir_all(&mini).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/ipadic-mini");
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        fs::copy(entry.path(), mini.join(entry.file_name())).unwrap();
    }
    let mut count = 0;
    for (name, document) in DOCS {
        for rest in document.split("```json\n").skip(1) {
            let source = rest.split("```").next().unwrap();
            let mut value: serde_json::Value =
                serde_json::from_str(source).unwrap_or_else(|e| panic!("{name}: {e}: {source}"));
            let object = value.as_object_mut().expect("a settings object");
            object.entry("romaji").or_insert("romaji.tsv".into());
            let path = fixture.0.join("settings.jsonc");
            fs::write(&path, value.to_string()).unwrap();
            let result = config::load(&path, false);
            assert!(result.is_ok(), "{name}: {:?}\n{source}", result.err());
            count += 1;
        }
    }
    assert!(count >= 8, "{count} settings examples");
}

#[test]
fn the_example_settings_json_loads() {
    let fixture = Fixture::new();
    for file in ["romaji.tsv", "final.tsv", "symbols.tsv", "bindings.tsv"] {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples").join(file);
        fs::copy(source, fixture.0.join(file)).unwrap();
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/settings.jsonc");
    let path = fixture.0.join("settings.jsonc");
    fs::copy(source, &path).unwrap();
    let settings = config::load(&path, true).unwrap();
    assert!(settings.romaji_rule("ka").is_some() && settings.dictionary.is_some());
}

#[test]
fn lua_fences_in_docs_use_the_current_loaders() {
    let mut count = 0;
    for (name, document) in DOCS {
        for rest in document.split("```lua\n").skip(1) {
            let source = rest.split("```").next().unwrap();
            let first = source
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && !line.starts_with("--"))
                .unwrap();
            let result = if first.starts_with("bindings")
                || first.starts_with("function ")
                || first.starts_with("local ")
            {
                let script = KeyScript {
                    source: Arc::from(source.as_bytes()),
                    source_name: name.to_string(),
                };
                keyscript::Runtime::load(&script).map(|_| ())
            } else if first.starts_with("passthrough") {
                let script = KeyScript {
                    source: Arc::from(
                        format!("{source}\nfunction keyevent() default() end").as_bytes(),
                    ),
                    source_name: name.to_string(),
                };
                keyscript::Runtime::load(&script).map(|_| ())
            } else if first.starts_with("command(")
                || first.starts_with("default(")
                || first.starts_with("press(")
            {
                // These fences explicitly demonstrate callback-only operations.
                let mut c = script(&format!("function keyevent()\n{source}\nend"));
                event(&mut c, TEXT, b'A' as u32, 0);
                assert!(LAST_ERROR.with(|e| e.borrow().as_bytes().is_empty()));
                Ok(())
            } else {
                panic!("unexpected lua fence in {name}: {first}");
            };
            result.unwrap_or_else(|error| panic!("{name}: {error}\n{source}"));
            count += 1;
        }
    }
    assert!(count >= 7);
}

// The ```tsv fences are romaji.tsv files: each must load as a whole table.
#[test]
fn tsv_fences_in_docs_load_as_character_tables() {
    let fixture = Fixture::new();
    let mut count = 0;
    for (name, document) in DOCS {
        for rest in document.split("```tsv\n").skip(1) {
            let source = rest.split("```").next().unwrap();
            fs::write(fixture.0.join("doc.tsv"), source).unwrap();
            fs::write(fixture.0.join("settings.jsonc"), "{\"romaji\": \"doc.tsv\"}").unwrap();
            config::load(&fixture.0.join("settings.jsonc"), false)
                .unwrap_or_else(|error| panic!("{name}: {error}\n{source}"));
            count += 1;
        }
    }
    assert!(count >= 4);
}

// The ```final fences are final.tsv files.
#[test]
fn final_fences_in_docs_load_as_end_of_input_tables() {
    let fixture = Fixture::new();
    let mut count = 0;
    for (name, document) in DOCS {
        for rest in document.split("```final\n").skip(1) {
            let source = rest.split("```").next().unwrap();
            fs::write(fixture.0.join("doc.tsv"), source).unwrap();
            fs::write(fixture.0.join("romaji.tsv"), "ka\tか\n").unwrap();
            fs::write(fixture.0.join("settings.jsonc"), "{\"romaji\": \"romaji.tsv\", \"final\": \"doc.tsv\"}").unwrap();
            let settings = config::load(&fixture.0.join("settings.jsonc"), false)
                .unwrap_or_else(|error| panic!("{name}: {error}\n{source}"));
            assert!(settings.romaji_rule("n").is_some());
            count += 1;
        }
    }
    assert!(count >= 1);
}

// The ```mode fences are mode tables: every line is a row or a comment.
#[test]
fn mode_fences_in_docs_are_mode_tables() {
    let mut count = 0;
    for (name, document) in DOCS {
        for rest in document.split("```mode\n").skip(1) {
            let source = rest.split("```").next().unwrap();
            let (rows, bad) = parse_mode_table(source);
            assert!(!rows.is_empty() && bad.is_empty(), "{name}: {source}");
            count += 1;
        }
    }
    assert!(count >= 1);
}

// The ```symbols fences are symbols.tsv files.
#[test]
fn symbols_fences_in_docs_load_as_symbol_tables() {
    let fixture = Fixture::new();
    let mut count = 0;
    for (name, document) in DOCS {
        for rest in document.split("```symbols\n").skip(1) {
            let source = rest.split("```").next().unwrap();
            fs::write(fixture.0.join("doc.tsv"), source).unwrap();
            fs::write(fixture.0.join("romaji.tsv"), "# romaji\n").unwrap();
            fs::write(fixture.0.join("settings.jsonc"), "{\"romaji\": \"romaji.tsv\", \"symbols\": \"doc.tsv\"}").unwrap();
            let settings = config::load(&fixture.0.join("settings.jsonc"), false)
                .unwrap_or_else(|error| panic!("{name}: {error}\n{source}"));
            assert!(
                !settings.symbols.is_empty()
                    && !settings.autocursor.is_empty()
                    && !settings.symbol_pairs.is_empty()
            );
            count += 1;
        }
    }
    assert!(count >= 1);
}

// The ```bindings fences are bindings.tsv files.
#[test]
fn bindings_fences_in_docs_load_as_key_assignments() {
    let fixture = Fixture::new();
    let mut count = 0;
    for (name, document) in DOCS {
        for rest in document.split("```bindings\n").skip(1) {
            let source = rest.split("```").next().unwrap();
            fs::write(fixture.0.join("doc.tsv"), source).unwrap();
            fs::write(fixture.0.join("romaji.tsv"), "# romaji\n").unwrap();
            fs::write(fixture.0.join("settings.jsonc"), "{\"romaji\": \"romaji.tsv\", \"bindings\": \"doc.tsv\"}").unwrap();
            let settings = config::load(&fixture.0.join("settings.jsonc"), false)
                .unwrap_or_else(|error| panic!("{name}: {error}\n{source}"));
            assert!(!settings.bindings.is_empty());
            count += 1;
        }
    }
    assert!(count >= 1);
}

fn chord_name(chord: &Chord) -> String {
    let mut tokens = Vec::new();
    tokens.push(
        chord
            .groups
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|key| config::key_name(*key))
                    .collect::<Vec<_>>()
                    .join("+")
            })
            .collect::<Vec<_>>()
            .join(">"),
    );
    tokens.join("+")
}
#[test]
fn documented_default_bindings_and_command_names_match_source() {
    let doc = include_str!("../../docs/keyevent.md");
    let settings = config::test_settings().unwrap();
    let rows: Vec<_> = doc
        .lines()
        .filter(|line| {
            line.starts_with("| `input` |")
                || line.starts_with("| `conversion` |")
                || line.starts_with("| `imeoff` |")
        })
        .collect();
    assert_eq!(rows.len(), settings.bindings.len());
    for ((chord, context), command) in &settings.bindings {
        let context = match context {
            Context::Input => "input",
            Context::Conversion => "conversion",
            Context::ImeOff => "imeoff",
        };
        let row = format!(
            "| `{context}` | `{}` | `{}` |",
            chord_name(chord),
            command.name()
        );
        assert!(
            rows.contains(&row.as_str()),
            "missing or stale default row: {row}"
        );
    }
    for (_, name) in Command::ALL {
        assert!(
            doc.contains(&format!("`{name}`")),
            "undocumented command: {name}"
        );
    }
}
#[test]
fn documented_text_api_and_shift_symbol_exception_are_real() {
    let mut c = KakiumeContext::default();
    for ch in "ka".chars() {
        event(&mut c, TEXT, ch as u32, 0);
    }
    let result = event(&mut c, TEXT, b' ' as u32, 0);
    assert_eq!(result.commit, "か ");
    assert!(!c.in_conversion());
    let mut c = keyed(Some("input At delete_all"), "function keyevent() default() end");
    for ch in "ka".chars() {
        event(&mut c, TEXT, ch as u32, 0);
    }
    event(&mut c, KEY_DOWN, config::LSHIFT_KEY, config::SHIFT);
    event(&mut c, KEY_DOWN, b'@' as u32, config::SHIFT);
    let out = event(&mut c, KEY_UP, b'@' as u32, config::SHIFT);
    assert!(out.preedit.is_empty());
    assert!(c.keyboard.forward.is_empty());
}
#[test]
fn documented_off_state_and_lua_error_status_are_real() {
    let mut c = keyed(Some("input A delete_all\ninput Muhenkan ime_off"), "seen=false; ran=false; function before_bindings() if key=='A' then seen=not ime_enabled and binding_command==nil end end; function keyevent() ran=true end");
    tap(&mut c, config::MUHENKAN_KEY);
    assert!(!event(&mut c, KEY_DOWN, b'A' as u32, 0).consumed);
    assert!(!event(&mut c, KEY_UP, b'A' as u32, 0).consumed);
    let lua = c.key_runtime.as_ref().unwrap().lua();
    assert!(!lua.globals().get::<bool>("seen").unwrap());
    assert!(!lua.globals().get::<bool>("ran").unwrap());
    let mut c = script("function keyevent() insert('x'); error('broken example') end");
    let out = event(&mut c, TEXT, b'A' as u32, 0);
    assert_eq!(out.status, 0);
    assert!(out.preedit.is_empty());
    assert!(out.consumed);
    assert!(LAST_ERROR.with(|e| e.borrow().to_str().unwrap().contains("broken example")));
}
