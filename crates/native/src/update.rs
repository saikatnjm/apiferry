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

/// The .deb this copy came from (the package owns /usr/bin/apiferry): download the new one, check
/// it against the release's SHA256SUMS, and install it through pkexec (the system's own password
/// prompt). Only for x86_64, the one .deb that is built.
fn deb(url: &str, exe: &std::path::Path) -> Option<Command> {
    let ours = exe.starts_with("/usr") && std::path::Path::new("/var/lib/dpkg/info/apiferry.list").exists();
    let pkexec = ["/usr/bin/pkexec", "/bin/pkexec"]
        .into_iter()
        .find(|p| std::path::Path::new(p).exists())?;
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) || !ours {
        return None;
    }
    let script = format!(
        "set -e; d=$(mktemp -d); trap 'rm -rf \"$d\"' EXIT; cd \"$d\"; \
         get() {{ curl -fsSL -o \"$1\" \"$2\" || wget -qO \"$1\" \"$2\"; }}; \
         get Apiferry-linux-x86_64.deb {url}/Apiferry-linux-x86_64.deb; get SHA256SUMS {url}/SHA256SUMS; \
         grep ' Apiferry-linux-x86_64.deb$' SHA256SUMS | sha256sum -c - >/dev/null; \
         {pkexec} dpkg -i \"$d/Apiferry-linux-x86_64.deb\""
    );
    let mut c = Command::new("sh");
    c.args(["-c", &script]);
    Some(c)
}

/// The install script for this copy, and the program it leaves behind (every system; None only
/// when the system says nothing about where home is).
fn installer(version: &str) -> Option<(Command, PathBuf)> {
    let url = format!("https://github.com/saikatnjm/apiferry/releases/download/v{version}");
    let exe = std::env::current_exe().ok()?;
    if let Some(c) = deb(&url, &exe) {
        return Some((c, exe));
    }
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
    let home = PathBuf::from(std::env::var_os("HOME")?);
    if cfg!(target_os = "macos") {
        // the script installs to /Applications when it can write there, else ~/Applications,
        // wherever this copy runs from (a disk image, Downloads): the new app opens from there
        let probe = std::path::Path::new("/Applications/.apiferry-update");
        let apps = if std::fs::write(probe, b"").is_ok() {
            let _ = std::fs::remove_file(probe);
            PathBuf::from("/Applications")
        } else {
            home.join("Applications")
        };
        return Some((c, apps.join("Apiferry.app/Contents/MacOS/apiferry")));
    }
    // Linux: a one-line install (named apiferry outside /usr) is replaced where it is; any other
    // copy (or a .deb on a system without pkexec) gets the one-line install in ~/.local/bin
    let dir = match exe.parent() {
        Some(d) if exe.file_name()? == "apiferry" && !exe.starts_with("/usr") => d.to_path_buf(),
        _ => home.join(".local/bin"),
    };
    c.env("APIFERRY_DIR", &dir);
    Some((c, dir.join("apiferry")))
}

/// The button: install the server's version in the background, or open the install page.
pub fn start(st: &mut State, ctx: &eframe::egui::Context) {
    let Update::Available(version) = st.update.clone() else { return };
    let _ = ctx;
    let Some((mut cmd, exe)) = installer(&version) else {
        by_hand(st, &version);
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
                st.update = Update::Available(version.clone());
                by_hand(st, &version);
            }
        });
    });
}

/// The install page's steps for this system: `#update-windows`, `#update-macos`, or the Linux
/// family from /etc/os-release (a .deb install is always Debian's steps).
fn steps_anchor() -> &'static str {
    if cfg!(windows) {
        return "update-windows";
    }
    if cfg!(target_os = "macos") {
        return "update-macos";
    }
    if std::path::Path::new("/var/lib/dpkg/info/apiferry.list").exists() {
        return "update-debian";
    }
    let os = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    linux_family(&os)
}

/// "ID=ubuntu" / "ID_LIKE=rhel fedora" → the install page's section for that family.
fn linux_family(os_release: &str) -> &'static str {
    let ids: Vec<String> = os_release
        .lines()
        .filter_map(|l| l.strip_prefix("ID=").or_else(|| l.strip_prefix("ID_LIKE=")))
        .flat_map(|v| v.trim_matches('"').split_whitespace().map(str::to_lowercase).collect::<Vec<_>>())
        .collect();
    let has = |names: &[&str]| ids.iter().any(|i| names.contains(&i.as_str()));
    if has(&["debian", "ubuntu"]) {
        "update-debian"
    } else if has(&["fedora", "rhel", "centos", "suse", "opensuse"]) || ids.iter().any(|i| i.starts_with("opensuse")) {
        "update-fedora"
    } else if has(&["arch"]) {
        "update-arch"
    } else {
        "update-linux"
    }
}

/// It couldn't update itself (no connection, the password prompt was closed): open the install
/// page at the steps for this system.
fn by_hand(st: &mut State, version: &str) {
    st.open_url = Some(format!("{INSTALL_PAGE}#{}", steps_anchor()));
    st.error(format!(
        "Couldn't install Apiferry {version} by itself. The steps for your system are open in your browser."
    ));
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

    #[test]
    fn linux_families() {
        assert_eq!(linux_family("NAME=\"Ubuntu\"\nID=ubuntu\nID_LIKE=debian\n"), "update-debian");
        assert_eq!(linux_family("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n"), "update-debian");
        assert_eq!(linux_family("ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\"\n"), "update-fedora");
        assert_eq!(
            linux_family("ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n"),
            "update-fedora"
        );
        assert_eq!(linux_family("ID=manjaro\nID_LIKE=arch\n"), "update-arch");
        assert_eq!(linux_family("ID=nixos\n"), "update-linux");
        assert_eq!(linux_family(""), "update-linux");
    }
}
