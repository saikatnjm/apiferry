//! Reusable widgets: code editor, key/value table, badges. (Owned by the widgets agent.)
#![allow(unused_imports)]
pub mod chips;
pub mod code;
pub mod kv;
pub mod lex;

pub use chips::*;
pub use code::{beautify_json, view_large, CodeEditor, VarState};
pub use kv::{bulk_to_kv, bulk_to_kv_with, kv_to_bulk, KvTable};
pub use lex::Lang;
