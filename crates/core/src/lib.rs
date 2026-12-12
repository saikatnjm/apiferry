//! Apiferry core: the data model, variable resolution and importers shared by
//! the server, the web UI (compiled to WebAssembly) and the desktop app.
pub mod import;
pub mod welcome;
/// Back up to a Git folder (not in the browser build: it runs the `git` program).
#[cfg(not(target_arch = "wasm32"))]
pub mod gitbackup;
pub mod model;
pub mod capture;
pub mod fake;
pub mod resolve;
pub mod snippet;
pub mod datafile;
pub mod jsonpath;
pub mod socketio;
pub mod de;
pub mod graphql;
pub mod proto;
pub mod private;

pub use model::*;
#[cfg(feature = "engine")]
pub mod engine;
#[cfg(feature = "engine")]
pub mod sign;
