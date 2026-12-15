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
    /// Which sound plays.
    pub tone: Tone,
    /// How loud it is, 0 to 100.
    pub volume: u8,
}

/// The sounds to choose from (Settings → Notifications), all made in code: no sound files.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    /// Two bright notes going up.
    Chime,
    /// One bell note.
    Ding,
    /// A quick bubble.
    Pop,
    /// Three notes going up (the default).
    #[default]
    Triple,
    /// Two soft knocks.
    Knock,
}

impl Tone {
    pub const ALL: [Tone; 5] = [Tone::Triple, Tone::Chime, Tone::Ding, Tone::Pop, Tone::Knock];

    pub fn name(self) -> &'static str {
        match self {
            Tone::Chime => "Chime",
            Tone::Ding => "Ding",
            Tone::Pop => "Pop",
            Tone::Triple => "Triple",
            Tone::Knock => "Knock",
        }
    }

    /// Length in seconds, and the sample at time `t`.
    fn shape(self) -> (f32, fn(f32) -> f32) {
        match self {
            Tone::Chime => (0.42, |t| note(880.0, 0.0, 9.0, t) * 0.8 + note(1318.5, 0.11, 9.0, t)),
            // a bell: the strike plus its off-key overtone
            Tone::Ding => (0.7, |t| note(1568.0, 0.0, 5.5, t) * 0.85 + note(1568.0 * 2.76, 0.0, 9.0, t) * 0.25),
            // a short whistle sliding down
            Tone::Pop => (0.12, |t| {
                let f = 900.0 - 4500.0 * t;
                (std::f32::consts::TAU * f * t).sin() * (t / 0.003).min(1.0) * (-t * 30.0).exp()
            }),
            Tone::Triple => (0.5, |t| {
                note(1046.5, 0.0, 14.0, t) * 0.8 + note(1318.5, 0.08, 14.0, t) * 0.8 + note(1568.0, 0.16, 9.0, t)
            }),
            Tone::Knock => (0.3, |t| note(196.0, 0.0, 28.0, t) + note(196.0, 0.13, 28.0, t)),
        }
    }
}

/// One note from `start`: a quick attack, then a decay at `fade` per second.
fn note(freq: f32, start: f32, fade: f32, t: f32) -> f32 {
    let t = t - start;
    if t < 0.0 {
        return 0.0;
    }
    let w = std::f32::consts::TAU * freq * t;
    (t / 0.004).min(1.0) * (-t * fade).exp() * (w.sin() * 0.8 + (2.0 * w).sin() * 0.2)
}

impl NotifyCfg {
    const ON: NotifyCfg = NotifyCfg {
        sound: true,
        only_direct: false,
        badge: true,
        flash: true,
        tone: Tone::Triple,
        volume: 80,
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
    /// The count in the window title now.
    titled: i64,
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
    titled: 0,
    flash: false,
});

/// Puts the newest count on the icon. The network thread and the UI both set it; one at a time,
/// and always the latest value, so a slow older call can never leave a stale count behind.
fn apply() {
    static ONE: Mutex<()> = Mutex::new(());
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let n = shared().badged;
    if let Some(n) = n {
        badge(n);
    }
}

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
    // decided under the lock; the badge and sound run after it, so the screen never waits on them
    let (changed, sound) = {
        let mut s = shared();
        if m.edited_at != 0 || s.me.is_empty() || m.user_id == s.me {
            return;
        }
        // the chat you are looking at needs nothing
        if s.focused && s.open_channel == *channel_id {
            return;
        }
        let mut changed = false;
        if !s.focused && s.cfg.badge {
            s.extra += 1;
            let n = s.counted + s.extra;
            s.badged = Some(n);
            changed = true;
        }
        let mut sound = None;
        if !(s.cfg.only_direct && to.is_empty() && !m.mentions.contains(&s.me)) {
            if s.cfg.sound && step(s.cfg.volume) > 0 {
                let now = Instant::now();
                if s.last_sound.is_none_or(|t| now - t > Duration::from_secs(2)) {
                    s.last_sound = Some(now);
                    sound = Some((s.cfg.tone, s.cfg.volume));
                }
            }
            s.flash = s.cfg.flash && !s.focused;
        }
        (changed, sound)
    };
    if changed {
        apply();
    }
    if let Some((tone, volume)) = sound {
        play(tone, volume);
    }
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
    let regained = focused && !s.focused;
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
    let retitle = s.titled != total;
    s.titled = total;
    let recount = s.badged != Some(total) || regained;
    s.badged = Some(total);
    drop(s);
    if recount {
        apply();
    }
    if retitle {
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title(total)));
    }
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

