//! Everything that goes over the network, off the UI thread. One tokio runtime (2 worker threads,
//! built on first use). Results come back as closures in an inbox the app drains at the start of
//! each frame; each one wakes the window once. Nothing here repaints on a timer.
use crate::persist::Lan;
use crate::state::State;
use apiferry_core::Event;
use eframe::egui;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub type Job = Box<dyn FnOnce(&mut State) + Send>;

/// The server API this app speaks (`api` in /api/info).
pub const API_LEVEL: u64 = 2;

#[derive(Clone, Debug)]
pub struct ApiErr {
    pub status: u16,
    pub msg: String,
    pub body: Value,
}

impl ApiErr {
    fn local(msg: impl Into<String>) -> ApiErr {
        ApiErr {
            status: 0,
            msg: msg.into(),
            body: Value::Null,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
}

/// What the live connection (/api/ws) tells the app.
pub enum Live {
    Ready,
    Resync,
    AuthFailed,
    Closed,
    Event(Box<Event>),
}

#[derive(Clone, Default)]
pub struct Net {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Inner {
    rt: OnceLock<tokio::runtime::Runtime>,
    http: OnceLock<reqwest::Client>,
    inbox: Mutex<Vec<Job>>,
    ctx: OnceLock<egui::Context>,
    /// The server's address ("http://host:port") and the session token.
    conn: Mutex<(String, Option<String>)>,
    /// Bumped when the app moves to another server or signs out: late replies are dropped.
    epoch: AtomicU64,
    live: Mutex<Option<tokio::task::AbortHandle>>,
    route: Mutex<Route>,
}

/// Which address the calls go to: the one signed in with (`primary`), or the server's office
/// network address when it answers there with proof that it is the same server.
#[derive(Default)]
struct Route {
    primary: String,
    lan: Option<Lan>,
    on_lan: bool,
}

// The last handle can go away inside one of the runtime's own tasks (a task holds a clone of
// `Net`), and dropping a runtime there panics ("Cannot drop a runtime in a context where blocking
// is not allowed"), which crashed the app on quit. Shut it down without waiting instead.
impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

/// Sent with every call to the team server. Some proxies refuse requests without one
/// (Cloudflare's browser check answers 403).
const USER_AGENT: &str = concat!("Apiferry/", env!("CARGO_PKG_VERSION"));

/// The live-updates connection request, with the same User-Agent.
fn ws_request(url: &str) -> tokio_tungstenite::tungstenite::http::Request<()> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut req = url.into_client_request().unwrap_or_default();
    req.headers_mut().insert(
        "user-agent",
        tokio_tungstenite::tungstenite::http::HeaderValue::from_static(USER_AGENT),
    );
    req
}

impl Net {
    pub fn set_ctx(&self, ctx: &egui::Context) {
        let _ = self.inner.ctx.set(ctx.clone());
    }

    pub fn rt(&self) -> &tokio::runtime::Runtime {
        self.inner.rt.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .max_blocking_threads(4)
                .thread_name("apiferry-net")
                .enable_all()
                .build()
                .expect("tokio runtime")
        })
    }

