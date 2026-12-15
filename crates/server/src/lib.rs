//! Apiferry server: one binary with the web app embedded.
//!
//!   apiferry-server                      # http://0.0.0.0:8080, data in ./apiferry-data
//!   apiferry-server --port 9000 --data /var/lib/apiferry
//!
//! Also a library: the desktop app runs the same server privately on 127.0.0.1
//! ([`start_local`]), so it works with no server at all and keeps its data on the PC.
mod api;
mod audit;
mod chat;
mod snippets;
mod comments;
mod db;
mod fork;
mod gitbackup;
mod grpc;
mod resync;
mod roles;
pub mod runner;
mod md;
mod share;
mod mock;
mod monitors;
mod mqtt;
mod history;
mod lan;
mod mcp;
mod reset;
mod signin;
mod ws;
mod wsrelay;

#[allow(unused_imports)]
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::Router;
use apiferry_core::Event;
use std::sync::Arc;
use tokio::sync::broadcast;
#[cfg(feature = "compression")]
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};

/// An event plus its JSON, serialized once for every connected client.
pub struct Broadcast {
    pub event: Event,
    pub json: String,
}

pub struct AppState {
    pub db: db::Db,
    pub events: broadcast::Sender<Arc<Broadcast>>,
    pub allow_signup: bool,
    pub users_create_teams: bool,
    /// Failed sign-ins per email: (count, window start).
    pub failed_logins: std::sync::Mutex<std::collections::HashMap<String, (u32, i64)>>,
    /// Printed on first run; creating the first (admin) account needs it, so whoever
    /// reaches a fresh server first can't take it over.
    pub setup_code: std::sync::Mutex<Option<String>>,
    /// Where the setup code is also kept (data folder), until the admin account exists.
    pub setup_file: Option<std::path::PathBuf>,
    /// The address teammates use (`team:` line), so links made on the server PC
    /// itself (opened as localhost) still work for everyone else.
    pub team_url: Option<String>,
    /// Team updates (the feed and its notifications). Off until an admin switches them on.
    pub notices: std::sync::atomic::AtomicBool,
    /// Posts per person in the current minute: (count, window start).
    pub notice_posts: std::sync::Mutex<std::collections::HashMap<String, (u32, i64)>>,
    /// "Forgot password?" requests per address in the last hour (reset.rs).
    pub reset_ips: std::sync::Mutex<std::collections::HashMap<String, Vec<i64>>>,
    /// The audit log's writer (None: not kept, as in the single-user desktop mode).
    pub audit_tx: Option<tokio::sync::mpsc::UnboundedSender<audit::Entry>>,
    /// MCP sessions: session id → (token id, AI tool name, last write), so each call is
    /// put down to the tool that made it (mcp.rs). Memory only; lost on restart, harmlessly.
    pub mcp_sessions: std::sync::Mutex<std::collections::HashMap<String, (String, String, i64)>>,
}

impl AppState {
    pub fn emit(&self, event: Event) {
        let json = serde_json::to_string(&event).unwrap_or_default();
        let _ = self.events.send(Arc::new(Broadcast { event, json }));
    }

    /// The DB connection. A panic elsewhere must not brick the server, so a poisoned
    /// lock is recovered (SQLite itself stays consistent: transactions roll back).
    pub fn conn(&self) -> std::sync::MutexGuard<'_, rusqlite::Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn notices_on(&self) -> bool {
        self.notices.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(feature = "web")]
#[derive(rust_embed::Embed)]
#[folder = "web-dist/"]
struct Web;

/// The same files, Brotli-compressed at build time (build.rs).
#[cfg(feature = "web")]
#[derive(rust_embed::Embed)]
#[folder = "$OUT_DIR/br/"]
struct WebBr;

/// The desktop app has its own copy of the web app: its built-in server serves only the API.
#[cfg(not(feature = "web"))]
async fn static_file() -> Response {
    (StatusCode::NOT_FOUND, "Not found").into_response()
}

