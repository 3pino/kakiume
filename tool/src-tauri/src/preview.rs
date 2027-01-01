//! The picture of the candidate window on the theme page. The window is not drawn by the WebView:
//! `kakiume-preview` draws it with the code of the input method's own window.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const NAME: &str = if cfg!(windows) { "kakiume-preview.exe" } else { "kakiume-preview" };

/// Next to the tool in the packages; the Windows installer keeps it with the input method's files, in `x64`.
fn program(tool: &Path) -> Option<PathBuf> {
    let folder = tool.parent()?;
    [folder.join(NAME), folder.join("x64").join(NAME)].into_iter().find(|path| path.is_file())
}

fn draw(program: &Path, dark: bool) -> Result<Vec<u8>, String> {
    static DRAWN: AtomicUsize = AtomicUsize::new(0);
    let picture = std::env::temp_dir().join(format!(
        "kakiume-preview-{}-{}.png",
        std::process::id(),
        DRAWN.fetch_add(1, Ordering::Relaxed)
    ));
    let mut command = Command::new(program);
    command.arg("-o").arg(&picture);
    if dark {
        command.arg("--dark");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let drawn = match command.status() {
        Ok(status) if status.success() => std::fs::read(&picture).map_err(|error| error.to_string()),
        Ok(status) => Err(format!("{NAME}: {status}")),
        Err(error) => Err(format!("{NAME}: {error}")),
    };
    let _ = std::fs::remove_file(&picture);
    drawn
}

/// The PNG of the window with the shared theme of now, in light or dark; empty when this build has no
/// `kakiume-preview`.
#[tauri::command]
pub async fn candidate_preview(dark: bool) -> Result<tauri::ipc::Response, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let tool = std::env::current_exe().map_err(|error| error.to_string())?;
        let picture = match program(&tool) {
            Some(program) => draw(&program, dark)?,
            None => Vec::new(),
        };
        Ok(tauri::ipc::Response::new(picture))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_next_to_the_tool_or_in_x64() {
        let folder = std::env::temp_dir().join(format!("kakiume-preview-test-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("x64")).unwrap();
        let tool = folder.join("kakiume-tool");
        assert_eq!(program(&tool), None);
        std::fs::write(folder.join("x64").join(NAME), "").unwrap();
        assert_eq!(program(&tool), Some(folder.join("x64").join(NAME)));
        std::fs::write(folder.join(NAME), "").unwrap();
        assert_eq!(program(&tool), Some(folder.join(NAME)));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