/// A sound as a WAV (22 kHz, 16-bit, 5 to 30 KB), made here so no sound file ships with the app
/// and it sounds the same on every system (the systems' own "message" sounds were too quiet).
pub fn sound(tone: Tone, volume: u8) -> Vec<u8> {
    const RATE: u32 = 22_050;
    let gain = f32::from(volume.min(100)) / 100.0 * 0.9;
    let (len, shape) = tone.shape();
    let samples = (RATE as f32 * len) as u32;
    let data = samples * 2;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for i in 0..samples {
        let t = i as f32 / RATE as f32;
        // fade the last 20 ms so it never ends with a click
        let tail = ((len - t) / 0.02).min(1.0);
        let v = (shape(t) * tail * gain).clamp(-1.0, 1.0);
        out.extend_from_slice(&((v * f32::from(i16::MAX)) as i16).to_le_bytes());
    }
    out
}

/// The sound at this volume, rounded to steps of 10 (each made once and kept, so a slider drag
/// can't pile them up: at most 55 small buffers).
fn sound_for(tone: Tone, volume: u8) -> &'static [u8] {
    static MADE: Mutex<Vec<(Tone, u8, &'static [u8])>> = Mutex::new(Vec::new());
    let v = step(volume);
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((.., w)) = made.iter().find(|(t, k, _)| *t == tone && *k == v) {
        return w;
    }
    let w: &'static [u8] = Box::leak(sound(tone, v).into_boxed_slice());
    made.push((tone, v, w));
    w
}

fn step(volume: u8) -> u8 {
    (volume.min(100) + 5) / 10 * 10
}

/// Play the chosen sound (new messages, and trying one in Settings → Notifications).
#[cfg(windows)]
pub fn play(tone: Tone, volume: u8) {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn PlaySoundW(sound: *const u8, module: isize, flags: u32) -> i32;
    }
    let wav = sound_for(tone, volume);
    // SND_MEMORY | SND_ASYNC | SND_NODEFAULT: from memory (kept for the app's life), not waiting
    unsafe { PlaySoundW(wav.as_ptr(), 0, 0x4 | 0x1 | 0x2) };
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

/// The sound as a file for the system's player (written once per sound and volume step).
#[cfg(not(windows))]
fn sound_file(tone: Tone, volume: u8) -> Option<String> {
    let wav = sound_for(tone, volume);
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let path = dir.join(format!(
        "apiferry-{}-{}-{}.wav",
        tone.name().to_lowercase(),
        step(volume),
        wav.len()
    ));
    // a whole file or none: written beside it, then renamed into place
    if std::fs::metadata(&path).map_or(true, |m| m.len() != wav.len() as u64) {
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&tmp, wav).ok()?;
        std::fs::rename(&tmp, &path).ok()?;
    }
    path.to_str().map(str::to_string)
}

#[cfg(target_os = "macos")]
pub fn play(tone: Tone, volume: u8) {
    if let Some(f) = sound_file(tone, volume) {
        run("afplay", &[&f]);
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn play(tone: Tone, volume: u8) {
    let Some(f) = sound_file(tone, volume) else { return };
    // PulseAudio / PipeWire, then plain ALSA
    let _ = run("paplay", &[&f]) || run("pw-play", &[&f]) || run("aplay", &["-q", &f]);
}

#[cfg(target_os = "macos")]
fn badge(_n: i64) {}

/// The count on the taskbar button: a small red badge with the number, laid over the app's
/// icon (ITaskbarList3::SetOverlayIcon, as chat apps do). The window title shows it too.
#[cfg(windows)]
fn badge(n: i64) {
    use std::ffi::c_void;
    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *const c_void, coinit: u32) -> i32;
        fn CoCreateInstance(clsid: *const Guid, outer: *mut c_void, ctx: u32, iid: *const Guid, out: *mut *mut c_void) -> i32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateIcon(inst: isize, w: i32, h: i32, planes: u8, bits: u8, and: *const u8, xor: *const u8) -> isize;
        fn DestroyIcon(icon: isize) -> i32;
    }
    let hwnd = HWND.load(std::sync::atomic::Ordering::Relaxed);
    if hwnd == 0 {
        return;
    }
    const CLSID_TASKBAR_LIST: Guid = Guid(0x56FDF344, 0xFD6D, 0x11d0, [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90]);
    const IID_ITASKBAR_LIST3: Guid = Guid(0xEA1AFB91, 0x9E28, 0x4B86, [0x90, 0xE9, 0x9E, 0x9F, 0x8A, 0x5E, 0xEF, 0xAF]);
    unsafe {
        // any thread: the taskbar object lives in this process and talks to the shell itself
        CoInitializeEx(std::ptr::null(), 0x2); // COINIT_APARTMENTTHREADED (already set is fine)
        let mut obj: *mut c_void = std::ptr::null_mut();
        if CoCreateInstance(&CLSID_TASKBAR_LIST, std::ptr::null_mut(), 1, &IID_ITASKBAR_LIST3, &mut obj) < 0 || obj.is_null() {
            return;
        }
        // the interface's functions, by their place in its table (IUnknown 0-2, HrInit 3, SetOverlayIcon 18)
        let vtbl = *(obj as *const *const usize);
        let release: extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        let init: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(*vtbl.add(3));
        let overlay: extern "system" fn(*mut c_void, isize, isize, *const u16) -> i32 = std::mem::transmute(*vtbl.add(18));
        if init(obj) >= 0 {
            if n > 0 {
                let and = [0u8; 16 * 16 / 8];
                let icon = CreateIcon(0, 16, 16, 1, 32, and.as_ptr(), badge_pixels(n).as_ptr());
                let text: Vec<u16> = format!("{n} unread").encode_utf16().chain([0]).collect();
                overlay(obj, hwnd, icon, text.as_ptr());
                if icon != 0 {
                    DestroyIcon(icon);
                }
            } else {
                overlay(obj, hwnd, 0, std::ptr::null());
            }
        }
        release(obj);
    }
}