#[cfg(feature = "web")]
async fn static_file(uri: Uri, headers: axum::http::HeaderMap) -> Response {
    let path = uri.path().trim_start_matches('/');
    let br_ok = headers.get(header::ACCEPT_ENCODING).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|e| e.trim().split(';').next() == Some("br")));
    let (file, path) = match Web::get(path).filter(|_| !path.is_empty()) {
        Some(f) => (f, path),
        None => match Web::get("index.html") {
            Some(f) => (f, "index.html"),
            None => {
                return (StatusCode::NOT_FOUND, "The web app is not built into this binary. Run scripts/build-web.sh, then rebuild the server.")
                    .into_response()
            }
        },
    };
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    // index.html must always be fresh; hashed assets can be cached forever
    let cache = if path == "index.html" { "no-cache" } else { "public, max-age=31536000, immutable" };
    let pre = if br_ok { WebBr::get(&format!("{path}.br")) } else { None };
    let compressed = pre.is_some();
    let mut res = (StatusCode::OK, pre.unwrap_or(file).data.into_owned()).into_response();
    let h = res.headers_mut();
    if compressed {
        // already compressed: the compression layer leaves it as it is
        h.insert(header::CONTENT_ENCODING, HeaderValue::from_static("br"));
    }
    h.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(mime.as_ref()).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

struct Config {
    port: u16,
    host: String,
    data: std::path::PathBuf,
    allow_signup: bool,
    users_create_teams: bool,
    /// `--local`: the desktop app's built-in mode, for trying it from a terminal.
    local: bool,
    /// `--setup-code`: print the first-run setup code and exit.
    show_code: bool,
    /// `--reset-password EMAIL`: give that account a new temporary password and exit.
    reset_password: Option<String>,
}

