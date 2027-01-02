//! The shared theme for the candidate window: its font, colours and corner radius, from
//! `~/.3pino-works/shared` (`settings.jsonc` and `themes/*.css`). The core reads the files itself, so a theme
//! applies with the tool closed, from the input which starts next.
//!
//! The values are computed as the tool's screen computes them: design-system's tokens and Kakiume's hue, then the
//! themes in the order of the list. Only those which differ from the screen without a theme are given, so the
//! window stays as designed otherwise. A value which cannot be computed stays as designed too.
//!
//! Of CSS, this reads what sets variables of the root element: `:root` and `html` with `[data-app]`,
//! `[data-theme]` and `:not(…)` of them, `@media (prefers-color-scheme: …)`, `var()`, `calc()`, `light-dark()`,
//! `color-mix()` and the usual colour notations. And what sets them for the window alone: a rule of
//! `[data-part="candidate-window"]`, also below such a selector of the root element.

use crate::config::parse_jsonc;
use crate::reload::{add_stamp, Stamp};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::ffi::{c_char, CString};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

const APP: &str = "kakiume";
/// The window's `data-part`. No element of the tool's screen has it, so what a theme sets there stays in the window.
const PART: &str = "candidate-window";
const TOKENS: &str = include_str!("theme_tokens.css");
/// The window's colours as designed, in light and in dark, in the order of [`KakiumeSharedColors`]: those of the
/// adapters' candidate_paint.h and candidate_layout.h. A test holds them to the first of these.
const DESIGNED: [[u32; 9]; 2] = [
    [0xfff1f2, 0xf5e7e8, 0xd4c7c8, 0x211819, 0x665a5b, 0x863749, 0xeed7da, 0x972526, 0xe8dadb],
    [0x1f1617, 0x2b2122, 0x3a3031, 0xf2e4e5, 0xa79b9c, 0xef869a, 0x442a2f, 0xfb8179, 0x3a3031],
];
/// The corners as designed: of the window, and of rows and keys.
const DESIGNED_CORNERS: [&str; 2] = ["8px", "4px, 6px"];
const DESIGNED_FONT: &str = if cfg!(windows) { "Yu Gothic UI" } else { "sans-serif" };
/// Each part of the window, as `report` names it, and the token it takes in light and in dark, in the order of
/// [`KakiumeSharedColors`]. The colours are the tokens a menu of the screen uses; in light the window lies on
/// `--bg`, one step below the dark one.
const PARTS: [(&str, [&str; 2]); 9] = [
    ("window background", ["--bg", "--surface"]),
    ("header background", ["--surface", "--surface-2"]),
    ("border", ["--border", "--border"]),
    ("text", ["--text", "--text"]),
    ("keys, notes, count", ["--text-muted", "--text-muted"]),
    ("mode name, selection bar", ["--accent", "--accent"]),
    ("selected row", ["--accent-soft", "--accent-soft"]),
    ("errors, delete", ["--danger", "--danger"]),
    ("Enter and Y keys", ["--surface-2", "--border"]),
];
/// Set in a colour which the theme gives.
const GIVEN: u32 = 0x0100_0000;

/// The colours of the window in light or dark: 0x01RRGGBB from the theme, 0 as designed.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KakiumeSharedColors {
    pub back: u32,
    pub band: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub soft: u32,
    pub danger: u32,
    pub key: u32,
}

impl KakiumeSharedColors {
    fn list(self) -> [u32; 9] {
        let Self { back, band, border, text, muted, accent, soft, danger, key } = self;
        [back, band, border, text, muted, accent, soft, danger, key]
    }
}

#[repr(C)]
pub struct KakiumeSharedTheme {
    pub light: KakiumeSharedColors,
    pub dark: KakiumeSharedColors,
    /// The window's corners and those of rows and keys, in pixels; -1 as designed.
    pub radius: i32,
    pub radius_small: i32,
    /// Font family names, comma-separated and unquoted; "" as designed.
    pub font: *const c_char,
}

/// A theme as read through the C API.
pub(crate) struct Look {
    theme: KakiumeSharedTheme,
    /// What `theme.font` points to.
    font: CString,
}
// SAFETY: nothing changes after `Look::new`; the pointer leads into the value itself.
unsafe impl Send for Look {}
unsafe impl Sync for Look {}

impl Look {
    fn new(light: Values, dark: Values) -> Self {
        let font = CString::new(light.font.unwrap_or_default()).unwrap_or_default();
        let theme = KakiumeSharedTheme {
            light: light.colors,
            dark: dark.colors,
            radius: light.radius.or(dark.radius).unwrap_or(-1),
            radius_small: light.radius_small.or(dark.radius_small).unwrap_or(-1),
            font: font.as_ptr(),
        };
        Self { theme, font }
    }

    pub(crate) fn none() -> Arc<Self> {
        Arc::new(Self::new(Values::default(), Values::default()))
    }

    pub(crate) fn theme(&self) -> &KakiumeSharedTheme {
        &self.theme
    }

    /// Whether the window looks as designed.
    fn is_designed(&self) -> bool {
        let theme = &self.theme;
        theme.light == KakiumeSharedColors::default()
            && theme.dark == KakiumeSharedColors::default()
            && theme.radius == -1
            && theme.radius_small == -1
            && self.font.is_empty()
    }
}

