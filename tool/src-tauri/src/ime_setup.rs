//! What 初期設定 does so that Kakiume can be typed with: adds it to the input methods (Windows: the Japanese language
//! and the profile; Linux: fcitx5's group, and the 半角/全角 key that fcitx5 would take for itself), and on KDE makes
//! fcitx5 the virtual keyboard. Only ever on request: the pages call it in a first run, or when a button is pressed.

#[derive(serde::Serialize, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Ime {
    /// Kakiume is one of the input methods.
    added: bool,
    /// KDE (Wayland) without fcitx5: no input method can be typed with yet.
    fcitx_disabled: bool,
}

#[tauri::command]
pub async fn ime_state() -> Result<Ime, String> {
    tauri::async_runtime::spawn_blocking(platform::state)
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn ime_add() -> Result<Ime, String> {
    tauri::async_runtime::spawn_blocking(|| {
        // A thread of its own: switching the input method on Windows reaches every window, this tool's too, and the
        // thread that shows the window must be free to answer.
        std::thread::spawn(platform::add).join().map_err(|_| "Kakiume を追加できません".to_owned())??;
        Ok(platform::state())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn ime_enable_fcitx() -> Result<Ime, String> {
    tauri::async_runtime::spawn_blocking(|| {
        platform::enable_fcitx()?;
        Ok(platform::state())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Where the input methods are set by hand, for when adding did not work.
#[tauri::command]
pub fn ime_settings() -> Result<(), String> {
    platform::open_settings()
}

/// Whether the keyboard has no 半角/全角 key.
pub fn english_keyboard() -> bool {
    platform::english_keyboard()
}

#[cfg(target_os = "linux")]
mod platform {
    use super::Ime;
    use crate::ime::linux::{busctl, connect_through_kwin, is_running, keyboard_on, reload_in_child};
    use serde_json::Value;
    use std::path::Path;
    use std::process::Command;
    use std::time::Duration;

    const CONTROLLER: [&str; 3] = ["org.fcitx.Fcitx5", "/controller", "org.fcitx.Fcitx.Controller1"];
    const CONFIG: &str = "fcitx://config/global";
    const KWIN_ENTRY: &str = "/usr/share/applications/org.fcitx.Fcitx5.desktop";
    const NAME: &str = "kakiume";

    fn output(program: &str, args: &[&str]) -> Option<String> {
        let output = Command::new(program).args(args).output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    fn variable(name: &str) -> String {
        std::env::var(name).unwrap_or_default()
    }

    fn kde_wayland() -> bool {
        variable("XDG_CURRENT_DESKTOP").split(':').any(|name| name == "KDE") && !variable("WAYLAND_DISPLAY").is_empty()
    }

    fn fcitx_disabled() -> bool {
        // Applications given an input method module type through fcitx5 without KWin
        if !kde_wayland() || ["GTK_IM_MODULE", "QT_IM_MODULE"].iter().any(|name| variable(name).contains("fcitx")) {
            return false;
        }
        let chosen = output("kreadconfig6", &["--file", "kwinrc", "--group", "Wayland", "--key", "InputMethod"])
            .is_some_and(|entry| entry.contains("fcitx"));
        !chosen || !keyboard_on()
    }

    /// Calls fcitx5 and gives what it answers. Never starts one, which D-Bus activation would do.
    fn call(method: &str, signature: &[&str]) -> Result<Value, String> {
        let [service, object, interface] = CONTROLLER;
        let mut args = vec!["--auto-start=no", "--json=short", "call", service, object, interface, method];
        args.extend_from_slice(signature);
        let reply = busctl(&args)?;
        if reply.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str::<Value>(&reply).map(|reply| reply["data"].clone()).map_err(|error| error.to_string())
    }

    /// fcitx5's group of input methods: its name, keyboard layout and members (name, layout).
    struct Group {
        name: String,
        layout: String,
        members: Vec<(String, String)>,
    }

    fn members(data: &Value) -> Vec<(String, String)> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        data.as_array()
            .map(|list| list.iter().map(|member| (text(&member[0]), text(&member[1]))).collect())
            .unwrap_or_default()
    }

    fn group() -> Result<Group, String> {
        let name = call("CurrentInputMethodGroup", &[])?[0].as_str().ok_or("no group")?.to_owned();
        let info = call("InputMethodGroupInfo", &["s", &name])?;
        Ok(Group { layout: info[0].as_str().unwrap_or_default().to_owned(), members: members(&info[1]), name })
    }

    /// Whether fcitx5 has read Kakiume's addon.
    fn known() -> Result<bool, String> {
        let available = call("AvailableInputMethods", &[])?;
        Ok(available[0].as_array().is_some_and(|list| list.iter().any(|entry| entry[0] == NAME)))
    }

    /// The members with Kakiume first, which is then the input method in use; `None` when it already is one.
    fn with_kakiume(members: &[(String, String)]) -> Option<Vec<(String, String)>> {
        if members.iter().any(|(name, _)| name == NAME) {
            return None;
        }
        let mut all = vec![(NAME.to_owned(), String::new())];
        all.extend_from_slice(members);
        Some(all)
    }

    /// The keys of `TriggerKeys` in fcitx5's global configuration without 半角/全角; `None` when it is not one of them.
    fn without_zenkaku(config: &Value) -> Option<Vec<String>> {
        let list = config[0]["data"]["Hotkey"]["data"]["TriggerKeys"]["data"].as_object()?;
        let mut keys: Vec<(usize, &str)> = list
            .iter()
            .filter_map(|(at, key)| Some((at.parse().ok()?, key["data"].as_str()?)))
            .collect();
        keys.sort_unstable();
        let kept: Vec<String> = keys
            .iter()
            .map(|(_, key)| (*key).to_owned())
            .filter(|key| !key.contains("Zenkaku") && !key.contains("Hankaku"))
            .collect();
        (kept.len() != keys.len()).then_some(kept)
    }

    fn set_group(group: &Group, members: &[(String, String)]) -> Result<(), String> {
        let count = members.len().to_string();
        let mut args = vec!["ssa(ss)", &group.name, &group.layout, &count];
        for (name, layout) in members {
            args.extend([name.as_str(), layout.as_str()]);
        }
        call("SetInputMethodGroupInfo", &args).map(|_| ())
    }

    /// Kakiume switches Japanese input itself, so the key must reach it.
    fn give_up_zenkaku() -> Result<(), String> {
        let Some(keys) = without_zenkaku(&call("GetConfig", &["s", CONFIG])?) else { return Ok(()) };
        let count = keys.len().to_string();
        let at: Vec<String> = (0..keys.len()).map(|at| at.to_string()).collect();
        let mut args = vec!["sv", CONFIG, "a{sv}", "1", "Hotkey", "a{sv}", "1", "TriggerKeys", "a{sv}", &count];
        for (at, key) in at.iter().zip(&keys) {
            args.extend([at.as_str(), "s", key.as_str()]);
        }
        call("SetConfig", &args).map(|_| ())
    }

    fn wait_for_answer() -> Result<(), String> {
        for _ in 0..50 {
            if call("CanRestart", &[]).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err("Fcitx 5 が起動していません".into())
    }

    pub fn state() -> Ime {
        Ime {
            added: group().is_ok_and(|group| group.members.iter().any(|(name, _)| name == NAME)),
            fcitx_disabled: fcitx_disabled(),
        }
    }

    /// The keyboard's layout for a fcitx5 that has never run for this user. Its first group takes a layout of its
    /// own (`us` when it cannot tell), and fcitx5 sets KDE and GNOME to the group's layout: a Japanese keyboard
    /// would turn into an American one.
    fn layout_to_keep() -> Option<String> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".config")))?;
        if config.join("fcitx5/profile").exists() || is_running() {
            return None;
        }
        layout()
    }

    /// The members with the keyboard of `layout` in place of that of `old`.
    fn with_keyboard(members: &[(String, String)], old: &str, layout: &str) -> Vec<(String, String)> {
        let before = format!("keyboard-{old}");
        members
            .iter()
            .map(|(name, own)| match *name == before {
                true => (format!("keyboard-{layout}"), own.clone()),
                false => (name.clone(), own.clone()),
            })
            .collect()
    }

    fn keep_layout(layout: String) -> Result<(), String> {
        wait_for_answer()?;
        let group = group()?;
        if group.layout == layout {
            return Ok(());
        }
        let members = with_keyboard(&group.members, &group.layout, &layout);
        set_group(&Group { layout, ..group }, &members)
    }

    pub fn add() -> Result<(), String> {
        // On KDE only KWin's fcitx5 can type; elsewhere it starts on its own
        if !is_running() && !kde_wayland() {
            let layout = layout_to_keep();
            Command::new("fcitx5")
                .arg("-d")
                .status()
                .map_err(|_| "Fcitx 5 が起動していません".to_owned())?;
            if let Some(layout) = layout {
                keep_layout(layout).map_err(|_| "Fcitx 5 の設定を変更できません".to_owned())?;
            }
        }
        wait_for_answer()?;
        if !known()? {
            // Started before Kakiume was installed
            reload_in_child().map_err(|failure| failure.japanese().to_owned())?;
            wait_for_answer()?;
            if !known()? {
                return Err("Fcitx 5 に Kakiume がありません".into());
            }
        }
        let failed = |_| "Fcitx 5 の設定を変更できません".to_owned();
        let group = group().map_err(failed)?;
        if let Some(members) = with_kakiume(&group.members) {
            set_group(&group, &members).map_err(failed)?;
        }
        give_up_zenkaku().map_err(failed)
    }

    pub fn enable_fcitx() -> Result<(), String> {
        if !Path::new(KWIN_ENTRY).is_file() {
            return Err("Fcitx 5 がインストールされていません".into());
        }
        let layout = layout_to_keep();
        connect_through_kwin(KWIN_ENTRY).map_err(|failure| failure.japanese().to_owned())?;
        match layout {
            Some(layout) => keep_layout(layout).map_err(|_| "Fcitx 5 の設定を変更できません".to_owned()),
            None => Ok(()),
        }
    }

    pub fn open_settings() -> Result<(), String> {
        Command::new("fcitx5-configtool")
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("fcitx5-configtool: {error}"))
    }

    /// The first keyboard layout as fcitx5 names it (`jp`, `us-colemak`): what KDE is set to, else the system's.
    fn layout() -> Option<String> {
        let kde = |key: &str| output("kreadconfig6", &["--file", "kxkbrc", "--group", "Layout", "--key", key]);
        if let Some(layouts) = kde("LayoutList").filter(|_| kde("Use").as_deref() == Some("true")) {
            return first_layout(&layouts, &kde("VariantList").unwrap_or_default());
        }
        let system = std::fs::read_to_string("/etc/default/keyboard").unwrap_or_default();
        first_layout(&system_value(&system, "XKBLAYOUT"), &system_value(&system, "XKBVARIANT"))
            .or_else(|| first_layout(&group().ok()?.layout, ""))
    }

    fn first_layout(layouts: &str, variants: &str) -> Option<String> {
        let first = |list: &str| list.split(',').next().unwrap_or_default().trim().to_owned();
        let (layout, variant) = (first(layouts), first(variants));
        match (layout.is_empty(), variant.is_empty()) {
            (true, _) => None,
            (false, true) => Some(layout),
            (false, false) => Some(format!("{layout}-{variant}")),
        }
    }

    fn system_value(text: &str, name: &str) -> String {
        text.lines()
            .find_map(|line| line.trim().strip_prefix(name)?.strip_prefix('='))
            .map(|value| value.trim_matches('"').to_owned())
            .unwrap_or_default()
    }

    pub fn english_keyboard() -> bool {
        layout().is_some_and(|layout| layout != "jp" && !layout.starts_with("jp-"))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use serde_json::json;

        fn named(names: &[&str]) -> Vec<(String, String)> {
            names.iter().map(|name| ((*name).to_owned(), String::new())).collect()
        }

        #[test]
        fn kakiume_becomes_the_first_of_the_group() {
            let before = members(&json!([["keyboard-us", ""], ["mozc", ""]]));
            assert_eq!(with_kakiume(&before), Some(named(&["kakiume", "keyboard-us", "mozc"])));
            // Where the user put it, it stays
            assert_eq!(with_kakiume(&named(&["keyboard-us", "kakiume"])), None);
        }

        #[test]
        fn only_the_zenkaku_key_is_taken_from_fcitx5() {
            // What busctl --json=short gives for GetConfig
            let config = json!([{ "type": "a{sv}", "data": { "Hotkey": { "type": "a{sv}", "data": {
                "TriggerKeys": { "type": "a{sv}", "data": {
                    "2": { "type": "s", "data": "Hangul" },
                    "0": { "type": "s", "data": "Control+space" },
                    "1": { "type": "s", "data": "Zenkaku_Hankaku" },
                } },
            } } } }, []]);
            assert_eq!(without_zenkaku(&config), Some(vec!["Control+space".to_owned(), "Hangul".to_owned()]));
            let without = json!([{ "data": { "Hotkey": { "data": { "TriggerKeys": { "data": {
                "0": { "data": "Control+space" },
            } } } } } }]);
            assert_eq!(without_zenkaku(&without), None);
        }

        #[test]
        fn the_keyboard_keeps_its_layout() {
            let text = "# KEYBOARD\nXKBMODEL=\"pc105\"\nXKBLAYOUT=\"jp,us\"\nXKBVARIANT=\"\"\n";
            assert_eq!(system_value(text, "XKBLAYOUT"), "jp,us");
            assert_eq!(first_layout("jp,us", "").as_deref(), Some("jp"));
            assert_eq!(first_layout("us,jp", "colemak,").as_deref(), Some("us-colemak"));
            assert_eq!(first_layout("", ""), None);
            // What a new fcitx5 made on a Japanese keyboard when it could not tell
            assert_eq!(
                with_keyboard(&named(&["keyboard-us", "mozc"]), "us", "jp"),
                named(&["keyboard-jp", "mozc"])
            );
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::Ime;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use windows::core::{s, w, GUID, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardType, HKL};
    use windows::Win32::UI::TextServices::{
        CLSID_TF_InputProcessorProfiles, ITfInputProcessorProfileMgr, TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE,
        TF_IPPMF_ENABLEPROFILE, TF_IPPMF_FORSESSION, TF_PROFILETYPE_INPUTPROCESSOR,
    };

    // The service and profile the DLL registers (adapters/windows/tsf.cpp)
    const SERVICE: GUID = GUID::from_u128(0x409a49a3_d87c_4712_a15a_191d31f1d130);
    const PROFILE: GUID = GUID::from_u128(0xbb44f392_37db_44e0_8783_efb4e880bda5);
    const JAPANESE: u16 = 0x0411;
    const TIP: PCWSTR = w!("0411:{409A49A3-D87C-4712-A15A-191D31F1D130}{BB44F392-37DB-44E0-8783-EFB4E880BDA5}");
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Whether a language of the user has Kakiume among its input methods.
    fn added() -> bool {
        Command::new("reg.exe")
            .args([
                "query",
                r"HKCU\Control Panel\International\User Profile",
                "/s",
                "/f",
                "409A49A3-D87C-4712-A15A-191D31F1D130",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .is_ok_and(|output| {
                String::from_utf8_lossy(&output.stdout).contains("{409A49A3-D87C-4712-A15A-191D31F1D130}")
            })
    }

    pub fn state() -> Ime {
        Ime { added: added(), fcitx_disabled: false }
    }

    type LayoutOrTip = unsafe extern "system" fn(PCWSTR, u32) -> i32;

    /// `InstallLayoutOrTip` and `SetDefaultLayoutOrTip` of input.dll, which has no import library.
    fn layout_or_tip(name: windows::core::PCSTR) -> Option<LayoutOrTip> {
        // SAFETY: a system DLL, and both functions have this signature
        unsafe {
            let library = LoadLibraryExW(w!("input.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let found = GetProcAddress(library, name)?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, LayoutOrTip>(found))
        }
    }

    pub fn add() -> Result<(), String> {
        let failed = || "Kakiume を追加できません".to_owned();
        let install = layout_or_tip(s!("InstallLayoutOrTip")).ok_or_else(failed)?;
        let choose = layout_or_tip(s!("SetDefaultLayoutOrTip")).ok_or_else(failed)?;
        // SAFETY: TIP is a constant string
        unsafe {
            // Adds the Japanese language too where it is not there
            if install(TIP, 0) == 0 {
                return Err(failed());
            }
            // The one a newly started application types with
            choose(TIP, 0);
            // And the one of the applications that run now
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let manager: ITfInputProcessorProfileMgr =
                CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER).map_err(|_| failed())?;
            manager
                .ActivateProfile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    JAPANESE,
                    &SERVICE,
                    &PROFILE,
                    HKL::default(),
                    TF_IPPMF_FORSESSION | TF_IPPMF_ENABLEPROFILE | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE,
                )
                .map_err(|_| failed())
        }
    }

    pub fn enable_fcitx() -> Result<(), String> {
        Err("Linux only".into())
    }

    pub fn open_settings() -> Result<(), String> {
        tauri_kit::session_end::spawn(Command::new("explorer.exe").arg("ms-settings:regionlanguage"))
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// 7: a Japanese keyboard.
    pub fn english_keyboard() -> bool {
        // SAFETY: no pointers
        unsafe { GetKeyboardType(0) != 7 }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use super::Ime;

    pub fn state() -> Ime {
        Ime::default()
    }
    pub fn add() -> Result<(), String> {
        Err("unsupported".into())
    }
    pub fn enable_fcitx() -> Result<(), String> {
        Err("unsupported".into())
    }
    pub fn open_settings() -> Result<(), String> {
        Err("unsupported".into())
    }
    pub fn english_keyboard() -> bool {
        false
    }
}
