//! Windows: offer, once, to add Start menu and desktop shortcuts with Apiferry's icon (the
//! portable `.exe` installs nothing by itself). Skipped when the installer already made them.
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

const ICON: &[u8] = include_bytes!("../../desktop/icons/icon.ico");

fn marker() -> PathBuf {
    crate::persist::data_dir().join("shortcuts-asked")
}

/// First run of a copy with no Start menu shortcut: ask (only once, whatever the answer).
pub fn should_ask() -> bool {
    let in_menu = std::env::var_os("APPDATA")
        .map(|a| Path::new(&a).join(r"Microsoft\Windows\Start Menu\Programs\Apiferry.lnk").exists())
        .unwrap_or(false);
    if in_menu || marker().exists() {
        return false;
    }
    let _ = std::fs::create_dir_all(crate::persist::data_dir());
    let _ = std::fs::write(marker(), "");
    true
}

/// A copy downloaded in a browser carries the "came from the internet" mark, so Windows warns on
/// every start, shortcuts included. The person chose to run it, so drop the mark (as the installer's
/// Unblock-File does): delete the file's Zone.Identifier stream. Nothing happens if there is none.
pub fn unblock_self() {
    if let Ok(exe) = std::env::current_exe() {
        let mut mark = exe.into_os_string();
        mark.push(":Zone.Identifier");
        let _ = std::fs::remove_file(mark);
    }
}

/// PowerShell single-quoted string.
fn quote(s: &Path) -> String {
    format!("'{}'", s.to_string_lossy().replace('\'', "''"))
}

/// Make the two shortcuts, pointing at this program, in the background.
pub fn create() {
    let Ok(exe) = std::env::current_exe() else { return };
    let icon = crate::persist::data_dir().join("apiferry.ico");
    let _ = std::fs::write(&icon, ICON);
    let dir = exe.parent().unwrap_or(Path::new("."));
    let script = format!(
        "$s=New-Object -ComObject WScript.Shell; \
         foreach ($f in [Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop')) {{ \
         $l=$s.CreateShortcut((Join-Path $f 'Apiferry.lnk')); $l.TargetPath={}; $l.WorkingDirectory={}; \
         $l.IconLocation={}; $l.Description='Apiferry API client'; $l.Save() }}",
        quote(&exe),
        quote(dir),
        quote(&icon)
    );
    std::thread::spawn(move || {
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(0x0800_0000) // no console window
            .status();
    });
}
