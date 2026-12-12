//! "Update available": the team server runs a newer Apiferry than this app. The button runs the
//! same install script as the install page (it checks the download's SHA-256), pinned to the
//! server's version, then restarts into the new app. Nothing is asked of GitHub until it's clicked.
use crate::net::Method;
use crate::state::State;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

const SITE: &str = "https://saikatnjm.github.io/apiferry";
pub const INSTALL_PAGE: &str = "https://saikatnjm.github.io/apiferry/install.html";

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Update {
    #[default]
    None,
    /// The server's version, newer than this app.
    Available(String),
    Running(String),
    /// Installed: restart into this program.
    Done(PathBuf),
}

fn parse(v: &str) -> (u32, u32, u32) {
    let mut it = v
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

/// Is `server` a newer release than this app?
pub fn newer(server: &str) -> bool {
    parse(server) > parse(env!("CARGO_PKG_VERSION"))
}

/// The team server's version (from /info): offer an update when it's newer.
pub fn seen(st: &mut State, version: &str) {
    if !st.settings.prefs.update_offer || !matches!(st.update, Update::None | Update::Available(_)) {
        return;
    }
    st.update = if newer(version) {
        Update::Available(version.to_string())
    } else {
        Update::None
    };
}

/// Ask the team server its version (only team servers: "This computer" is this app).
pub fn check(st: &mut State) {
    if !matches!(st.conn, crate::state::Conn::Server(_)) || !st.settings.prefs.update_offer {
        return;
    }
    st.net.call::<Value>(Method::Get, "/info", None, |st, res| {
        if let Some(v) = res.ok().and_then(|v| v["version"].as_str().map(str::to_string)) {
            seen(st, &v);
        }
    });
}

/// The install script for this copy, and the program it leaves behind. None: installed some
/// other way (a .deb, a build from source), so the install page says how.
fn installer(version: &str) -> Option<(Command, PathBuf)> {
    let url = format!("https://github.com/saikatnjm/apiferry/releases/download/v{version}");
    let exe = std::env::current_exe().ok()?;
    if cfg!(windows) {
        let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Programs\Apiferry");
        let mut c = Command::new("powershell");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &format!("$env:APIFERRY_URL='{url}'; irm {SITE}/app.ps1 | iex"),
        ]);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000); // no console window
        return Some((c, dir.join("Apiferry.exe")));
    }
    let script = format!("(curl -fsSL {SITE}/app.sh || wget -qO- {SITE}/app.sh) | sh");
    let mut c = Command::new("sh");
    c.args(["-c", &script]).env("APIFERRY_URL", &url);
    if cfg!(target_os = "macos") {
        // …/Apiferry.app/Contents/MacOS/apiferry, where the script installs (/Applications or ~/Applications)
        let app = exe.ancestors().nth(3)?;
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let place = app.parent()?;
        let ok = app.ends_with("Apiferry.app") && (place == std::path::Path::new("/Applications") || place == home.join("Applications"));
        return ok.then_some((c, exe));
    }
    // Linux: the one-line install (a program named apiferry outside /usr, which belongs to the .deb)
    let ok = exe.file_name()? == "apiferry" && !exe.starts_with("/usr");
    c.env("APIFERRY_DIR", exe.parent()?);
    ok.then_some((c, exe))
}

/// The button: install the server's version in the background, or open the install page.
pub fn start(st: &mut State, ctx: &eframe::egui::Context) {
    let Update::Available(version) = st.update.clone() else { return };
    let Some((mut cmd, exe)) = installer(&version) else {
        ctx.open_url(eframe::egui::OpenUrl::new_tab(INSTALL_PAGE));
        st.toast(format!(
            "Install Apiferry {version} the way you installed this copy: the install page says how"
        ));
        return;
    };
    st.update = Update::Running(version.clone());
    let net = st.net.clone();
    let before = std::fs::metadata(&exe).and_then(|m| m.modified()).ok();
    std::thread::spawn(move || {
        let ok = cmd
            .stdin(std::process::Stdio::null())
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        // trust the file, not just the exit code: the program must have been replaced
        let changed = std::fs::metadata(&exe)
            .and_then(|m| m.modified())
            .ok()
            .is_some_and(|t| Some(t) != before);
        net.post(move |st| {
            if ok && changed {
                st.update = Update::Done(exe);
                st.toast(format!("Apiferry {version} is installed. Restart to use it"));
            } else {
                st.update = Update::Available(version);
                st.error(format!(
                    "The update didn't install. Try again, or use the install page: {INSTALL_PAGE}"
                ));
            }
        });
    });
}

/// Start the new program and close this one (tabs are saved on the way out).
pub fn restart(st: &mut State, ctx: &eframe::egui::Context) {
    let Update::Done(exe) = &st.update else { return };
    let started = if cfg!(target_os = "macos") {
        exe.ancestors()
            .nth(3)
            .map(|app| Command::new("open").arg("-n").arg(app).spawn().is_ok())
            .unwrap_or(false)
    } else {
        Command::new(exe).spawn().is_ok()
    };
    if started {
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Close);
    } else {
        st.error("Couldn't start the new version. Close Apiferry and open it again.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(parse("0.2.10") > parse("0.2.9"));
        assert!(parse("v1.0.0") > parse("0.9.9"));
        assert_eq!(parse("0.2.5-rc1"), (0, 2, 5));
        assert!(!newer(env!("CARGO_PKG_VERSION")));
        assert!(!newer("0.0.1"));
        assert!(newer("999.0.0"));
    }
}
