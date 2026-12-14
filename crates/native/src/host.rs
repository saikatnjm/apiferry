//! "Host a team on this PC": run the built-in server for the whole office network, for teams
//! with no server machine. It is the same server as `apiferry-server`, with its own data folder
//! (apart from "This computer"), and it runs only while this app is open. Off until started.
use crate::persist::{self, Server};
use crate::state::State;
use serde::{Deserialize, Serialize};

/// Hosting choices (kept in settings).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HostCfg {
    pub port: u16,
    /// Start hosting when Apiferry opens.
    pub auto: bool,
}

impl Default for HostCfg {
    fn default() -> Self {
        HostCfg { port: 8080, auto: false }
    }
}

/// The team server's data: a folder of its own.
pub fn dir() -> std::path::PathBuf {
    persist::data_dir().join("team-host")
}

/// The name it has in the server list.
pub const NAME: &str = "Team on this PC";

/// Start hosting (if it isn't already) and open it: the first time, the sign-in screen offers
/// "Create the admin account". `then_boot`: started with the app, so carry on opening whatever
/// was open last instead.
pub fn start(st: &mut State, then_boot: bool) {
    if st.hosting.is_some() {
        if !then_boot {
            open(st);
        }
        return;
    }
    let port = st.settings.host.port;
    st.screen = crate::state::Screen::Starting("Starting the team server".into());
    st.net.run(apiferry_server::start_hosted(dir(), port), move |st, res| match res {
        Ok(h) => {
            if h.port != port {
                st.toast(format!(
                    "Port {port} was taken, so your team server uses {} (kept for next time).",
                    h.port
                ));
                st.settings.host.port = h.port;
                st.settings.save();
            }
            st.hosting = Some(h);
            follow_port(st);
            if then_boot {
                st.boot_connect();
            } else {
                open(st);
            }
        }
        Err(e) => {
            st.error(format!("Couldn't host a team on this PC: {e}"));
            if then_boot {
                st.boot_connect();
            } else {
                st.add_server();
            }
        }
    });
}

/// Connect this app to the hosted server (added to the server list once).
fn open(st: &mut State) {
    let Some(url) = st.hosting.as_ref().map(|h| h.local.clone()) else {
        return;
    };
    // the same entry even when the port changed (its sign-in stays valid: same data)
    let id = match st.servers.list.iter_mut().find(|s| s.url == url || s.name == NAME) {
        Some(s) => {
            let moved = s.url != url;
            s.url = url;
            let id = s.id.clone();
            if moved {
                st.servers.save();
            }
            id
        }
        None => {
            let id = format!("s{}", crate::state::now_ms());
            st.servers.list.push(Server {
                id: id.clone(),
                name: NAME.into(),
                url,
                token: None,
                lan: None,
            });
            st.servers.save();
            id
        }
    };
    st.open_server(&id);
}

/// Point a saved "Team on this PC" entry at the port in use now (it may have moved).
fn follow_port(st: &mut State) {
    let Some(url) = st.hosting.as_ref().map(|h| h.local.clone()) else {
        return;
    };
    if let Some(e) = st.servers.list.iter_mut().find(|s| s.name == NAME && s.url != url) {
        e.url = url;
        st.servers.save();
    }
}

/// Stop hosting. Teammates lose the connection; the data stays for next time.
pub fn stop(st: &mut State) {
    let Some(mut h) = st.hosting.take() else { return };
    h.stop();
    let local = h.local.clone();
    let here = matches!(&st.conn, crate::state::Conn::Server(id) if st.servers.get(id).is_some_and(|s| s.url == local));
    if here {
        st.add_server();
    }
    st.toast("Stopped hosting. Your team's data stays on this PC for next time.");
}

/// The address teammates use, when hosting.
pub fn team_address(st: &State) -> Option<String> {
    let h = st.hosting.as_ref()?;
    Some(h.team.clone().unwrap_or_else(|| h.local.clone()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn its_data_is_apart_from_this_computer() {
        assert_ne!(super::dir(), crate::local::home_dir());
        assert_eq!(super::HostCfg::default().port, 8080);
        assert!(!super::HostCfg::default().auto, "off by default");
    }
}
