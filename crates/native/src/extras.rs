//! State for the Postman-parity panels and dialogs: the code snippet and docs panels on the
//! right, the cookie manager, Import, the Console's filters, tabs waiting to close after a
//! save, and the inline tab rename. Heavy parts are boxed and dropped when their panel closes;
//! the cookie jar is loaded the first time it is needed.
use crate::cookiejar::{Jar, Shared};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Which right-hand panel is open (besides the team panels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RightPanel {
    /// The request as code (`</>`).
    Code,
    /// The request's description.
    Docs,
}

/// See the module docs.
#[derive(Default)]
pub struct Extras {
    jar: std::sync::OnceLock<Shared>,
    /// The open right-hand panel.
    pub right: Option<RightPanel>,
    /// The code snippet last shown (freed when the panel closes).
    pub code: Option<Box<crate::ui::rightbar::CodeCache>>,
    /// The Import dialog, while open.
    pub import: Option<Box<crate::ui::import::ImportDlg>>,
    /// The cookie manager, while open.
    pub cookies: Option<Box<crate::ui::cookies::CookieDlg>>,
    /// The Find and replace window, while open.
    pub find: Option<Box<crate::ui::find_replace::Dlg>>,
    /// Tabs to close once their save finishes ("Unsaved changes" > Save), and since when.
    pub close_after_save: HashMap<u64, Instant>,
    /// The Console's search and filters.
    pub console: crate::ui::console::ConsoleUi,
    /// The Settings page shown.
    pub settings_page: crate::ui::settings::Page,
    /// A tab being renamed in the tab strip: (tab key, the name being typed).
    pub renaming: Option<(u64, String)>,
    /// Text snippets: the one being written and those fetched to show.
    pub snippets: crate::snippet::Snippets,
}

impl Extras {
    /// The cookie jar, read from disk the first time.
    pub fn jar(&self) -> Shared {
        self.jar.get_or_init(|| Arc::new(Mutex::new(Jar::load()))).clone()
    }
}

/// Seconds a tab waits to close after "Save" in the Unsaved changes dialog.
const CLOSE_WAIT_S: u64 = 30;

/// Once a frame (cheap): free the state of closed dialogs and panels, close tabs whose save
/// finished, and open Import for a file dropped on the window.
pub fn tidy(ctx: &eframe::egui::Context, st: &mut crate::state::State) {
    use crate::state::{Modal, TabKind};
    let x = &mut st.extras;
    if x.import.is_some() && st.modal != Some(Modal::Import) {
        x.import = None;
    }
    if x.cookies.is_some() && st.modal != Some(Modal::Cookies) {
        x.cookies = None;
    }
    if x.code.is_some() && x.right != Some(RightPanel::Code) {
        x.code = None;
    }
    if !x.close_after_save.is_empty() {
        let save_as_open = matches!(st.modal, Some(Modal::SaveAs { .. }));
        let mut close = vec![];
        let mut drop = vec![];
        for (&k, since) in &x.close_after_save {
            match st.tabs.iter().find(|t| t.key == k) {
                None => drop.push(k),
                Some(t) if !t.dirty && !t.saving => close.push(k),
                Some(t) if t.kind == TabKind::Request && t.item_id.is_none() && !t.saving && !save_as_open => drop.push(k),
                Some(_) if since.elapsed().as_secs() > CLOSE_WAIT_S => drop.push(k),
                Some(_) => {}
            }
        }
        for k in drop {
            st.extras.close_after_save.remove(&k);
        }
        for k in close {
            st.extras.close_after_save.remove(&k);
            st.close_tab_now(k);
        }
    }
    if st.modal.is_none() {
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf()));
        if let Some(path) = dropped {
            crate::ui::import::open_file(st, &path);
        }
    }
}