/// The theme as the files say now; computed again only when they have changed.
pub(crate) fn current() -> Arc<Look> {
    static READ: Mutex<Option<(Stamp, Arc<Look>)>> = Mutex::new(None);
    let Ok(works) = app_paths::WorksHome::resolve() else {
        return Look::none();
    };
    let shared = works.shared();
    let stamp = stamp(&shared);
    let mut read = READ.lock().unwrap_or_else(|error| error.into_inner());
    match read.as_ref() {
        Some((seen, look)) if *seen == stamp => look.clone(),
        _ => {
            let look = Arc::new(load(&shared));
            *read = Some((stamp, look.clone()));
            look
        }
    }
}

fn stamp(shared: &Path) -> Stamp {
    let mut stamp = Stamp::new();
    add_stamp(&mut stamp, &shared.join("settings.jsonc"));
    for entry in fs::read_dir(shared.join("themes")).into_iter().flatten().flatten() {
        add_stamp(&mut stamp, &entry.path());
    }
    stamp.sort();
    stamp
}

fn load(shared: &Path) -> Look {
    look(&files(shared))
}

/// The CSS of the themes Kakiume shows, in the order they apply.
fn files(shared: &Path) -> Vec<String> {
    applied(shared)
        .iter()
        .filter_map(|name| fs::read_to_string(shared.join("themes").join(format!("{name}.css"))).ok())
        .collect()
}

/// The rules of the tokens and then of `themes`.
fn sheet(themes: &[String]) -> Vec<Rule> {
    let mut sheet = Vec::new();
    rules(&without_comments(TOKENS), None, false, &mut sheet);
    for css in themes {
        rules(&without_comments(css), None, true, &mut sheet);
    }
    sheet
}

/// The look of `themes`' CSS, in the order they apply.
fn look(themes: &[String]) -> Look {
    if themes.is_empty() {
        return Look::new(Values::default(), Values::default());
    }
    let tokens = sheet(&[]);
    let designed = [values(&tokens, false), values(&tokens, true)];
    let sheet = sheet(themes);
    let [light, dark] = [false, true].map(|dark| values(&sheet, dark).without(&designed[usize::from(dark)]));
    Look::new(light, dark)
}

fn shared_settings(shared: &Path) -> Option<Value> {
    let bytes = fs::read(shared.join("settings.jsonc")).ok()?;
    parse_jsonc(&bytes, "settings.jsonc").ok()
}