    fn http(&self) -> &reqwest::Client {
        self.inner.http.get_or_init(|| {
            reqwest::Client::builder()
                .user_agent(USER_AGENT)
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(120))
                .build()
                .unwrap_or_default()
        })
    }

    /// The jobs that arrived since the last frame.
    pub fn drain(&self) -> Vec<Job> {
        std::mem::take(&mut *self.inner.inbox.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn push(&self, job: Job) {
        self.inner.inbox.lock().unwrap_or_else(|e| e.into_inner()).push(job);
        if let Some(c) = self.inner.ctx.get() {
            c.request_repaint();
        }
    }

    /// Queue work for the UI thread and wake the window once (for connections that stay open
    /// and report many times; see `proto::Sink`).
    pub fn post(&self, job: impl FnOnce(&mut State) + Send + 'static) {
        self.push(Box::new(job));
    }

    /// Point at a server (or nothing). Replies still on their way from the old one are dropped.
    pub fn set_server(&self, base: &str, token: Option<String>) {
        self.inner.epoch.fetch_add(1, Ordering::SeqCst);
        let base = base.trim_end_matches('/').to_string();
        *self.route() = Route {
            primary: base.clone(),
            ..Default::default()
        };
        *self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()) = (base, token);
        self.stop_live();
    }

    fn route(&self) -> std::sync::MutexGuard<'_, Route> {
        self.inner.route.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The server's office-network address (or none). The live connection starts again so it
    /// can move there; each (re)connect after that tries it first.
    pub fn set_lan(&self, lan: Option<Lan>) {
        let primary = {
            let mut r = self.route();
            if r.lan == lan {
                return;
            }
            r.lan = lan.filter(|l| !l.urls.is_empty() && !l.key.is_empty());
            r.on_lan = false;
            r.primary.clone()
        };
        self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).0 = primary;
        self.restart_live_soon();
    }

    fn has_lan(&self) -> bool {
        self.route().lan.is_some()
    }

    /// After a call moved to another address: the live connection follows (when there is one).
    fn restart_live_soon(&self) {
        if self.inner.live.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            self.start_live();
        }
    }

    /// Talking to the server over the office network right now.
    pub fn on_lan(&self) -> bool {
        self.route().on_lan
    }

    /// Choose the address: the office network when the server answers there in time with the
    /// right proof, else the one signed in with. True when it changed.
    async fn pick(&self) -> bool {
        let (primary, lan) = {
            let r = self.route();
            (r.primary.clone(), r.lan.clone())
        };
        // signed in with the LAN address: from outside, the public one
        let fallback = match &lan {
            Some(Lan { public: Some(p), urls, .. }) if urls.iter().any(|u| u.trim_end_matches('/') == primary) => {
                p.trim_end_matches('/').to_string()
            }
            _ => primary.clone(),
        };
        let mut to = fallback;
        if let Some(l) = &lan {
            for u in &l.urls {
                if self.lan_answers(u, l).await {
                    to = u.trim_end_matches('/').to_string();
                    break;
                }
            }
        }
        {
            let mut r = self.route();
            if r.primary != primary || r.lan != lan {
                return false; // another server or address since
            }
            r.on_lan = lan.as_ref().is_some_and(|l| l.urls.iter().any(|u| u.trim_end_matches('/') == to));
        }
        let mut c = self.inner.conn.lock().unwrap_or_else(|e| e.into_inner());
        if c.0 == to {
            return false;
        }
        c.0 = to;
        true
    }

    /// The server at `url` proves it holds this person's key (under a second, or it doesn't count).
    async fn lan_answers(&self, url: &str, l: &Lan) -> bool {
        if !l.user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return false;
        }
        let nonce = nonce();
        let url = format!("{}/api/lan/proof?user={}&nonce={nonce}", url.trim_end_matches('/'), l.user);
        let Ok(Ok(r)) = tokio::time::timeout(Duration::from_millis(900), self.http().get(&url).send()).await else {
            return false;
        };
        let Ok(Ok(text)) = tokio::time::timeout(Duration::from_millis(900), r.text()).await else {
            return false;
        };
        let proof = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("proof")?.as_str().map(str::to_string));
        proof.is_some_and(|p| p == apiferry_core::sign::lan_proof(&l.key, &nonce))
    }

    pub fn set_token(&self, token: Option<String>) {
        self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).1 = token;
    }

    /// The server's address ("http://host:port"), for links to it (share links, mock servers).
    pub fn base(&self) -> String {
        self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).0.clone()
    }

    /// Run any future on the runtime; `done` gets its output on the UI thread.
    pub fn run<R: Send + 'static>(&self, fut: impl Future<Output = R> + Send + 'static, done: impl FnOnce(&mut State, R) + Send + 'static) {
        let me = self.clone();
        self.rt().spawn(async move {
            let out = fut.await;
            me.push(Box::new(move |st| done(st, out)));
        });
    }

    /// A call to the server's API (`path` without the /api prefix). The reply is parsed off the
    /// UI thread. 401 (session ended) also tells the app.
    pub fn call<T: DeserializeOwned + Send + 'static>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        done: impl FnOnce(&mut State, Result<T, ApiErr>) + Send + 'static,
    ) {
        // only this small step is made once per reply type and call site; the request itself is
        // one shared copy (call_raw), which keeps ~300 call sites from each carrying their own
        self.call_raw(
            method,
            path,
            body,
            Box::new(move |res| {
                let res = res.and_then(|(status, text)| reply::<T>(status, &text));
                Box::new(move |st: &mut State| done(st, res))
            }),
        );
    }

    /// The request behind [`Net::call`]: `finish` gets the status and text (on the runtime, so
    /// the reply is parsed off the UI thread) and returns the job for the UI thread.
    fn call_raw(&self, method: Method, path: &str, body: Option<Value>, finish: Finish) {
        let (base, token) = self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let epoch = self.inner.epoch.load(Ordering::SeqCst);
        let url = format!("{base}/api{path}");
        let client = self.http().clone();
        let me = self.clone();
        let auth_path = path.starts_with("/auth/") || path == "/info";
        let path_owned = path.to_string();
        self.rt().spawn(async move {
            let mut res = request(client.clone(), method, url, token.clone(), body.clone()).await;
            // never reached (left the office, or the tunnel is down): choose the address again
            // and send it once more there; nothing was received, so nothing happens twice
            if matches!(res, Err((_, true))) && me.has_lan() && me.pick().await {
                let base = me.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).0.clone();
                res = request(client, method, format!("{base}/api{path_owned}"), token, body).await;
                me.restart_live_soon();
            }
            let res = res.map_err(|(e, _)| e);
            if me.inner.epoch.load(Ordering::SeqCst) != epoch {
                return; // another server (or signed out) since
            }
            let unauthorized = matches!(&res, Ok((401, _))) && !auth_path;
            let job = finish(res);
            me.push(Box::new(move |st| {
                job(st);
                if unauthorized {
                    st.on_unauthorized();
                }
            }));
        });
    }

    /// POST raw bytes (a chat file) to the API; the JSON reply is parsed like `call`.
    pub fn upload<T: DeserializeOwned + Send + 'static>(
        &self,
        path: &str,
        bytes: Vec<u8>,
        mime: String,
        done: impl FnOnce(&mut State, Result<T, ApiErr>) + Send + 'static,
    ) {
        let (base, token) = self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let url = format!("{base}/api{path}");
        let client = self.http().clone();
        self.run(
            async move {
                let mut b = client.post(&url).header("Content-Type", mime).body(bytes);
                if let Some(t) = token {
                    b = b.header("Authorization", format!("Bearer {t}"));
                }
                let r = b
                    .send()
                    .await
                    .map_err(|e| ApiErr::local(format!("Can't reach the server ({})", short_err(&e))))?;
                let status = r.status().as_u16();
                let text = r
                    .text()
                    .await
                    .map_err(|e| ApiErr::local(format!("The upload broke ({})", short_err(&e))))?;
                reply::<T>(status, &text)
            },
            done,
        );
    }

    /// GET raw bytes (a chat file) from the API.
    pub fn download(&self, path: &str, done: impl FnOnce(&mut State, Result<Vec<u8>, ApiErr>) + Send + 'static) {
        let (base, token) = self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let url = format!("{base}/api{path}");
        let client = self.http().clone();
        self.run(
            async move {
                let mut b = client.get(&url);
                if let Some(t) = token {
                    b = b.header("Authorization", format!("Bearer {t}"));
                }
                let r = b
                    .send()
                    .await
                    .map_err(|e| ApiErr::local(format!("Can't reach the server ({})", short_err(&e))))?;
                let status = r.status().as_u16();
                let bytes = r
                    .bytes()
                    .await
                    .map_err(|e| ApiErr::local(format!("The download broke ({})", short_err(&e))))?;
                if (200..300).contains(&status) {
                    Ok(bytes.to_vec())
                } else {
                    reply::<Value>(status, &String::from_utf8_lossy(&bytes)).map(|_| vec![])
                }
            },
            done,
        );
    }

    /// Run blocking work (scripts, then a send) on the runtime's blocking pool. `work` gets a
    /// runtime handle so it can wait on async calls (the HTTP engine) from there.
    pub fn exec<R: Send + 'static>(
        &self,
        work: impl FnOnce(&tokio::runtime::Handle) -> R + Send + 'static,
        done: impl FnOnce(&mut State, R) + Send + 'static,
    ) {
        let me = self.clone();
        let handle = self.rt().handle().clone();
        self.rt().spawn_blocking(move || {
            let out = work(&handle);
            me.push(Box::new(move |st| done(st, out)));
        });
    }

    // ---------- live sync ----------

    pub fn stop_live(&self) {
        if let Some(h) = self.inner.live.lock().unwrap_or_else(|e| e.into_inner()).take() {
            h.abort();
        }
    }

    /// Keep a WebSocket to /api/ws open while signed in: reconnects with a growing pause
    /// (1 s up to 30 s), and gives up only when the server says the session is over.
    pub fn start_live(&self) {
        self.stop_live();
        let Some(token) = self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).1.clone() else {
            return;
        };
        let me = self.clone();
        let epoch = self.inner.epoch.load(Ordering::SeqCst);
        let task = self.rt().spawn(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;
            let mut pause = 1u64;
            loop {
                let mut stop = false;
                // moving to another address: reconnect at once, without saying "offline"
                let mut moved = false;
                if me.has_lan() {
                    me.pick().await;
                }
                if me.inner.epoch.load(Ordering::SeqCst) != epoch {
                    return;
                }
                let base = me.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).0.clone();
                let url = format!("{}/api/ws", base.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1));
                let mut checked = std::time::Instant::now();
                if let Ok(Ok((ws, _))) =
                    tokio::time::timeout(Duration::from_secs(15), tokio_tungstenite::connect_async(ws_request(&url))).await
                {
                    let (mut tx, mut rx) = ws.split();
                    if tx.send(Message::Text(token.clone().into())).await.is_ok() {
                        // the server pings every 25 s: a minute of silence means a dead link
                        while let Ok(Some(Ok(msg))) = tokio::time::timeout(Duration::from_secs(65), rx.next()).await {
                            let Message::Text(text) = msg else { continue };
                            let live = match parse_live(text.as_str()) {
                                Some(l) => l,
                                None => continue,
                            };
                            match live {
                                Live::Ready => pause = 1,
                                Live::AuthFailed => stop = true,
                                _ => {}
                            }
                            if me.inner.epoch.load(Ordering::SeqCst) != epoch {
                                return;
                            }
                            // the sound can't wait for a frame: a hidden window draws none
                            if let Live::Event(ev) = &live {
                                crate::notify::arrived(ev);
                            }
                            me.push(Box::new(move |st| st.on_live(live)));
                            if stop {
                                break;
                            }
                            // through the public address: every 2 minutes, see whether the
                            // office network has come back (arriving at the office)
                            if !me.on_lan() && me.has_lan() && checked.elapsed() > Duration::from_secs(120) {
                                checked = std::time::Instant::now();
                                if me.pick().await {
                                    moved = true;
                                    break;
                                }
                            }
                        }
                    }
                }
                if me.inner.epoch.load(Ordering::SeqCst) != epoch {
                    return;
                }
                if moved {
                    pause = 1;
                    continue; // the snapshot on reconnecting brings anything missed meanwhile
                }
                me.push(Box::new(|st| st.on_live(Live::Closed)));
                if stop {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(pause)).await;
                pause = (pause * 2).min(30);
            }
        });
        *self.inner.live.lock().unwrap_or_else(|e| e.into_inner()) = Some(task.abort_handle());
    }
}

