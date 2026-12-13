//! New chat messages, like a chat app: a short sound, the unread count in the window title
//! ("(3) Apiferry", what the taskbar shows) and on the dock icon, and the taskbar flashes while
//! the window is in the background. Settings → Notifications turns each one on or off.
//!
//! The sound is played as the message arrives, on the network thread: a minimized or hidden
//! window draws no frames, so waiting for the next frame would hold every sound until the
//! window comes back.
//!
//! Light by design: no new crates. The sound is the system's own message sound (Windows:
//! MessageBeep; macOS: afplay; Linux: canberra or paplay), and the dock count is one signal on
//! the session bus, sent over a connection the app keeps open (the dock forgets the count of a
//! sender that leaves the bus).

use crate::state::State;
use apiferry_core::Event;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Settings → Notifications.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NotifyCfg {
    /// A short sound for a new message.
    pub sound: bool,
    /// The sound (and flash) only for direct messages and @mentions, not every channel message.
    pub only_direct: bool,
    /// The unread count on the dock icon and in the window title.
    pub badge: bool,
    /// Flash the taskbar button when the window is in the background.
    pub flash: bool,
}

impl NotifyCfg {
    const ON: NotifyCfg = NotifyCfg {
        sound: true,
        only_direct: false,
        badge: true,
        flash: true,
    };
}

impl Default for NotifyCfg {
    fn default() -> Self {
        NotifyCfg::ON
    }
}

/// What the network thread needs to decide on its own (the UI keeps it current).
struct Shared {
    me: String,
    /// The chat on screen: its channel id, when Chat is open.
    open_channel: String,
    focused: bool,
    cfg: NotifyCfg,
    last_sound: Option<Instant>,
    /// The unread total the UI last counted, plus messages that came while it drew no frames.
    counted: i64,
    extra: i64,
    /// The count on the icon now (None: nothing sent yet).
    badged: Option<i64>,
    flash: bool,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    me: String::new(),
    open_channel: String::new(),
    focused: true,
    cfg: NotifyCfg::ON,
    last_sound: None,
    counted: 0,
    extra: 0,
    badged: None,
    flash: false,
});

fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// A live event, on the network thread: a new message from someone else sounds right away.
pub fn arrived(ev: &Event) {
    let Event::Chat {
        to,
        channel_id,
        message: Some(m),
        ..
    } = ev
    else {
        return;
    };
    let mut s = shared();
    if m.edited_at != 0 || s.me.is_empty() || m.user_id == s.me {
        return;
    }
    // the chat you are looking at needs nothing
    if s.focused && s.open_channel == *channel_id {
        return;
    }
    if !s.focused && s.cfg.badge {
        s.extra += 1;
        let n = s.counted + s.extra;
        set_badge(&mut s, n);
    }
    if s.cfg.only_direct && to.is_empty() && !m.mentions.contains(&s.me) {
        return;
    }
    if s.cfg.sound {
        let now = Instant::now();
        if s.last_sound.is_none_or(|t| now - t > Duration::from_secs(2)) {
            s.last_sound = Some(now);
            play();
        }
    }
    s.flash = s.cfg.flash && !s.focused;
}

/// Every frame: tell the network thread what's on screen, and show the unread count.
pub fn tick(ctx: &egui::Context, st: &State) {
    let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
    let open = st
        .chat
        .view
        .as_ref()
        .filter(|_| st.chat.open)
        .and_then(|v| v.current.as_deref())
        .unwrap_or("");
    let total = if st.settings.notify.badge { total(st) } else { 0 };
    let mut s = shared();
    s.focused = focused;
    if s.open_channel != open {
        s.open_channel = open.to_string();
    }
    if s.me.is_empty() || s.me != st.me.as_ref().map_or("", |m| m.user.id.as_str()) {
        s.me = crate::team::my_id(st);
    }
    if s.cfg != st.settings.notify {
        s.cfg = st.settings.notify.clone();
    }
    if std::mem::take(&mut s.flash) && !focused {
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
    }
    s.counted = total;
    s.extra = 0;
    if s.badged != Some(total) {
        set_badge(&mut s, total);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title(total)));
    }
}

fn set_badge(s: &mut Shared, n: i64) {
    s.badged = Some(n);
    badge(n);
}

/// Unread messages in all workspaces of this connection.
fn total(st: &State) -> i64 {
    st.chat.unread.values().map(|n| n[0].max(0)).sum()
}