/// The names of the themes Kakiume shows, in the order they apply, as the screen's theme store chooses them
/// (tauri-kit `crates/theme`): Kakiume's own, else those of all apps.
fn applied(shared: &Path) -> Vec<String> {
    let Some(settings) = shared_settings(shared) else {
        return Vec::new();
    };
    let names = own_list(&settings, APP).unwrap_or_else(|| all_list(&settings));
    let mut names: BTreeSet<String> = names
        .into_iter()
        .filter(|name| !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\']))
        .collect();
    let mut ordered: Vec<String> = strings(settings.get("order")).iter().filter_map(|name| names.take(name)).collect();
    ordered.extend(names);
    ordered
}

fn strings(value: Option<&Value>) -> Vec<String> {
    let list = value.and_then(Value::as_array).into_iter().flatten();
    list.filter_map(Value::as_str).map(str::to_owned).collect()
}

/// A version which chooses one theme writes only `theme` / `apps.<id>`: when that no longer matches its list, it
/// chose since.
fn chosen(list: Option<&Value>, last: Option<&str>) -> Vec<String> {
    let names = list.map(|list| strings(Some(list)));
    match (names, last) {
        (Some(names), None) => names,
        (Some(names), Some(last)) if names.last().map_or("", String::as_str) == last => names,
        (_, last) => last.map(str::to_owned).into_iter().collect(),
    }
}

/// The list of all apps.
fn all_list(settings: &Value) -> Vec<String> {
    chosen(settings.get("themes"), settings["theme"].as_str())
}

/// The list of an app which does not follow the one for all apps.
fn own_list(settings: &Value, app: &str) -> Option<Vec<String>> {
    let last = settings["apps"][app].as_str()?;
    Some(chosen(settings["appThemes"].get(app), Some(last)))
}

/// Which apps the settings have the theme on for.
fn on_for(settings: &Value, theme: &str) -> String {
    let theme = theme.to_owned();
    let all = all_list(settings).contains(&theme);
    // The apps with a list of their own which say otherwise than the list for all apps
    let otherwise: Vec<&str> = settings["apps"]
        .as_object()
        .into_iter()
        .flat_map(|apps| apps.keys())
        .filter(|app| own_list(settings, app).is_some_and(|names| names.contains(&theme) != all))
        .map(String::as_str)
        .collect();
    match (all, otherwise.is_empty()) {
        (true, true) => "all apps".to_owned(),
        (true, false) => format!("all apps except {}", otherwise.join(", ")),
        (false, _) => otherwise.join(", "),
    }
}

struct Rule {
    /// Only in dark (`true`) or light.
    dark: Option<bool>,
    selectors: Vec<String>,
    /// Name, value, `!important`.
    declarations: Vec<(String, String, bool)>,
    theme: bool,
}

/// Where the string or bracket which starts at `at` ends (after it); the end of the text when it does not.
fn skip(text: &[u8], at: usize) -> usize {
    let close = match text[at] {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        quote => quote,
    };
    let string = matches!(text[at], b'"' | b'\'');
    let mut depth = 0;
    let mut i = at + 1;
    while i < text.len() {
        match text[i] {
            b'\\' => i += 1,
            c if c == close && depth == 0 => return i + 1,
            _ if string => {}
            b'"' | b'\'' => {
                i = skip(text, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    text.len()
}

/// `text` cut at each byte `at` says, outside strings and brackets.
fn split_outside(text: &str, at: impl Fn(u8) -> bool) -> Vec<&str> {
    let bytes = text.as_bytes();
    let (mut parts, mut start, mut i) = (Vec::new(), 0, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' | b'\'' | b'(' | b'[' | b'{' => i = skip(bytes, i),
            c if at(c) => {
                parts.push(&text[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    parts.push(&text[start.min(text.len())..]);
    parts
}

fn without_comments(css: &str) -> String {
    let bytes = css.as_bytes();
    let (mut out, mut kept, mut i) = (String::with_capacity(css.len()), 0, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                // A quote without its end on the line is not a string.
                let end = skip(bytes, i);
                i = if bytes[i..end].contains(&b'\n') { i + 1 } else { end };
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                out.push_str(&css[kept..i]);
                out.push(' ');
                i = css[i + 2..].find("*/").map_or(css.len(), |end| i + 2 + end + 2);
                kept = i;
            }
            _ => i += 1,
        }
    }
    out.push_str(&css[kept.min(css.len())..]);
    out
}

/// Each block of `css`, which has no comments, with what precedes it.
fn blocks(css: &str) -> Vec<(&str, &str)> {
    let bytes = css.as_bytes();
    let (mut out, mut start, mut i) = (Vec::new(), 0, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' | b'(' | b'[' => i = skip(bytes, i),
            b';' => {
                // `@import` and other statements
                i += 1;
                start = i;
            }
            b'{' => {
                let end = skip(bytes, i);
                let closed = bytes[end - 1] == b'}' && end > i + 1;
                out.push((css[start..i].trim(), &css[i + 1..if closed { end - 1 } else { end }]));
                i = end;
                start = i;
            }
            _ => i += 1,
        }
    }
    out
}

fn rules(css: &str, dark: Option<bool>, theme: bool, out: &mut Vec<Rule>) {
    for (prelude, body) in blocks(css) {
        if let Some(query) = prelude.strip_prefix("@media") {
            if let Some(scheme) = scheme_of(query) {
                rules(body, Some(scheme), theme, out);
            }
        } else if !prelude.starts_with('@') {
            out.push(Rule {
                dark,
                selectors: split_outside(prelude, |c| c == b',').iter().map(|s| s.trim().to_owned()).collect(),
                declarations: declarations(body),
                theme,
            });
        }
    }
}

/// `true` for a query of the dark scheme, `false` for the light one; `None` for any other.
fn scheme_of(query: &str) -> Option<bool> {
    let query = query.to_ascii_lowercase();
    let words: String = query
        .split_whitespace()
        .filter(|word| !matches!(*word, "only" | "screen" | "all" | "and"))
        .collect();
    match words.as_str() {
        "(prefers-color-scheme:dark)" => Some(true),
        "(prefers-color-scheme:light)" => Some(false),
        _ => None,
    }
}

/// The declarations of a rule; rules nested in it are left out.
fn declarations(body: &str) -> Vec<(String, String, bool)> {
    split_outside(body, |c| c == b';')
        .into_iter()
        .filter_map(|text| {
            // What precedes a nested rule's block is not a declaration's.
            let text = text.rsplit('}').next().unwrap_or(text);
            let (name, value) = text.split_once(':')?;
            let name = name.trim();
            if !name.starts_with("--") {
                return None;
            }
            let (value, important) = match value.rsplit_once('!') {
                Some((value, word)) if word.trim().eq_ignore_ascii_case("important") => (value, true),
                _ => (value, false),
            };
            Some((name.to_owned(), value.trim().to_owned(), important))
        })
        .collect()
}

/// How specific `selector` is when it matches the root element of Kakiume's screen in light or dark.
fn specificity(selector: &str, dark: bool) -> Option<u32> {
    let (mut rest, mut total) = if let Some(rest) = selector.strip_prefix(":root") {
        (rest, 100)
    } else {
        (selector.strip_prefix("html")?, 1)
    };
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix(":root") {
            rest = after;
        } else if let Some(inner) = rest.strip_prefix(":not(") {
            let end = inner.find(')')?;
            let (name, value, after) = attribute(inner[..end].trim())?;
            if root_has(name, value, dark) || !after.is_empty() {
                return None;
            }
            rest = &inner[end + 1..];
        } else {
            let (name, value, after) = attribute(rest)?;
            if !root_has(name, value, dark) {
                return None;
            }
            rest = after;
        }
        total += 100;
    }
    Some(total)
}

/// `[name]` or `[name=value]` at the start of `text`, and what follows it.
fn attribute(text: &str) -> Option<(&str, Option<&str>, &str)> {
    let (inside, after) = text.strip_prefix('[')?.split_once(']')?;
    let (name, value) = match inside.split_once('=') {
        Some((name, value)) => (name.trim(), Some(value.trim().trim_matches(['\'', '"']))),
        None => (inside.trim(), None),
    };
    (!name.ends_with(['~', '|', '^', '$', '*'])).then_some((name, value, after))
}

/// Whether the root element of Kakiume's screen in light or dark has the attribute.
fn root_has(name: &str, value: Option<&str>, dark: bool) -> bool {
    let has = match name {
        "data-app" => Some(APP),
        "data-theme" => Some(if dark { "dark" } else { "light" }),
        _ => None,
    };
    has.is_some_and(|has| value.is_none_or(|value| value == has))
}

/// The compound selectors and combinators of `selector`.
fn words(selector: &str) -> Vec<&str> {
    split_outside(selector, |c| c.is_ascii_whitespace()).into_iter().filter(|word| !word.is_empty()).collect()
}

fn is_window(word: &str) -> bool {
    attribute(word) == Some(("data-part", Some(PART), ""))
}

/// How specific `selector` is when it matches the window in light or dark.
fn window_specificity(selector: &str, dark: bool) -> Option<u32> {
    let (root, window) = match words(selector)[..] {
        [window] => (0, window),
        [root, window] => (specificity(root, dark)?, window),
        _ => return None,
    };
    is_window(window).then_some(root + 100)
}

/// The variables the window takes in light or dark, after the cascade.
struct Variables<'a> {
    /// Value, and whether a theme declares it.
    of: HashMap<&'a str, (&'a str, bool)>,
    dark: bool,
}

impl<'a> Variables<'a> {
    fn new(sheet: &'a [Rule], dark: bool) -> Self {
        let mut winners: HashMap<&str, ((bool, bool, u32), &str, bool)> = HashMap::new();
        for rule in sheet.iter().filter(|rule| rule.dark.is_none_or(|of| of == dark)) {
            let matched = rule.selectors.iter().filter_map(|selector| {
                let window = window_specificity(selector, dark).map(|of| (true, of));
                window.or_else(|| specificity(selector, dark).map(|of| (false, of)))
            });
            let Some((window, specificity)) = matched.max() else {
                continue;
            };
            for (name, value, important) in &rule.declarations {
                // What is said for the window wins there over anything said for the root element, as an element's
                // own declaration does over an inherited one
                let weight = (window, *important, specificity);
                // Of equal weight, the later one.
                if winners.get(name.as_str()).is_none_or(|winner| winner.0 <= weight) {
                    winners.insert(name, (weight, value, rule.theme));
                }
            }
        }
        let of = winners.into_iter().map(|(name, winner)| (name, (winner.1, winner.2))).collect();
        Self { of, dark }
    }

    /// `value` with its `var()`s replaced.
    fn substitute(&self, value: &str, depth: u32) -> Option<String> {
        const LIMIT: usize = 4096;
        if depth > 16 || value.len() > LIMIT {
            return None;
        }
        let Some(at) = value.find("var(") else {
            return Some(value.to_owned());
        };
        let end = skip(value.as_bytes(), at + 3);
        let inside = value.get(at + 4..end.checked_sub(1)?)?;
        let parts = split_outside(inside, |c| c == b',');
        let replacement = match self.of.get(parts[0].trim()) {
            Some((value, _)) => self.substitute(value, depth + 1)?,
            None => {
                let fallback = inside.get(parts[0].len() + 1..)?;
                self.substitute(fallback.trim(), depth + 1)?
            }
        };
        let rest = self.substitute(&value[end..], depth)?;
        let out = format!("{}{replacement}{rest}", &value[..at]);
        (out.len() <= LIMIT).then_some(out)
    }

    fn get(&self, name: &str) -> Option<String> {
        self.substitute(self.of.get(name)?.0, 0)
    }

    fn color(&self, name: &str) -> Option<Color> {
        color(&self.get(name)?, self.dark, 0)
    }

    /// A length in whole pixels.
    fn length(&self, name: &str) -> Option<i32> {
        let length = number(&self.get(name)?.to_ascii_lowercase(), &|value, unit| match unit {
            // Without a unit: a factor of a `calc()`, or 0.
            "px" | "" => Some(value),
            "rem" => Some(value * 16.0),
            "em" => Some(value * 14.0),
            _ => None,
        })?;
        (length >= 0.0).then(|| length.min(32.0).round() as i32)
    }

    fn font(&self) -> Option<String> {
        let list = self.get("--font")?;
        let mut names = String::new();
        for name in split_outside(&list, |c| c == b',') {
            let name = name.trim();
            let name = ['"', '\'']
                .iter()
                .find_map(|&quote| name.strip_prefix(quote)?.strip_suffix(quote))
                .unwrap_or(name)
                .trim();
            if name.is_empty() || name.len() > 64 || name.contains(|c: char| c.is_control() || c == ',') {
                continue;
            }
            if names.len() + name.len() > 240 {
                break;
            }
            if !names.is_empty() {
                names.push(',');
            }
            names.push_str(name);
        }
        (!names.is_empty()).then_some(names)
    }
}

/// What the window takes from the variables.
#[derive(Default)]
struct Values {
    colors: KakiumeSharedColors,
    font: Option<String>,
    radius: Option<i32>,
    radius_small: Option<i32>,
}

impl Values {
    /// Only what differs from `designed`.
    fn without(self, designed: &Self) -> Self {
        let other = |new: u32, old: u32| if new == old { 0 } else { new };
        let (new, old) = (self.colors, designed.colors);
        Self {
            colors: KakiumeSharedColors {
                back: other(new.back, old.back),
                band: other(new.band, old.band),
                border: other(new.border, old.border),
                text: other(new.text, old.text),
                muted: other(new.muted, old.muted),
                accent: other(new.accent, old.accent),
                soft: other(new.soft, old.soft),
                danger: other(new.danger, old.danger),
                key: other(new.key, old.key),
            },
            font: self.font.filter(|font| Some(font) != designed.font.as_ref()),
            radius: self.radius.filter(|radius| Some(*radius) != designed.radius),
            radius_small: self.radius_small.filter(|radius| Some(*radius) != designed.radius_small),
        }
    }
}

fn values(sheet: &[Rule], dark: bool) -> Values {
    let variables = Variables::new(sheet, dark);
    let [back, band, border, text, muted, accent, mut soft, danger, key] =
        PARTS.map(|(_, tokens)| variables.color(tokens[usize::from(dark)]));
    let designed_back = Color::hex(DESIGNED[usize::from(dark)][0]);
    let back = back.map(|color| color.over(designed_back));
    let under = back.unwrap_or(designed_back);
    let given = |color: Option<Color>| color.map_or(0, |color| GIVEN | color.over(under).rgb());
    // One which no theme declares follows the accent.
    if !variables.of.get("--accent-soft").is_some_and(|value| value.1) {
        soft = accent.map(|color| Color { a: color.a * if dark { 0.18 } else { 0.14 }, ..color });
    }
    Values {
        colors: KakiumeSharedColors {
            back: given(back),
            band: given(band),
            border: given(border),
            text: given(text),
            muted: given(muted),
            accent: given(accent),
            soft: given(soft),
            danger: given(danger),
            key: given(key),
        },
        font: variables.font(),
        radius: variables.length("--radius"),
        radius_small: variables.length("--radius-sm"),
    }
}

/// The themes in use and what the window takes from them, part by part, as `kakiume-preview --values` prints it.
pub(crate) fn report() -> String {
    match app_paths::WorksHome::resolve() {
        Ok(works) => report_of(&works.shared()),
        Err(error) => format!("cannot find the shared folder: {error}\n"),
    }
}

fn report_of(shared: &Path) -> String {
    let themes = files(shared);
    let look = look(&themes);
    let theme = &look.theme;
    // What can be computed of each, to tell an unreadable value from one no theme changes
    let sheet = sheet(&themes);
    let computed = [values(&sheet, false), values(&sheet, true)];
    let mut out = format!("shared folder: {}\n", shared.display());
    let broken = fs::read(shared.join("settings.jsonc")).ok().and_then(|bytes| parse_jsonc(&bytes, "settings.jsonc").err());
    if let Some(error) = broken {
        out += &format!("{error}\n");
    }
    let reaches = reaches_of(shared);
    if reaches.is_empty() {
        let guide = crate::invoked::runnable("`3pino-works kakiume guide theme`");
        out += &format!("themes in use: none ({guide} says how to turn one on)\n");
    } else {
        out += &format!("themes in use, in the order they apply:\n  {}\n", reaches.join("\n  "));
    }
    // What a part shows, and where that comes from
    let shows = |given: Option<String>, designed: &str, computed: bool| match given {
        Some(value) => format!("{value} theme"),
        None if computed => format!("{designed} default"),
        None => format!("{designed} unreadable"),
    };
    let hex = |colour: u32| format!("#{:06x}", colour & 0xff_ffff);
    let mut line = |part: &str, light: &str, dark: &str, token: &str| {
        out += &format!("{part:<26}{light:<20}{dark:<20}{token}\n");
    };
    line("", "light", "dark", "variable (light, dark)");
    let window = [theme.light.list(), theme.dark.list()];
    for (at, (part, tokens)) in PARTS.iter().enumerate() {
        let [light, dark] = [0, 1].map(|scheme| {
            let given = window[scheme][at];
            let computed = computed[scheme].colors.list()[at] != 0;
            shows((given != 0).then(|| hex(given)), &hex(DESIGNED[scheme][at]), computed)
        });
        let [in_light, in_dark] = tokens;
        let token = if in_light == in_dark { (*in_light).to_owned() } else { format!("{in_light}, {in_dark}") };
        line(part, &light, &dark, &token);
    }
    let corners = [
        ("window corners", theme.radius, computed.each_ref().map(|values| values.radius), "--radius"),
        ("row and key corners", theme.radius_small, computed.each_ref().map(|values| values.radius_small), "--radius-sm"),
    ];
    for ((part, given, computed, token), designed) in corners.into_iter().zip(DESIGNED_CORNERS) {
        let given = (given >= 0).then(|| format!("{given}px"));
        line(part, &shows(given, designed, computed.iter().any(Option::is_some)), "", token);
    }
    let font = look.font.to_string_lossy();
    let given = (!font.is_empty()).then(|| font.to_string());
    line("font", &shows(given, DESIGNED_FONT, computed.iter().any(|values| values.font.is_some())), "", "--font");
    out += "\ntheme: a theme gives it. default: as designed, the themes do not change it.\n";
    out += "unreadable: a theme sets a value which Kakiume cannot compute, so it is as designed.\n";
    out += "--accent-soft follows --accent unless a theme sets it.\n";
    out
}

/// The selectors of the rules of `css` which declare something, also of those inside other blocks.
fn selectors<'a>(css: &'a str, out: &mut Vec<&'a str>) {
    for (prelude, body) in blocks(css) {
        if !prelude.starts_with('@') {
            if !body.trim().is_empty() {
                out.extend(split_outside(prelude, |c| c == b',').into_iter().map(str::trim));
            }
        } else if ["@media", "@supports", "@layer", "@container"].iter().any(|at| prelude.starts_with(at)) {
            selectors(body, out);
        }
    }
}

/// The app `selector` is for alone, as its `[data-app=…]` names it.
fn only_app(selector: &str) -> Option<&str> {
    let at = selector.find("[data-app")?;
    if selector[..at].ends_with(":not(") {
        return None;
    }
    attribute(&selector[at..])?.1
}

/// Whether a rule of `selector` can show on the screen of the Kakiume tool.
fn on_tool(selector: &str) -> bool {
    match words(selector)[..] {
        [root] if root.starts_with(":root") || root.starts_with("html") => {
            [false, true].into_iter().any(|dark| specificity(root, dark).is_some())
        }
        ref words => !words.iter().any(|word| is_window(word)) && only_app(selector).is_none_or(|app| app == APP),
    }
}

/// Whether a rule of `selector` can show in another app.
fn on_others(selector: &str) -> bool {
    !words(selector).iter().any(|word| is_window(word)) && only_app(selector) != Some(APP)
}

/// Whether the settings have the theme on for an app other than Kakiume.
fn on_elsewhere(settings: &Value, theme: &str) -> bool {
    let has = |value: &Value| value == theme || value.as_array().is_some_and(|list| list.iter().any(|v| v == theme));
    ["themes", "theme"].iter().any(|key| has(&settings[*key]))
        || ["appThemes", "apps"].iter().any(|key| {
            settings[*key].as_object().is_some_and(|apps| apps.iter().any(|(app, of)| app != APP && has(of)))
        })
}

/// For each theme Kakiume has on, what it changes, as `kakiume-dict check` prints it.
pub fn reaches() -> Vec<String> {
    app_paths::WorksHome::resolve().map_or_else(|_| Vec::new(), |works| reaches_of(&works.shared()))
}

fn reaches_of(shared: &Path) -> Vec<String> {
    let settings = shared_settings(shared).unwrap_or_default();
    let reach = |name: String| {
        let Ok(css) = fs::read_to_string(shared.join("themes").join(format!("{name}.css"))) else {
            return format!("{name}: no file");
        };
        let css = without_comments(&css);
        let mut found = Vec::new();
        selectors(&css, &mut found);
        let mut shows = Vec::new();
        if !look(std::slice::from_ref(&css)).is_designed() {
            shows.push("the candidate window");
        }
        if found.iter().any(|selector| on_tool(selector)) {
            shows.push("the Kakiume tool");
        }
        if on_elsewhere(&settings, &name) && found.iter().any(|selector| on_others(selector)) {
            shows.push("other apps");
        }
        let name = format!("{name} (on for: {})", on_for(&settings, &name));
        match shows[..] {
            [] => format!("{name}: changes nothing in Kakiume"),
            ["the candidate window"] => format!("{name}: changes the candidate window only"),
            [one] => format!("{name}: changes {one}"),
            [ref first @ .., last] => format!("{name}: changes {} and {last}", first.join(", ")),
        }
    };
    applied(shared).into_iter().map(reach).collect()
}

/// A number with an optional unit, or a `calc()` of them; `unit` gives each its value.
fn number(text: &str, unit: &dyn Fn(f64, &str) -> Option<f64>) -> Option<f64> {
    let text = text.trim();
    let value = if text == "none" {
        0.0
    } else {
        let (value, rest) = sum(text, unit, 0)?;
        if !rest.trim().is_empty() {
            return None;
        }
        value
    };
    value.is_finite().then_some(value)
}

fn sum<'a>(text: &'a str, unit: &dyn Fn(f64, &str) -> Option<f64>, depth: u32) -> Option<(f64, &'a str)> {
    let (mut value, mut rest) = product(text, unit, depth)?;
    loop {
        let next = rest.trim_start();
        let sign = match next.as_bytes().first() {
            Some(b'+') => 1.0,
            Some(b'-') => -1.0,
            _ => return Some((value, rest)),
        };
        let (term, after) = product(&next[1..], unit, depth)?;
        value += sign * term;
        rest = after;
    }
}

fn product<'a>(text: &'a str, unit: &dyn Fn(f64, &str) -> Option<f64>, depth: u32) -> Option<(f64, &'a str)> {
    let (mut value, mut rest) = factor(text, unit, depth)?;
    loop {
        let next = rest.trim_start();
        let times = match next.as_bytes().first() {
            Some(b'*') => true,
            Some(b'/') => false,
            _ => return Some((value, rest)),
        };
        let (term, after) = factor(&next[1..], unit, depth)?;
        value = if times { value * term } else { value / term };
        rest = after;
    }
}

fn factor<'a>(text: &'a str, unit: &dyn Fn(f64, &str) -> Option<f64>, depth: u32) -> Option<(f64, &'a str)> {
    let text = text.trim_start();
    if depth > 16 {
        return None;
    }
    if let Some(inside) = text.strip_prefix("calc(").or_else(|| text.strip_prefix('(')) {
        let (value, rest) = sum(inside, unit, depth + 1)?;
        return Some((value, rest.trim_start().strip_prefix(')')?));
    }
    let digits = text
        .char_indices()
        .find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || (i == 0 && matches!(c, '+' | '-'))))
        .map_or(text.len(), |(i, _)| i);
    let value: f64 = text[..digits].parse().ok()?;
    let rest = &text[digits..];
    let end = rest.find(|c: char| !(c.is_ascii_alphabetic() || c == '%')).unwrap_or(rest.len());
    Some((unit(value, &rest[..end])?, &rest[end..]))
}