fn parse_live(text: &str) -> Option<Live> {
    // cheap checks first: pings are most of the traffic
    if text.len() < 40 {
        if text.contains("\"ping\"") {
            return None;
        }
        if text.contains("\"ready\"") {
            return Some(Live::Ready);
        }
        if text.contains("\"resync\"") {
            return Some(Live::Resync);
        }
        if text.contains("\"auth_failed\"") {
            return Some(Live::AuthFailed);
        }
    }
    apiferry_core::de::from_json::<Event>(text).ok().map(|e| Live::Event(Box::new(e)))
}

/// What [`Net::call`] does with a reply: parse it, and give back the job for the UI thread.
type Finish = Box<dyn FnOnce(Result<(u16, String), ApiErr>) -> Job + Send>;

/// One API request: the status and the body text (errors here are the network's).
async fn request(
    client: reqwest::Client,
    method: Method,
    url: String,
    token: Option<String>,
    body: Option<Value>,
) -> Result<(u16, String), (ApiErr, bool)> {
    let mut b = match method {
        Method::Get => client.get(&url),
        Method::Post => client.post(&url),
        Method::Put => client.put(&url),
        Method::Delete => client.delete(&url),
    };
    if let Some(t) = token {
        b = b.header("Authorization", format!("Bearer {t}"));
    }
    if let Some(body) = body {
        b = b
            .header("Content-Type", "application/json")
            .body(serde_json::to_string(&body).unwrap_or_default());
    } else if matches!(method, Method::Post | Method::Put) {
        b = b.header("Content-Type", "application/json").body("{}");
    }
    let r = b
        .send()
        .await
        .map_err(|e| (ApiErr::local(format!("Can't reach the server ({})", short_err(&e))), e.is_connect()))?;
    let status = r.status().as_u16();
    let text = r
        .text()
        .await
        .map_err(|e| (ApiErr::local(format!("The connection broke ({})", short_err(&e))), false))?;
    Ok((status, text))
}

