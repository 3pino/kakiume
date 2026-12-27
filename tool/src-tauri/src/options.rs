//! The command line: `kakiume-tool [--page history|dictionary|romaji|symbols|bindings|modes|conversion|settings] [--settings <settings.jsonc>]`,
//! `kakiume-tool --register [--reading <hiragana>] [--surface <text>] [--settings <settings.jsonc>]`,
//! `kakiume-tool --reload-ime` and `kakiume-tool --migrate`.
use std::path::PathBuf;

/// `kakiume-tool --reload-ime`, on its own: no window, only the restart of the input method
/// (`ime::reload_from_command_line`). Pinohub runs it after it installed Kakiume.
pub const RELOAD_IME: &str = "--reload-ime";

pub fn is_reload_ime(args: &[String]) -> bool {
    args == [RELOAD_IME]
}

/// `kakiume-tool --migrate`, on its own: no window, only the move of the data folder (`data_folder`). The installers
/// run it.
pub const MIGRATE: &str = "--migrate";

pub fn is_migrate(args: &[String]) -> bool {
    args == [MIGRATE]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    History,
    Dictionary,
    Romaji,
    Symbols,
    Bindings,
    Modes,
    Conversion,
    Settings,
}
impl Page {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "history" => Some(Self::History),
            "dictionary" => Some(Self::Dictionary),
            "romaji" => Some(Self::Romaji),
            "symbols" => Some(Self::Symbols),
            "bindings" => Some(Self::Bindings),
            "modes" => Some(Self::Modes),
            "conversion" => Some(Self::Conversion),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::History => "history",
            Self::Dictionary => "dictionary",
            Self::Romaji => "romaji",
            Self::Symbols => "symbols",
            Self::Bindings => "bindings",
            Self::Modes => "modes",
            Self::Conversion => "conversion",
            Self::Settings => "settings",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub page: Page,
    pub settings: Option<PathBuf>,
    /// `--register`: only the window that adds one word, with this reading and surface.
    pub register: Option<(String, String)>,
}

const USAGE: &str = "usage: kakiume-tool [--page history|dictionary|romaji|symbols|bindings|modes|conversion|settings] [--settings settings.jsonc]\n       kakiume-tool --register [--reading <hiragana>] [--surface <text>] [--settings settings.jsonc]\n       kakiume-tool --reload-ime\n       kakiume-tool --migrate";

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Options, String> {
    let mut options = Options {
        page: Page::History,
        settings: None,
        register: None,
    };
    let (mut reading, mut surface) = (String::new(), String::new());
    let mut register = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--page" => {
                let name = args.next().ok_or("--page needs a name")?;
                options.page = Page::parse(&name)
                    .ok_or("--page must be history, dictionary, romaji, symbols, bindings, modes, conversion or settings")?;
            }
            "--settings" => {
                options.settings = Some(args.next().ok_or("--settings needs a path")?.into())
            }
            "--register" => register = true,
            "--reading" => reading = args.next().ok_or("--reading needs a text")?,
            "--surface" => surface = args.next().ok_or("--surface needs a text")?,
            _ => return Err(USAGE.into()),
        }
    }
    if register {
        options.register = Some((reading, surface));
    } else if !reading.is_empty() || !surface.is_empty() {
        return Err("--reading and --surface need --register".into());
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_all(args: &[&str]) -> Result<Options, String> {
        parse(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn the_defaults_open_the_history() {
        let options = parse_all(&[]).unwrap();
        assert_eq!(options.page, Page::History);
        assert_eq!(options.settings, None);
        assert_eq!(options.register, None);
    }

    #[test]
    fn a_page_and_a_settings_file_are_taken() {
        let options = parse_all(&["--page", "dictionary", "--settings", "/tmp/s.lua"]).unwrap();
        assert_eq!(options.page, Page::Dictionary);
        assert_eq!(options.settings, Some(PathBuf::from("/tmp/s.lua")));
        assert_eq!(parse_all(&["--page", "conversion"]).unwrap().page, Page::Conversion);
        assert_eq!(parse_all(&["--page", "bindings"]).unwrap().page, Page::Bindings);
        assert!(parse_all(&["--page", "other"]).is_err());
        assert!(parse_all(&["--page"]).is_err());
    }

    #[test]
    fn the_reload_of_the_input_method_is_asked_alone() {
        let args = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert!(is_reload_ime(&args(&["--reload-ime"])));
        assert!(!is_reload_ime(&args(&[])));
        // With other options it is an unknown one (the usage error)
        assert!(!is_reload_ime(&args(&["--reload-ime", "--page", "settings"])));
        assert!(parse_all(&["--reload-ime", "--page", "settings"]).is_err());
        assert!(is_migrate(&args(&["--migrate"])));
        assert!(!is_migrate(&args(&["--reload-ime"])));
        assert!(parse_all(&["--migrate", "--page", "settings"]).is_err());
    }

    #[test]
    fn the_register_window_takes_a_reading_and_a_surface() {
        let options = parse_all(&["--register", "--reading", "かきうめ", "--surface", "書埋"]).unwrap();
        assert_eq!(options.register, Some(("かきうめ".into(), "書埋".into())));
        // They mean nothing without --register, and unknown options are refused.
        assert!(parse_all(&["--reading", "かきうめ"]).is_err());
        assert!(parse_all(&["--unknown"]).is_err());
    }
}