/// The window the taskbar badge belongs to (set on the first frame).
#[cfg(windows)]
static HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Remember the app window, for the taskbar badge (Windows).
#[cfg(windows)]
pub fn attach(frame: &eframe::Frame) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if HWND.load(std::sync::atomic::Ordering::Relaxed) != 0 {
        return;
    }
    if let Ok(h) = frame.window_handle() {
        if let RawWindowHandle::Win32(w) = h.as_raw() {
            HWND.store(w.hwnd.get(), std::sync::atomic::Ordering::Relaxed);
            // the count may already be waiting: show it now that there is a window
            apply();
        }
    }
}

/// The 16×16 badge (BGRA rows, top first): a red disc with the count in white ("9+" above 9).
#[cfg(any(windows, test))]
fn badge_pixels(n: i64) -> Vec<u8> {
    // 3×5 digits, drawn twice as big
    const FONT: [[u8; 5]; 11] = [
        [7, 5, 5, 5, 7],
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
        [7, 1, 2, 2, 2],
        [7, 5, 7, 5, 7],
        [7, 5, 7, 1, 7],
        [0, 2, 7, 2, 0], // +
    ];
    let glyphs: Vec<usize> = if n > 9 { vec![9, 10] } else { vec![n.clamp(0, 9) as usize] };
    let width = glyphs.len() * 7 - 1;
    let (x0, y0) = ((16 - width) / 2, 3);
    let mut px = vec![0u8; 16 * 16 * 4];
    for y in 0..16 {
        for x in 0..16 {
            let (dx, dy) = (x as f32 - 7.5, y as f32 - 7.5);
            let a = (8.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            let mut c = [0x4D, 0x48, 0xE5]; // #E5484D as B, G, R
            if (y0..y0 + 10).contains(&y) && (x0..x0 + width).contains(&x) {
                let (gx, gy) = ((x - x0) / 7, (y - y0) / 2);
                let col = (x - x0) % 7;
                if col < 6 && FONT[glyphs[gx]][gy] & (4 >> (col / 2)) != 0 {
                    c = [0xFF, 0xFF, 0xFF];
                }
            }
            let i = (y * 16 + x) * 4;
            px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], (a * 255.0) as u8]);
        }
    }
    px
}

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
    fn every_sound_is_a_wav_and_follows_the_volume() {
        let peak = |w: &[u8]| {
            w[44..]
                .chunks(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
                .max()
                .unwrap()
        };
        for tone in super::Tone::ALL {
            let loud = super::sound(tone, 100);
            assert_eq!(&loud[..4], b"RIFF");
            assert_eq!(&loud[8..16], b"WAVEfmt ");
            assert_eq!(loud.len() - 44, u32::from_le_bytes(loud[40..44].try_into().unwrap()) as usize);
            assert!(peak(&loud) > 12_000, "{tone:?} is loud enough to notice");
            assert!(peak(&super::sound(tone, 30)) < peak(&loud));
            assert_eq!(peak(&super::sound(tone, 0)), 0);
            assert!(loud.len() < 40_000, "{tone:?} stays small");
        }
    }

    #[test]
    fn the_badge_has_a_number_on_a_disc() {
        let px = super::badge_pixels(3);
        assert_eq!(px.len(), 16 * 16 * 4);
        let white = px.chunks(4).filter(|p| p[..3] == [0xFF, 0xFF, 0xFF] && p[3] > 0).count();
        assert!(white > 10, "the digit is drawn");
        assert_eq!(px[3], 0, "corners stay clear");
        assert!(super::badge_pixels(42).chunks(4).filter(|p| p[0] == 0xFF).count() > white);
    }

    #[test]
    fn the_title_carries_the_count() {
        assert_eq!(super::title(0), "Apiferry");
        assert_eq!(super::title(3), "(3) Apiferry");
        assert_eq!(super::title(250), "(99+) Apiferry");
    }
}