fn title(n: i64) -> String {
    match n {
        0 => "Apiferry".into(),
        1..=99 => format!("({n}) Apiferry"),
        _ => "(99+) Apiferry".into(),
    }
}

/// The message sound (Settings → Notifications → Play a test sound, and new messages).
#[cfg(windows)]
pub fn play() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBeep(kind: u32) -> i32;
    }
    // MB_ICONASTERISK: the "Notification" sound of the Windows sound scheme
    unsafe { MessageBeep(0x40) };
}

/// Run a helper without waiting for it (a thread reaps it, so no zombie is left behind).
#[cfg(not(windows))]
fn run(cmd: &str, args: &[&str]) -> bool {
    use std::process::{Command, Stdio};
    match Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut c) => {
            std::thread::spawn(move || c.wait());
            true
        }
        Err(_) => false,
    }
}

#[cfg(target_os = "macos")]
pub fn play() {
    run("afplay", &["/System/Library/Sounds/Glass.aiff"]);
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn play() {
    // the theme's message sound; paplay with the freedesktop file where canberra isn't there
    if !run("canberra-gtk-play", &["-i", "message-new-instant"]) {
        run("paplay", &["/usr/share/sounds/freedesktop/stereo/message-new-instant.oga"]);
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn badge(_n: i64) {}

/// The count on the dock icon: the launcher-entry signal that the Ubuntu, Dash to Dock, Plank
/// and KDE docks read. Other systems show the count in the window title only.
#[cfg(all(unix, not(target_os = "macos")))]
fn badge(n: i64) {
    static BUS: Mutex<Option<bus::Bus>> = Mutex::new(None);
    let mut bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
    // one retry: the session bus may have restarted since
    for _ in 0..2 {
        if bus.is_none() {
            *bus = bus::Bus::connect();
        }
        let Some(b) = bus.as_mut() else { return };
        if b.badge(n).is_ok() {
            return;
        }
        *bus = None;
    }
}

/// Just enough of the D-Bus wire protocol to send one signal: connect, say Hello, emit.
#[cfg(all(unix, not(target_os = "macos")))]
mod bus {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;

    pub struct Bus {
        sock: UnixStream,
        serial: u32,
    }

    impl Bus {
        pub fn connect() -> Option<Bus> {
            let mut sock = open()?;
            sock.set_read_timeout(Some(std::time::Duration::from_secs(2))).ok()?;
            let uid = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata("/proc/self").ok()?);
            let hex: String = uid.to_string().bytes().map(|b| format!("{b:02x}")).collect();
            sock.write_all(format!("\0AUTH EXTERNAL {hex}\r\n").as_bytes()).ok()?;
            let mut reply = Vec::new();
            let mut byte = [0u8];
            while !reply.ends_with(b"\r\n") && reply.len() < 512 {
                sock.read_exact(&mut byte).ok()?;
                reply.push(byte[0]);
            }
            if !reply.starts_with(b"OK ") {
                return None;
            }
            sock.write_all(b"BEGIN\r\n").ok()?;
            let mut bus = Bus { sock, serial: 0 };
            let dbus = "org.freedesktop.DBus";
            let hello = bus.message(
                1,
                &[(1, "o", "/org/freedesktop/DBus"), (2, "s", dbus), (3, "s", "Hello"), (6, "s", dbus)],
                "",
                &[],
            );
            bus.sock.write_all(&hello).ok()?;
            Some(bus)
        }

        pub fn badge(&mut self, n: i64) -> std::io::Result<()> {
            let mut body = W::default();
            body.str("application://apiferry.desktop");
            body.array(8, |b| {
                b.pad(8);
                b.str("count");
                b.sig("x");
                b.i64(n);
                b.pad(8);
                b.str("count-visible");
                b.sig("b");
                b.u32(u32::from(n > 0));
            });
            let fields = [
                (1, "o", "/com/canonical/unity/launcherentry/apiferry"),
                (2, "s", "com.canonical.Unity.LauncherEntry"),
                (3, "s", "Update"),
            ];
            let msg = self.message(4, &fields, "sa{sv}", &body.0);
            self.sock.write_all(&msg)
        }

        /// A message: kind 1 is a method call, 4 a signal; fields are (code, type, value).
        fn message(&mut self, kind: u8, fields: &[(u8, &str, &str)], sig: &str, body: &[u8]) -> Vec<u8> {
            self.serial += 1;
            let mut w = W::default();
            w.0.extend([b'l', kind, 0, 1]);
            w.u32(body.len() as u32);
            w.u32(self.serial);
            w.array(8, |w| {
                for (code, ty, value) in fields {
                    w.pad(8);
                    w.0.push(*code);
                    w.sig(ty);
                    w.str(value);
                }
                if !sig.is_empty() {
                    w.pad(8);
                    w.0.push(8);
                    w.sig("g");
                    w.sig(sig);
                }
            });
            w.pad(8);
            w.0.extend_from_slice(body);
            w.0
        }
    }

    /// The session bus socket: DBUS_SESSION_BUS_ADDRESS (a path or an abstract name), else the
    /// usual $XDG_RUNTIME_DIR/bus.
    fn open() -> Option<UnixStream> {
        let addr = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
        for part in addr.split(';') {
            let Some(rest) = part.strip_prefix("unix:") else { continue };
            for kv in rest.split(',') {
                if let Some(p) = kv.strip_prefix("path=") {
                    if let Ok(s) = UnixStream::connect(unescape(p)) {
                        return Some(s);
                    }
                }
                #[cfg(target_os = "linux")]
                if let Some(name) = kv.strip_prefix("abstract=") {
                    use std::os::linux::net::SocketAddrExt;
                    let a = std::os::unix::net::SocketAddr::from_abstract_name(unescape(name).as_bytes()).ok()?;
                    if let Ok(s) = UnixStream::connect_addr(&a) {
                        return Some(s);
                    }
                }
            }
        }
        let dir = std::env::var_os("XDG_RUNTIME_DIR")?;
        UnixStream::connect(std::path::Path::new(&dir).join("bus")).ok()
    }

    /// Bus addresses escape bytes as %XX.
    fn unescape(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }

    /// The D-Bus encoding: little-endian, each value aligned to its size from the message start.
    #[derive(Default)]
    pub(super) struct W(pub(super) Vec<u8>);

    impl W {
        fn pad(&mut self, to: usize) {
            while !self.0.len().is_multiple_of(to) {
                self.0.push(0);
            }
        }
        fn u32(&mut self, v: u32) {
            self.pad(4);
            self.0.extend(v.to_le_bytes());
        }
        fn i64(&mut self, v: i64) {
            self.pad(8);
            self.0.extend(v.to_le_bytes());
        }
        /// A string (or object path): length, bytes, a nul.
        fn str(&mut self, s: &str) {
            self.u32(s.len() as u32);
            self.0.extend(s.as_bytes());
            self.0.push(0);
        }
        /// A signature: one-byte length, bytes, a nul.
        fn sig(&mut self, s: &str) {
            self.0.push(s.len() as u8);
            self.0.extend(s.as_bytes());
            self.0.push(0);
        }
        /// An array: its byte length (after the padding to its first element), then the elements.
        fn array(&mut self, align: usize, add: impl FnOnce(&mut W)) {
            self.u32(0);
            let at = self.0.len() - 4;
            self.pad(align);
            let start = self.0.len();
            add(self);
            let n = (self.0.len() - start) as u32;
            self.0[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn a_signal_is_laid_out_like_the_spec_says() {
            let mut w = super::W::default();
            w.str("ab");
            w.array(8, |w| {
                w.pad(8);
                w.str("count");
                w.sig("x");
                w.i64(3);
            });
            let want: &[u8] = &[
                2, 0, 0, 0, b'a', b'b', 0, 0, // "ab" then padding to 4
                24, 0, 0, 0, // array length (after padding to 8 at offset 12 → 16)
                0, 0, 0, 0, // padding to 8
                5, 0, 0, 0, b'c', b'o', b'u', b'n', b't', 0, // key
                1, b'x', 0, // variant signature
                0, 0, 0, // padding to 8 (offset 32)
                3, 0, 0, 0, 0, 0, 0, 0, // the int64
            ];
            assert_eq!(w.0, want);
        }

        #[test]
        fn bus_addresses_unescape() {
            assert_eq!(super::unescape("/run/user/1000/bus"), "/run/user/1000/bus");
            assert_eq!(super::unescape("/tmp/a%20b"), "/tmp/a b");
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_title_carries_the_count() {
        assert_eq!(super::title(0), "Apiferry");
        assert_eq!(super::title(3), "(3) Apiferry");
        assert_eq!(super::title(250), "(99+) Apiferry");
    }
}
