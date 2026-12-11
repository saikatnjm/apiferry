//! "This computer": the built-in server (the same one crates/desktop starts), running inside this
//! process on 127.0.0.1 with a port the system picks. Data stays in this user's data folder.
//!
//! Files opened from the command line go into a scratch copy of it in a temporary folder, so
//! trying a file (or benchmarking) never adds collections to the real workspace.
use crate::net::Net;
use crate::state::State;
use std::path::PathBuf;

/// Start the built-in server in `dir`; `done` gets its address and a session token.
pub fn start(net: &Net, dir: PathBuf, done: impl FnOnce(&mut State, Result<(String, String), String>) + Send + 'static) {
    net.run(apiferry_server::start_local(dir), done);
}

pub fn home_dir() -> PathBuf {
    crate::persist::data_dir().join("local")
}

/// A fresh folder for a scratch session, removed again when the app closes.
pub fn scratch_dir() -> PathBuf {
    std::env::temp_dir().join(format!("apiferry-native-scratch-{}", std::process::id()))
}

/// Remove scratch folders left by earlier runs that were killed (their process is gone).
pub fn remove_stale_scratch() {
    let Ok(dir) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for e in dir.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_prefix("apiferry-native-scratch-") else {
            continue;
        };
        let gone = cfg!(target_os = "linux") && !std::path::Path::new(&format!("/proc/{pid}")).exists();
        if gone {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// Remove this run's scratch folder.
pub fn remove_scratch() {
    let d = scratch_dir();
    if d.exists() {
        let _ = std::fs::remove_dir_all(d);
    }
}
