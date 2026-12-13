//! Everything that goes over the network, off the UI thread. One tokio runtime (2 worker threads,
//! built on first use). Results come back as closures in an inbox the app drains at the start of
//! each frame; each one wakes the window once. Nothing here repaints on a timer.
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
        *self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()) = (base.trim_end_matches('/').to_string(), token);
        self.stop_live();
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
        self.rt().spawn(async move {
            let res = request(client, method, url, token, body).await;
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
        let (base, token) = self.inner.conn.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(token) = token else { return };
        let url = format!("{}/api/ws", base.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1));
        let me = self.clone();
        let epoch = self.inner.epoch.load(Ordering::SeqCst);
        let task = self.rt().spawn(async move {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;
            let mut pause = 1u64;
            loop {
                let mut stop = false;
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
                        }
                    }
                }
                if me.inner.epoch.load(Ordering::SeqCst) != epoch {
                    return;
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
) -> Result<(u16, String), ApiErr> {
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
        .map_err(|e| ApiErr::local(format!("Can't reach the server ({})", short_err(&e))))?;
    let status = r.status().as_u16();
    let text = r
        .text()
        .await
        .map_err(|e| ApiErr::local(format!("The connection broke ({})", short_err(&e))))?;
    Ok((status, text))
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
