//! Small JSON files in the app's config folder: saved servers and their sign-ins, settings,
//! history, open tabs and this device's current variable values. No extra crates: the folder
//! comes from the usual environment variables.
//!
//!   Linux:   $XDG_CONFIG_HOME/apiferry-native  (else ~/.config/apiferry-native)
//!   macOS:   ~/Library/Application Support/apiferry-native
//!   Windows: %APPDATA%\apiferry-native
//!   any:     $APIFERRY_NATIVE_CONFIG overrides it (tests, portable installs)
use crate::theme::ThemeKind;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("APIFERRY_NATIVE_CONFIG") {
        return PathBuf::from(d);
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    if cfg!(windows) {
        if let Some(a) = std::env::var_os("APPDATA") {
            return PathBuf::from(a).join("apiferry-native");
        }
    }
    if cfg!(target_os = "macos") {
        return home().join("Library/Application Support/apiferry-native");
    }
    match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x).join("apiferry-native"),
        None => home().join(".config/apiferry-native"),
    }
}

/// Where "This computer" keeps its database.
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("APIFERRY_NATIVE_DATA") {
        return PathBuf::from(d);
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    if cfg!(windows) {
        if let Some(a) = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("APPDATA")) {
            return PathBuf::from(a).join("apiferry-native");
        }
    }
    if cfg!(target_os = "macos") {
        return home().join("Library/Application Support/apiferry-native");
    }
    match std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        Some(x) => PathBuf::from(x).join("apiferry-native"),
        None => home().join(".local/share/apiferry-native"),
    }
}

pub fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read_to_string(config_dir().join(name))
        .ok()
        .and_then(|t| apiferry_core::de::from_json(&t).ok())
        .unwrap_or_default()
}

/// Write a file whole (a temporary file renamed over it), readable only by this user.
pub fn save<T: Serialize + ?Sized>(name: &str, value: &T) {
    let dir = config_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let Ok(text) = serde_json::to_string(value) else { return };
    let path = dir.join(name);
    let tmp = dir.join(format!(".{name}.tmp"));
    if std::fs::write(&tmp, text).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// A file name part made of safe characters only.
pub fn safe(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect()
}

/// The id of the built-in "This computer" connection.
pub const LOCAL: &str = "local";

/// A team server this app knows, with its sign-in.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Servers {
    /// "local", a server id, or "" (nothing chosen yet: the sign-in screen).
    pub active: String,
    pub list: Vec<Server>,
}

impl Servers {
    pub fn load() -> Servers {
        load("servers.json")
    }
    pub fn save(&self) {
        save("servers.json", self);
    }
    pub fn get(&self, id: &str) -> Option<&Server> {
        self.list.iter().find(|s| s.id == id)
    }
}

/// App preferences, kept on this device.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeKind,
    /// Response beside the request (Postman's two-pane view).
    pub two_pane: bool,
    pub sidebar_w: f32,
    pub sidebar_hidden: bool,
    /// Share of the work area the request editor takes (0..1).
    pub split: f32,
    /// Accept any TLS certificate (Settings > SSL certificate verification off).
    pub insecure: bool,
    pub timeout_ms: u64,
    pub follow_redirects: bool,
    /// Last open workspace per connection.
    pub workspace: HashMap<String, String>,
    /// Recently opened workspaces per connection, newest first (the switcher's "Recent").
    pub recent_workspaces: HashMap<String, Vec<String>>,
    /// Selected environment per workspace.
    pub env: HashMap<String, String>,
    /// Proxy, certificates, extra headers, response size, cookies for scripts, code snippets.
    pub prefs: crate::prefs::Prefs,
    /// Settings → Data → Back up to Git (off by default).
    pub git_backup: crate::gitbackup::GitBackup,
    /// Host a team on this PC: port, start with the app (host.rs).
    pub host: crate::host::HostCfg,
    /// Settings → Notifications: sound, unread count, taskbar flash.
    pub notify: crate::notify::NotifyCfg,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeKind::Dark,
            two_pane: false,
            sidebar_w: 290.0,
            sidebar_hidden: false,
            split: 0.5,
            insecure: false,
            timeout_ms: 60_000,
            follow_redirects: true,
            workspace: HashMap::new(),
            recent_workspaces: HashMap::new(),
            env: HashMap::new(),
            prefs: Default::default(),
            git_backup: Default::default(),
            host: Default::default(),
            notify: Default::default(),
        }
    }
}

impl Settings {
    pub fn load() -> Settings {
        load("settings.json")
    }
    pub fn save(&self) {
        save("settings.json", self);
    }
}

/// Current values of environment variables (this device only, never sent to the team),
/// and globals per workspace.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalVars {
    pub current: HashMap<String, BTreeMap<String, String>>,
    pub globals: HashMap<String, Vec<apiferry_core::KV>>,
}

impl LocalVars {
    pub fn load() -> LocalVars {
        load("variables.json")
    }
    pub fn save(&self) {
        save("variables.json", self);
    }
}