/// A small file only this user can read (the setup code).
fn write_private(path: &std::path::Path, text: &str) {
    let _ = std::fs::write(path, format!("{text}\n"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
}

fn env_bool(name: &str, default: bool) -> bool {
    std::env::var(name).map(|v| matches!(v.to_lowercase().as_str(), "1" | "true" | "yes" | "on")).unwrap_or(default)
}

fn config() -> Config {
    let mut c = Config {
        port: std::env::var("APIFERRY_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8080),
        host: std::env::var("APIFERRY_HOST").unwrap_or_else(|_| "0.0.0.0".into()),
        data: std::env::var("APIFERRY_DATA").map(Into::into).unwrap_or_else(|_| default_data()),
        allow_signup: env_bool("APIFERRY_ALLOW_SIGNUP", false),
        users_create_teams: env_bool("APIFERRY_USERS_CREATE_TEAMS", true),
        local: false,
        show_code: false,
        reset_password: None,
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        let next = args.get(i + 1).cloned().unwrap_or_default();
        match args[i].as_str() {
            "--port" | "-p" => {
                c.port = next.parse().unwrap_or_else(|_| die("--port needs a number"));
                i += 1;
            }
            "--host" => {
                c.host = next;
                i += 1;
            }
            "--data" | "-d" => {
                c.data = next.into();
                i += 1;
            }
            "--allow-signup" => c.allow_signup = true,
            "--local" => c.local = true,
            "--setup-code" => c.show_code = true,
            "--reset-password" => {
                if next.is_empty() || next.starts_with('-') {
                    die("--reset-password needs the account's email, e.g. --reset-password admin@example.com");
                }
                c.reset_password = Some(next);
                i += 1;
            }
            "--version" | "-V" => {
                println!("apiferry-server {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "Apiferry server {}\n\nUSAGE: apiferry-server [--port 8080] [--host 0.0.0.0] [--data ./apiferry-data] [--allow-signup]\n\
                     \x20      apiferry-server --setup-code [--data DIR]   (print the first-run setup code)\n\
                     \x20      apiferry-server --reset-password EMAIL [--data DIR]   (forgot a password: give that account a new temporary one)\n\n\
                     Env vars: APIFERRY_PORT, APIFERRY_HOST, APIFERRY_DATA, APIFERRY_ALLOW_SIGNUP (default false),\n\
                     APIFERRY_USERS_CREATE_TEAMS (default true).\n\n\
                     The first account created becomes the admin. After that, admins add people from\n\
                     Settings → Users (unless --allow-signup is set).",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => die(&format!("Unknown option {other}. Try --help.")),
        }
        i += 1;
    }
    c
}

/// `--reset-password EMAIL`: the way back in when a password is forgotten, even the only admin's.
/// Whoever can run programs on the server computer and read its data folder already owns the
/// data, so this asks for nothing more. The account gets a temporary password (it must choose its
/// own at the next sign-in), and its sessions and API tokens end. Safe while the server is running.
fn reset_password_cli(data: &std::path::Path, email: &str) -> i32 {
    let db_path = data.join("apiferry.db");
    if !db_path.exists() {
        eprintln!("No database at {}. Point to the server's data folder with --data DIR.", db_path.display());
        return 1;
    }
    let run = || -> Result<Option<String>, String> {
        let c = db::open(&db_path.to_string_lossy()).map_err(|e| e.to_string())?;
        let Some((user, _)) = db::user_by_email(&c, email.trim()).map_err(|e| e.to_string())? else { return Ok(None) };
        let temp = api::temp_password().map_err(|_| "couldn't make a random password".to_string())?;
        let hash = api::hash_password(&temp).map_err(|_| "couldn't hash the password".to_string())?;
        let tx = c.unchecked_transaction().map_err(|e| e.to_string())?;
        tx.execute("UPDATE users SET pw_hash=?1, must_change=1 WHERE id=?2", rusqlite::params![hash, user.id]).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM sessions WHERE user_id=?", [&user.id]).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM api_tokens WHERE user_id=?", [&user.id]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Some(temp))
    };
    match run() {
        Ok(Some(temp)) => {
            println!("New temporary password for {email}:\n\n    {temp}\n");
            println!("Sign in with it, then choose your own password. Its other sign-ins and API tokens have ended.");
            0
        }
        Ok(None) => {
            eprintln!("No account with the email {email} in {}.", db_path.display());
            1
        }
        Err(e) => {
            eprintln!("Couldn't reset the password: {e}");
            1
        }
    }
}

fn die(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(2);
}

/// `./apiferry-data` if it already exists here (older installs, portable use), otherwise
/// one fixed per-user folder, so it doesn't matter which folder the server is started from:
/// Linux `~/.local/share/apiferry`, macOS `~/Library/Application Support/Apiferry`,
/// Windows `%LOCALAPPDATA%\Apiferry`.
fn default_data() -> std::path::PathBuf {
    let here = std::path::PathBuf::from("apiferry-data");
    if here.is_dir() {
        return here;
    }
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    let dir = if cfg!(windows) {
        env("LOCALAPPDATA").map(|d| d.join("Apiferry"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support/Apiferry"))
    } else {
        env("XDG_DATA_HOME").or_else(|| env("HOME").map(|h| h.join(".local/share"))).map(|d| d.join("apiferry"))
    };
    dir.unwrap_or(here)
}

/// Best guess at this machine's LAN address (no packets are sent).
fn lan_ip() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("10.255.255.255:1").ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

fn is_loopback_host(h: &str) -> bool {
    matches!(h, "localhost" | "::1") || h.starts_with("127.")
}

/// Ctrl-C, or SIGTERM (systemd stop, `docker stop`), so data is flushed and exits are quick.
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal handler");
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

/// The server as the `apiferry-server` command runs it.
pub async fn run_cli() {
    // `apiferry-server run collection.json`: the command-line runner (Newman's job)
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("run") {
        std::process::exit(runner::cli(&args[1..]).await);
    }
    let cfg = config();
    if cfg.local {
        return run_local_cli(cfg.data).await;
    }
    let code_file = cfg.data.join("setup-code.txt");
    if cfg.show_code {
        match std::fs::read_to_string(&code_file) {
            Ok(c) => println!("{}", c.trim()),
            Err(_) => println!("No setup code: this server already has its admin account (or hasn't been started yet with --data {}).", cfg.data.display()),
        }
        return;
    }
    if let Some(email) = &cfg.reset_password {
        std::process::exit(reset_password_cli(&cfg.data, email));
    }
    if let Err(e) = std::fs::create_dir_all(&cfg.data) {
        die(&format!("can't create data folder {}: {e}", cfg.data.display()));
    }
    let (state, audit_rx) = open_state(&cfg.data, &cfg.host, cfg.port, cfg.allow_signup, cfg.users_create_teams).unwrap_or_else(|e| die(&e));
    tokio::spawn(audit::writer(state.clone(), audit_rx));
    tokio::spawn(monitors::scheduler(state.clone()));
    tokio::spawn(gitbackup::worker(state.clone()));
    let setup_code = state.setup_code.lock().ok().and_then(|c| c.clone());
    let team_url = state.team_url.clone();
    let app = router(state);

    let addr = format!("{}:{}", cfg.host, cfg.port);
    let listener = tokio::net::TcpListener::bind(&addr).await.unwrap_or_else(|e| die(&format!("can't listen on {addr}: {e}")));

    println!("\n  Apiferry server {}", env!("CARGO_PKG_VERSION"));
    println!("  data:   {}", std::fs::canonicalize(&cfg.data).unwrap_or(cfg.data.clone()).display());
    println!("  local:  http://localhost:{}", cfg.port);
    if let Some(u) = &team_url {
        println!("  team:   {u}   <- share this with your team");
    }
    if let Some(code) = &setup_code {
        println!("\n  First run: open the link above and create the admin account.");
        println!("  Setup code: {code}   (asked for once, so nobody else can claim this server)");
        println!("  On this PC no code is needed: open http://localhost:{}", cfg.port);
        let flag = if cfg.data == default_data() { String::new() } else { format!(" --data \"{}\"", cfg.data.display()) };
        println!("  The code is also in {} (or run: apiferry-server --setup-code{flag})", code_file.display());
    }
    println!();

    // the peer address tells "the server PC itself" apart (no setup code needed there)
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
        .with_graceful_shutdown(async {
            shutdown_signal().await;
            println!("Shutting down.");
        })
        .await
        .unwrap_or_else(|e| die(&e.to_string()));
}

/// The server's shared state for a database in `data` (made on first use): the first-run setup
/// code, the address teammates use, and the audit log channel. Used by the standalone server and
/// by "Host a team on this PC" in the desktop app.
#[allow(clippy::type_complexity)]
fn open_state(
    data: &std::path::Path,
    host: &str,
    port: u16,
    allow_signup: bool,
    users_create_teams: bool,
) -> Result<(Arc<AppState>, tokio::sync::mpsc::UnboundedReceiver<audit::Entry>), String> {
    std::fs::create_dir_all(data).map_err(|e| format!("can't create data folder {}: {e}", data.display()))?;
    let code_file = data.join("setup-code.txt");
    let db_path = data.join("apiferry.db");
    let conn = db::open(&db_path.to_string_lossy()).map_err(|e| format!("can't open database {}: {e}", db_path.display()))?;
    let first_run = db::user_count(&conn).unwrap_or(0) == 0;
    let notices = db::setting(&conn, "notices").ok().flatten().as_deref() == Some("1");
    let (events, _) = broadcast::channel(1024);
    let (audit_tx, audit_rx) = tokio::sync::mpsc::unbounded_channel();
    let state = Arc::new(AppState {
        db: std::sync::Mutex::new(conn),
        events,
        audit_tx: Some(audit_tx),
        allow_signup,
        users_create_teams,
        failed_logins: Default::default(),
        // the same code across restarts until it is used (a service restarting doesn't change it)
        setup_code: std::sync::Mutex::new(first_run.then(|| {
            let kept = std::fs::read_to_string(&code_file).ok().map(|c| c.trim().to_string()).filter(|c| c.len() >= 6);
            let code = kept.unwrap_or_else(api::setup_code);
            write_private(&code_file, &code);
            code
        })),
        setup_file: first_run.then(|| code_file.clone()),
        team_url: if is_loopback_host(host) { None } else { lan_ip().map(|ip| format!("http://{ip}:{}", port)) },
        notices: notices.into(),
        notice_posts: Default::default(),
        reset_ips: Default::default(),
        mcp_sessions: Default::default(),
    });
    Ok((state, audit_rx))
}

/// All routes: the API, MCP and (with the `web` feature) the web app.
fn router(state: Arc<AppState>) -> Router {
    // Unauthenticated routes get a small body limit.
    let auth = Router::new()
        .route("/auth/register", post(api::register))
        .route("/auth/login", post(api::login))
        .route("/auth/forgot", post(reset::forgot))
        .route("/auth/reset", post(reset::reset))
        .route("/auth/logout", post(api::logout))
        .route("/sso/exchange", post(signin::exchange))
        .route("/auth/password", post(api::change_password))
        .route("/invite/{token}", get(api::invite_info).post(api::accept_invite))
        .layer(axum::extract::DefaultBodyLimit::max(16 * 1024));
    let api = Router::new()
        .merge(auth)
        .route("/info", get(api::server_info))
        .route("/lan", get(lan::info))
        .route("/lan/proof", get(lan::proof))
        .route("/sso/start", get(signin::start))
        .route("/sso/callback", get(signin::callback))
        .route("/admin/signin", get(signin::get_settings).put(signin::put_settings))
        .route("/admin/users/{id}/2fa", axum::routing::delete(api::admin_reset_2fa))
        .route("/admin/users/{id}/reset-code", post(reset::code_for))
        .route("/admin/reset-requests", get(reset::list))
        .route("/admin/git-backup", get(gitbackup::get).put(gitbackup::put))
        .route("/admin/reset-requests/count", get(reset::count))
        .route("/admin/reset-requests/{id}/approve", post(reset::approve))
        .route("/admin/reset-requests/{id}", axum::routing::delete(reset::deny))
        .route("/admin/access-requests/{uid}", axum::routing::delete(reset::deny_access))
        .route("/me/2fa", get(signin::totp_status))
        .route("/me/2fa/setup", post(signin::totp_setup))
        .route("/me/2fa/enable", post(signin::totp_enable))
        .route("/me/2fa/disable", post(signin::totp_disable))
        .route("/me", get(api::me).put(api::update_me))
        .route("/admin/users", get(api::admin_users).post(api::admin_create_user))
        .route("/admin/users/{id}", put(api::admin_update_user).delete(api::admin_delete_user))
        .route("/admin/settings", put(api::admin_update_settings))
        .route("/admin/audit", get(audit::list))
        .route("/admin/ai-tools", get(api::admin_ai_tools))
        .route("/admin/tokens/{id}", axum::routing::delete(api::admin_delete_token))
        .route("/teams", post(api::create_team))
        .route("/teams/{tid}", put(api::rename_team).delete(api::delete_team))
        .route("/teams/{tid}/members", get(api::team_members).post(api::add_member))
        .route("/teams/{tid}/members/{uid}", put(api::set_member_role).delete(api::remove_member))
        .route("/workspaces", post(api::create_workspace))
        .route("/workspaces/{wid}", put(api::update_workspace).delete(api::delete_workspace))
        .route("/workspaces/{wid}/members", get(api::workspace_members).post(api::add_workspace_member))
        .route("/workspaces/{wid}/members/{uid}", put(api::set_workspace_member).delete(api::remove_workspace_member))
        .route("/workspaces/{wid}/snapshot", get(api::snapshot))
        .route("/workspaces/{wid}/packages", get(api::list_packages))
        .route("/workspaces/{wid}/packages/{name}", put(api::put_package).delete(api::delete_package))
        .route("/workspaces/{wid}/collections", post(api::create_collection))
        .route("/workspaces/{wid}/environments", post(api::create_env))
        .route("/workspaces/{wid}/import", post(api::import))
        .route("/workspaces/{wid}/import-url", post(api::import_url))
        .route("/workspaces/{wid}/notices", get(api::list_notices).post(api::post_notice))
        .route("/workspaces/{wid}/notices/read", post(api::read_notices))
        .route("/notices/unread", get(api::unread_notices))
        .route("/notices/{id}", axum::routing::delete(api::delete_notice))
        .route("/workspaces/{wid}/chat", axum::routing::any(chat::workspace))
        .route("/chat/{*path}", axum::routing::any(chat::chat))
        .route("/snippets", post(snippets::create))
        .route("/snippets/{id}", get(snippets::get_one))
        .route("/collections/{id}", put(api::update_collection).delete(api::delete_collection))
        .route("/collections/{id}/duplicate", post(api::duplicate_collection))
        .route("/collections/{id}/export", get(api::export_collection))
        .route("/collections/{id}/monitor", get(monitors::get).put(monitors::put).delete(monitors::delete))
        .route("/collections/{id}/monitor/run", post(monitors::run))
        .route("/collections/{id}/items", post(api::create_item))
        .route("/items/{id}", put(api::update_item).delete(api::delete_item))
        .route("/items/{id}/duplicate", post(api::duplicate_item))
        .route("/items/{id}/move", post(api::move_item))
        .route("/environments/{id}", put(api::update_env).delete(api::delete_env))
        .route("/environments/{id}/export", get(api::export_env))
        .route("/workspaces/{wid}/activity", get(history::activity))
        .route("/workspaces/{wid}/comment-counts", get(comments::counts))
        .route("/workspaces/{wid}/my-collection-roles", get(roles::mine))
        .route("/collections/{id}/roles", get(roles::list))
        .route("/collections/{id}/fork", get(fork::info).post(fork::fork))
        .route("/collections/{id}/spec", get(resync::info))
        .route("/collections/{id}/share", get(share::info).post(share::create).delete(share::revoke))
        .route("/collections/{id}/mock", get(mock::info).post(mock::create).delete(mock::remove))
        .route("/collections/{id}/resync/preview", post(resync::preview))
        .route("/collections/{id}/resync", post(resync::apply))
        .route("/collections/{id}/merge", get(fork::preview).post(fork::apply))
        .route("/collections/{id}/roles/{uid}", put(roles::set))
        .route("/comments/{doc}", get(comments::list).post(comments::add))
        .route("/comment/{id}", put(comments::edit).delete(comments::delete))
        .route("/history/{doc}", get(history::doc_history))
        .route("/versions/{id}", get(history::get_version))
        .route("/versions/{id}/restore", post(history::restore))
        .route("/tokens", get(api::list_tokens).post(api::create_token))
        .route("/tokens/{id}", axum::routing::delete(api::delete_token))
        .route("/teams/{tid}/invites", get(api::list_invites).post(api::create_invite))
        .route("/invites/{id}", axum::routing::delete(api::delete_invite))
        .route("/send", post(api::send))
        .route("/grpc/methods", post(grpc::methods))
        .route("/grpc/call", post(grpc::call))
        .route("/ws", get(ws::handler))
        .route("/ws-relay", get(wsrelay::handler))
        .fallback(|| async { api::ApiError::new(StatusCode::NOT_FOUND, "No such API endpoint") });

    let app = Router::new()
        .nest("/api", api)
        // read-only collection links (no sign-in)
        .route("/share/{token}", axum::routing::get(share::public_page))
        .route("/share/{token}/postman.json", axum::routing::get(share::public_postman))
        // mock servers (no sign-in, like Postman's public mocks)
        .route("/mock/{token}", axum::routing::any(mock::serve_root))
        .route("/mock/{token}/{*path}", axum::routing::any(mock::serve))
        // Model Context Protocol (streamable HTTP) for Claude and other LLM clients
        .route("/mcp", post(mcp::handle).get(mcp::get_not_allowed))
        .fallback(static_file)
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024 * 1024));
    #[cfg(feature = "compression")]
    let app = app.layer(CompressionLayer::new());
    // tokens, not cookies: any origin (e.g. the desktop app) may call the API
    app.layer(CorsLayer::new().allow_origin(Any).allow_methods(Any).allow_headers(Any)).with_state(state)
}


// ---------- standalone (no server): the desktop app's built-in mode ----------

/// The account used on this computer. It has no password (nobody can sign in to it from
/// outside): the desktop app gets a fresh session from [`start_local`] each time it starts.
const LOCAL_EMAIL: &str = "me@this.computer";

/// Start the server privately for the desktop app: on 127.0.0.1 only, a port the system
/// picks, data in `data` (the app's own folder, readable only by this user). Returns the
/// address and a session token for the built-in account, created on first use.
pub async fn start_local(data: std::path::PathBuf) -> Result<(String, String), String> {
    std::fs::create_dir_all(&data).map_err(|e| format!("can't create {}: {e}", data.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700));
    }
    let db_path = data.join("apiferry.db");
    let conn = db::open(&db_path.to_string_lossy()).map_err(|e| format!("can't open {}: {e}", db_path.display()))?;
    let user = match db::user_by_email(&conn, LOCAL_EMAIL).map_err(|e| e.to_string())? {
        Some((u, _)) => u,
        // "!" is never a valid password hash: signing in with a password always fails
        None => db::create_user(&conn, "Me", LOCAL_EMAIL, "!", true, false).map_err(|e| e.to_string())?,
    };
    // one session per start; earlier ones are dropped
    conn.execute("DELETE FROM sessions WHERE user_id=?", [&user.id]).map_err(|e| e.to_string())?;
    let notices = db::setting(&conn, "notices").ok().flatten().as_deref() == Some("1");
    let (events, _) = broadcast::channel(1024);
    let state = Arc::new(AppState {
        db: std::sync::Mutex::new(conn),
        events,
        allow_signup: false,
        users_create_teams: true,
        failed_logins: Default::default(),
        setup_code: std::sync::Mutex::new(None),
        setup_file: None,
        audit_tx: None,
        team_url: None,
        notices: notices.into(),
        notice_posts: Default::default(),
        reset_ips: Default::default(),
        mcp_sessions: Default::default(),
    });
    let token = api::new_session(&state, &user).map_err(|e| format!("can't start a session: {}", e.1))?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|e| format!("can't listen on 127.0.0.1: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let app = router(state);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            eprintln!("local server stopped: {e}");
        }
    });
    Ok((format!("http://{addr}"), token))
}

/// A team server started from the desktop app ("Host a team on this PC"). Stops when
/// [`Hosted::stop`] is called or when it is dropped (the app closes).
pub struct Hosted {
    /// The address this PC uses: `http://127.0.0.1:PORT` (no setup code needed here).
    pub local: String,
    /// The address teammates use (`http://LAN-IP:PORT`), when this PC has one.
    pub team: Option<String>,
    /// The port it runs on: the one asked for, or the next free one when that was taken.
    pub port: u16,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Hosted {
    pub fn stop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Run a full team server inside the desktop app: on every network address of this PC, on
/// `port` (or the next free one of the 20 after it, when another program has it), data in `data` (its own folder, apart from "This computer"). Same server as
/// `apiferry-server`: first-run admin account, invites, audit log, monitors.
pub async fn start_hosted(data: std::path::PathBuf, want: u16) -> Result<Hosted, String> {
    let mut found = None;
    for port in want..=want.saturating_add(20) {
        match tokio::net::TcpListener::bind(("0.0.0.0", port)).await {
            Ok(l) => {
                found = Some((l, port));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => continue,
            Err(e) => return Err(format!("can't listen on port {port}: {e}")),
        }
    }
    let Some((listener, port)) = found else {
        return Err(format!("ports {want} to {} are all in use. Pick another port in Settings.", want.saturating_add(20)));
    };
    let (state, audit_rx) = open_state(&data, "0.0.0.0", port, false, true)?;
    tokio::spawn(audit::writer(state.clone(), audit_rx));
    tokio::spawn(monitors::scheduler(state.clone()));
    tokio::spawn(gitbackup::worker(state.clone()));
    let team = state.team_url.clone();
    let app = router(state);
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let serve = axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>())
            .with_graceful_shutdown(async {
                let _ = rx.await;
            });
        if let Err(e) = serve.await {
            eprintln!("hosted server stopped: {e}");
        }
    });
    Ok(Hosted { local: format!("http://127.0.0.1:{port}"), team, port, stop: Some(tx) })
}

/// `apiferry-server --local`: the desktop app's built-in mode from a terminal.
async fn run_local_cli(data: std::path::PathBuf) {
    match start_local(data.clone()).await {
        Ok((url, token)) => {
            println!("\n  Apiferry (this computer only) {}", env!("CARGO_PKG_VERSION"));
            println!("  data:   {}", std::fs::canonicalize(&data).unwrap_or(data).display());
            println!("  api:    {url}");
            println!("  token:  {token}\n");
            shutdown_signal().await;
        }
        Err(e) => die(&e),
    }
}

#[cfg(test)]
mod hosted_tests {
    /// A plain HTTP GET over a socket (the server has no HTTP client of its own to test with).
    async fn get(port: u16, path: &str) -> Option<String> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes()).await.ok()?;
        let mut out = String::new();
        s.read_to_string(&mut out).await.ok()?;
        (!out.is_empty()).then_some(out)
    }

    #[tokio::test]
    async fn a_hosted_server_serves_its_own_data_and_stops() {
        let dir = std::env::temp_dir().join(format!("apiferry-hosted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut h = super::start_hosted(dir.clone(), port).await.expect("starts");
        assert_eq!(h.local, format!("http://127.0.0.1:{port}"));
        assert!(dir.join("apiferry.db").exists(), "its own data folder");
        let mut next = super::start_hosted(dir.join("other"), port).await.expect("moves to a free port");
        assert!(next.port > port && next.local.ends_with(&next.port.to_string()), "the next free port when it is taken");
        next.stop();
        let info = get(port, "/api/info").await.expect("answers");
        assert!(info.contains("\"needs_setup\":true") && info.contains("\"setup_here\":true"), "{info}");
        h.stop();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(get(port, "/api/info").await.is_none(), "stopped");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod reset_password_tests {
    use super::*;

    #[test]
    fn a_forgotten_password_is_reset_from_the_command_line() {
        let dir = std::env::temp_dir().join(format!("apiferry-reset-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("apiferry.db");
        {
            let c = db::open(&db_path.to_string_lossy()).unwrap();
            let u = db::create_user(&c, "Admin", "admin@example.com", "old-hash", true, false).unwrap();
            c.execute("INSERT INTO sessions(token_hash,user_id,created_at,last_seen) VALUES('t',?,0,0)", [&u.id]).unwrap();
        }
        assert_eq!(reset_password_cli(&dir, "nobody@example.com"), 1, "an unknown email changes nothing");
        assert_eq!(reset_password_cli(&dir, "admin@example.com"), 0);
        let c = db::open(&db_path.to_string_lossy()).unwrap();
        let (u, hash) = db::user_by_email(&c, "admin@example.com").unwrap().unwrap();
        assert_ne!(hash, "old-hash", "the password changed");
        assert!(db::must_change(&c, &u.id).unwrap(), "the person chooses their own at the next sign-in");
        let sessions: i64 = c.query_row("SELECT count(*) FROM sessions WHERE user_id=?", [&u.id], |r| r.get(0)).unwrap();
        assert_eq!(sessions, 0, "old sign-ins end");
        assert_eq!(reset_password_cli(&dir.join("missing"), "admin@example.com"), 1, "no database there");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