/// 128 random bits as hex, for the office-network check (std's hasher keys are random).
fn nonce() -> String {
    use std::hash::BuildHasher;
    let t = std::time::SystemTime::now();
    let a = std::collections::hash_map::RandomState::new().hash_one(t);
    let b = std::collections::hash_map::RandomState::new().hash_one((t, a));
    format!("{a:016x}{b:016x}")
}

/// A reply's body: parsed on success, else the server's `error` message.
fn reply<T: DeserializeOwned>(status: u16, text: &str) -> Result<T, ApiErr> {
    if (200..300).contains(&status) {
        apiferry_core::de::from_json(if text.trim().is_empty() { "null" } else { text }).map_err(|e| ApiErr {
            status,
            msg: format!("Unexpected reply from the server: {e}"),
            body: Value::Null,
        })
    } else {
        let body: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let msg = body
            .get("error")
            .and_then(|e| e.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("Server error {status}"));
        Err(ApiErr { status, msg, body })
    }
}

fn short_err(e: &reqwest::Error) -> String {
    if e.is_connect() {
        "connection refused or no route".into()
    } else if e.is_timeout() {
        "timed out".into()
    } else {
        let s = e.to_string();
        s.split(": ").last().unwrap_or(&s).to_string()
    }
}

#[cfg(test)]
mod lan_tests {
    #[test]
    fn nonces_are_long_and_fresh() {
        let (a, b) = (super::nonce(), super::nonce());
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn the_proof_needs_the_key() {
        let p = apiferry_core::sign::lan_proof("key-a", "0123456789abcdef");
        assert_eq!(p.len(), 64);
        assert_ne!(p, apiferry_core::sign::lan_proof("key-b", "0123456789abcdef"));
    }
}
