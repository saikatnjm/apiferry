//! The Vault (Postman's): secrets kept only on this computer, in their own file (`vault.json`,
//! owner-only). Never synced, shared or exported. Use `{{vault:name}}` in a request or
//! `pm.vault.get("name")` in a script.
use crate::persist;
use crate::state::State;
use crate::theme::p;
use crate::widgets::KvTable;
use eframe::egui::{RichText, Ui};

pub fn open(st: &mut State) {
    st.vault_open = true;
}

pub fn show(ctx: &eframe::egui::Context, st: &mut State) {
    if !st.vault_open {
        return;
    }
    let close = super::team::frame(ctx, "vault", "Vault", 560.0, false, |ui| body(ui, st));
    if close {
        st.vault_open = false;
    }
}

fn body(ui: &mut Ui, st: &mut State) {
    super::team::hint(
        ui,
        "Secrets for your own use: {{vault:name}} in requests, pm.vault.get(\"name\") in scripts. Kept on this computer only: never saved to a server, never shared, never exported.",
    );
    ui.add_space(8.0);
    let mut rows = std::mem::take(&mut st.vault);
    let changed = KvTable::new("vault-table", &mut rows)
        .placeholder_key("Name")
        .placeholder_value("Secret value")
        .description(false)
        .bulk_edit(false)
        .show(ui)
        .changed();
    if changed {
        // every entry is a secret: masked, with the eye to look
        for r in rows.iter_mut() {
            r.secret = true;
        }
        rows.retain(|r| !r.is_blank());
        persist::save("vault.json", &rows);
    }
    let n = rows.len();
    st.vault = rows;
    ui.add_space(6.0);
    let t = if n == 0 {
        "No secrets yet. Type a name and a value in the empty row.".to_string()
    } else {
        format!("{n} saved. Use the eye to show a value.")
    };
    ui.label(RichText::new(t).small().color(p().text_faint));
}