/// A colour in linear sRGB, with its opacity.
#[derive(Clone, Copy)]
struct Color {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

fn to_linear(value: f64) -> f64 {
    if value.abs() <= 0.04045 {
        value / 12.92
    } else {
        value.signum() * ((value.abs() + 0.055) / 1.055).powf(2.4)
    }
}
fn to_gamma(value: f64) -> f64 {
    if value.abs() <= 0.0031308 {
        value * 12.92
    } else {
        value.signum() * (1.055 * value.abs().powf(1.0 / 2.4) - 0.055)
    }
}

impl Color {
    /// From sRGB values of 0 to 1.
    fn srgb([r, g, b]: [f64; 3], a: f64) -> Self {
        Self { r: to_linear(r), g: to_linear(g), b: to_linear(b), a: a.clamp(0.0, 1.0) }
    }

    fn hex(rgb: u32) -> Self {
        Self::srgb([16, 8, 0].map(|shift| f64::from((rgb >> shift) & 0xff) / 255.0), 1.0)
    }

    fn oklab([l, a, b]: [f64; 3], alpha: f64) -> Self {
        let long = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let medium = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let short = (l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
        Self {
            r: 4.076_741_662_1 * long - 3.307_711_591_3 * medium + 0.230_969_929_2 * short,
            g: -1.268_438_004_6 * long + 2.609_757_401_1 * medium - 0.341_319_396_5 * short,
            b: -0.004_196_086_3 * long - 0.703_418_614_7 * medium + 1.707_614_701 * short,
            a: alpha.clamp(0.0, 1.0),
        }
    }

    fn to_oklab(self) -> [f64; 3] {
        let long = (0.412_221_470_8 * self.r + 0.536_332_536_3 * self.g + 0.051_445_992_9 * self.b).cbrt();
        let medium = (0.211_903_498_2 * self.r + 0.680_699_545_1 * self.g + 0.107_396_956_6 * self.b).cbrt();
        let short = (0.088_302_461_9 * self.r + 0.281_718_837_6 * self.g + 0.629_978_700_5 * self.b).cbrt();
        [
            0.210_454_255_3 * long + 0.793_617_785 * medium - 0.004_072_046_8 * short,
            1.977_998_495_1 * long - 2.428_592_205 * medium + 0.450_593_709_9 * short,
            0.025_904_037_1 * long + 0.782_771_766_2 * medium - 0.808_675_766 * short,
        ]
    }

    /// What it looks like on the opaque `under`: mixed in sRGB values, as a screen does.
    fn over(self, under: Self) -> Self {
        let mix = |top: f64, bottom: f64| {
            to_linear(to_gamma(top).clamp(0.0, 1.0) * self.a + to_gamma(bottom).clamp(0.0, 1.0) * (1.0 - self.a))
        };
        Self { r: mix(self.r, under.r), g: mix(self.g, under.g), b: mix(self.b, under.b), a: 1.0 }
    }

    /// 0xRRGGBB
    fn rgb(self) -> u32 {
        [self.r, self.g, self.b]
            .iter()
            .fold(0, |out, &value| (out << 8) | (to_gamma(value).clamp(0.0, 1.0) * 255.0).round() as u32)
    }
}

const NAMED: [(&str, u32); 19] = [
    ("black", 0x000000), ("silver", 0xc0c0c0), ("gray", 0x808080), ("grey", 0x808080), ("white", 0xffffff),
    ("maroon", 0x800000), ("red", 0xff0000), ("purple", 0x800080), ("fuchsia", 0xff00ff), ("green", 0x008000),
    ("lime", 0x00ff00), ("olive", 0x808000), ("yellow", 0xffff00), ("navy", 0x000080), ("blue", 0x0000ff),
    ("teal", 0x008080), ("aqua", 0x00ffff), ("orange", 0xffa500), ("pink", 0xffc0cb),
];

fn color(text: &str, dark: bool, depth: u32) -> Option<Color> {
    let text = text.trim().to_ascii_lowercase();
    if depth > 16 {
        return None;
    }
    if let Some(hex) = text.strip_prefix('#') {
        return hex_color(hex);
    }
    if text == "transparent" {
        return Some(Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
    }
    if let Some((_, rgb)) = NAMED.iter().find(|named| named.0 == text) {
        return Some(Color::hex(*rgb));
    }
    let (function, rest) = text.split_once('(')?;
    let inside = rest.strip_suffix(')')?;
    let arguments = split_outside(inside, |c| c == b',');
    match function {
        "light-dark" if arguments.len() == 2 => color(arguments[usize::from(dark)], dark, depth + 1),
        "color-mix" if arguments.len() == 3 => mix(&arguments, dark, depth),
        "rgb" | "rgba" | "hsl" | "hsla" | "oklab" | "oklch" => notation(function, inside),
        _ => None,
    }
}

fn hex_color(hex: &str) -> Option<Color> {
    if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let wide: String = match hex.len() {
        3 | 4 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => hex.to_owned(),
        _ => return None,
    };
    let part = |at: usize| wide.get(at..at + 2).and_then(|two| u8::from_str_radix(two, 16).ok());
    let channel = |at: usize| part(at).map(|value| f64::from(value) / 255.0);
    Some(Color::srgb([channel(0)?, channel(2)?, channel(4)?], channel(6).unwrap_or(1.0)))
}

/// A number, or a percentage of `whole`, or an angle in degrees.
fn component(text: &str, whole: f64) -> Option<f64> {
    number(text, &|value, unit| match unit {
        "" | "deg" => Some(value),
        "%" => Some(value / 100.0 * whole),
        "turn" => Some(value * 360.0),
        "rad" => Some(value.to_degrees()),
        "grad" => Some(value * 0.9),
        _ => None,
    })
}

/// `rgb()`, `hsl()`, `oklab()` and `oklch()`.
fn notation(function: &str, inside: &str) -> Option<Color> {
    let parts = split_outside(inside, |c| c == b'/');
    let words: Vec<&str> = split_outside(parts[0], |c| c == b',' || c.is_ascii_whitespace())
        .into_iter()
        .filter(|word| !word.is_empty())
        .collect();
    let opacity = match (words.len(), parts.len()) {
        (3, 1) => None,
        (3, 2) => Some(parts[1]),
        (4, 1) => Some(words[3]),
        _ => return None,
    };
    let alpha = opacity.map_or(Some(1.0), |text| component(text, 1.0))?;
    let of = |at: usize, whole: f64| component(words[at], whole);
    Some(match function {
        "rgb" | "rgba" => Color::srgb([of(0, 255.0)? / 255.0, of(1, 255.0)? / 255.0, of(2, 255.0)? / 255.0], alpha),
        "hsl" | "hsla" => {
            let hue = of(0, 360.0)?.rem_euclid(360.0);
            let saturation = (of(1, 100.0)? / 100.0).clamp(0.0, 1.0);
            let lightness = (of(2, 100.0)? / 100.0).clamp(0.0, 1.0);
            let amount = saturation * lightness.min(1.0 - lightness);
            let channel = |n: f64| {
                let k = (n + hue / 30.0) % 12.0;
                lightness - amount * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
            };
            Color::srgb([channel(0.0), channel(8.0), channel(4.0)], alpha)
        }
        "oklab" => Color::oklab([of(0, 1.0)?, of(1, 0.4)?, of(2, 0.4)?], alpha),
        _ => {
            let (lightness, chroma, hue) = (of(0, 1.0)?, of(1, 0.4)?.max(0.0), of(2, 360.0)?.to_radians());
            Color::oklab([lightness, chroma * hue.cos(), chroma * hue.sin()], alpha)
        }
    })
}

/// `color-mix(in <space>, <color> <share>?, <color> <share>?)`.
fn mix(arguments: &[&str], dark: bool, depth: u32) -> Option<Color> {
    let mut method = arguments[0].split_whitespace();
    if method.next() != Some("in") {
        return None;
    }
    let space = method.next()?;
    // Only the shorter way round the hue, which is the usual one.
    if method.next().is_some_and(|word| word != "shorter") {
        return None;
    }
    let item = |text: &str| -> Option<(Color, Option<f64>)> {
        let (mut color_text, mut share) = (None, None);
        for word in split_outside(text, |c| c.is_ascii_whitespace()).into_iter().filter(|w| !w.is_empty()) {
            if word.ends_with('%') && !word.contains('(') {
                share = Some(component(word, 1.0)?);
            } else if color_text.replace(word).is_some() {
                return None;
            }
        }
        Some((color(color_text?, dark, depth + 1)?, share))
    };
    let (first, second) = (item(arguments[1])?, item(arguments[2])?);
    let (p, q) = match (first.1, second.1) {
        (Some(p), Some(q)) => (p, q),
        (Some(p), None) => (p, 1.0 - p),
        (None, Some(q)) => (1.0 - q, q),
        (None, None) => (0.5, 0.5),
    };
    let total = p + q;
    if p < 0.0 || q < 0.0 || total <= 0.0 {
        return None;
    }
    let (p, q, strength) = (p / total, q / total, total.min(1.0));
    let coordinates = |color: Color| -> Option<[f64; 3]> {
        Some(match space {
            "srgb" => [to_gamma(color.r), to_gamma(color.g), to_gamma(color.b)],
            "srgb-linear" => [color.r, color.g, color.b],
            "oklab" => color.to_oklab(),
            "oklch" => {
                let [l, a, b] = color.to_oklab();
                [l, a.hypot(b), b.atan2(a).to_degrees()]
            }
            _ => return None,
        })
    };
    let (x, y) = (coordinates(first.0)?, coordinates(second.0)?);
    let alpha = first.0.a * p + second.0.a * q;
    // Opacity weighs the colours, not their hue.
    let weigh = |i: usize| {
        if alpha > 0.0 {
            (x[i] * first.0.a * p + y[i] * second.0.a * q) / alpha
        } else {
            x[i] * p + y[i] * q
        }
    };
    let mut out = [weigh(0), weigh(1), weigh(2)];
    if space == "oklch" {
        // A grey has no hue of its own: the other's is taken.
        let grey = |c: [f64; 3]| c[1] < 1e-4;
        let (from, to) = match (grey(x), grey(y)) {
            (true, false) => (y[2], y[2]),
            (false, true) => (x[2], x[2]),
            _ => (x[2], y[2]),
        };
        let way = (to - from + 180.0).rem_euclid(360.0) - 180.0;
        out[2] = from + way * q;
    }
    let opacity = alpha * strength;
    Some(match space {
        "srgb" => Color::srgb(out, opacity),
        "srgb-linear" => Color { r: out[0], g: out[1], b: out[2], a: opacity },
        "oklab" => Color::oklab(out, opacity),
        _ => {
            let hue = out[2].to_radians();
            Color::oklab([out[0], out[1] * hue.cos(), out[1] * hue.sin()], opacity)
        }
    })
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;
