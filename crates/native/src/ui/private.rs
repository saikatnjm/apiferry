//! The "Only on this device" switches of the request editor: a lock for the whole body or
//! auth (header and parameter rows have their own lock in the table), a short explanation the
//! first time, and who kept a value back when it was a teammate. See `localdata.rs`.
use crate::state::{State, Tab};
use crate::theme::{self, p};
use eframe::egui::{self, RichText, Stroke, Ui};

#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Body,
    Auth,
}

#[derive(Clone, Default)]
struct Ctx {
    me: String,
    explain: bool,
    explained: bool,
}

fn key() -> egui::Id {
    egui::Id::unique("apiferry-device-values")
}

/// Before drawing a request: who is signed in, and whether to explain the lock.
pub fn prepare(ui: &Ui, st: &mut State) {
    let me = st.me.as_ref().map(|m| m.user.name.clone()).unwrap_or_default();
    let marked = st.active_tab().is_some_and(|t| !t.draft.settings.private.is_empty());
    // the file is read only once something is kept back
    let explain = marked && st.device.explain();
    ui.data_mut(|d| {
        d.insert_temp(
            key(),
            Ctx {
                me,
                explain,
                explained: false,
            },
        )
    });
}

/// After drawing: remember that the explanation was read.
pub fn finish(ui: &Ui, st: &mut State) {
    if ui.data(|d| d.get_temp::<Ctx>(key())).is_some_and(|c| c.explained) {
        st.device.explained();
    }
}

fn ctx(ui: &Ui) -> Ctx {
    ui.data(|d| d.get_temp::<Ctx>(key())).unwrap_or_default()
}

/// The hint in a kept-back row's empty value.
pub fn row_hint(t: &Tab, ui: &Ui) -> &'static str {
    let by = &t.draft.settings.private.by;
    if by.is_empty() || *by == ctx(ui).me {
        "Only on this device"
    } else {
        "Kept private by a teammate"
    }
}

/// Call after a row lock was clicked: note who kept something back.
pub fn touched(ui: &Ui, t: &mut Tab) {
    let m = &mut t.draft.settings.private;
    if m.is_empty() {
        m.by.clear();
    } else if m.by.is_empty() {
        m.by = ctx(ui).me;
    }
    t.edited();
}

/// The switch above the body or auth editor.
pub fn part(ui: &mut Ui, t: &mut Tab, part: Part) {
    let c = ctx(ui);
    let m = &t.draft.settings.private;
    let on = match part {
        Part::Body => m.body,
        Part::Auth => m.auth,
    };
    let by = m.by.clone();
    let mut flip = false;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (text, color) = if on {
                ("Only on this device", p().accent)
            } else {
                ("Shared with the team", p().text_faint)
            };
            let tip = if on {
                "This value stays on this computer and is never sent to the server. Click to share it with the team."
            } else {
                "Keep this value only on this computer. Teammates see it empty."
            };
            let b = egui::Button::new(RichText::new(text).small().color(color))
                .frame(on)
                .fill(theme::alpha(p().accent, 0.10))
                .stroke(Stroke::new(1.0, theme::alpha(p().accent, 0.35)));
            let r = ui.add(b);
            crate::icons::paint(
                ui.painter(),
                "lock",
                egui::Rect::from_center_size(egui::pos2(r.rect.min.x - 9.0, r.rect.center().y), egui::vec2(12.0, 12.0)),
                color,
                1.3,
            );
            ui.add_space(14.0);
            if r.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                flip = true;
            }
            if on && !by.is_empty() && by != c.me {
                ui.label(
                    RichText::new(format!("Kept private by {by}: your own value stays here"))
                        .small()
                        .color(p().text_faint),
                );
            }
        });
    });
    if flip {
        let m = &mut t.draft.settings.private;
        match part {
            Part::Body => m.body = !on,
            Part::Auth => m.auth = !on,
        }
        touched(ui, t);
    }
    note(ui, t);
}

/// The explanation, the first time something is kept back.
pub fn note(ui: &mut Ui, t: &Tab) {
    if ctx(ui).explain && !t.draft.settings.private.is_empty() {
        explain(ui);
    }
}

/// The one-line explanation, until "Got it".
fn explain(ui: &mut Ui) {
    if ctx(ui).explained {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("Locked values stay on this computer. They are never sent to the server, and teammates see them empty.")
                .small()
                .color(p().text_weak),
        );
        if ui
            .add(egui::Button::new(RichText::new("Got it").small().color(p().accent)).frame(false))
            .clicked()
        {
            ui.data_mut(|d| d.get_temp_mut_or_default::<Ctx>(key()).explained = true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ReqSection;
    use apiferry_core::{Auth, Event, ItemData, KV};
    use eframe::egui::{Context, RawInput};

    #[test]
    fn locked_values_come_back_on_teammates_saves_and_the_editor_draws_the_locks() {
        let mut st = crate::ui::chat::tests::state();
        st.conn = crate::state::Conn::Server("s".into());
        // my request: a header and the auth kept on this device
        let mut mine = match st.item("r").map(|i| i.data.clone()) {
            Some(ItemData::Request(r)) => r,
            _ => unreachable!(),
        };
        mine.headers = vec![KV::new("X-Key", "abc")];
        mine.auth = Auth::Bearer { token: "zq9".into() };
        mine.settings.private.auth = true;
        mine.settings.private.headers = vec!["X-Key".into()];
        let shared = st.device.keep(&st.conn.key(), "r", &mine);
        // a teammate saves (the server's copy has them empty): the open tab keeps my values
        st.open_item("r", false);
        let mut theirs = st.item("r").cloned().unwrap();
        theirs.rev = 5;
        theirs.data = ItemData::Request(RequestDataExt::renamed(shared, "https://h.test/v2"));
        st.apply(Event::ItemUpserted {
            workspace_id: "w".into(),
            item: theirs,
        });
        let t = st.active_tab().unwrap();
        assert_eq!(t.draft.url, "https://h.test/v2", "their change arrived");
        assert_eq!(t.draft.auth, Auth::Bearer { token: "zq9".into() }, "my value stayed");
        assert_eq!(t.draft.headers[0].value, "abc");
        assert!(!t.dirty && t.conflict.is_none());
        // the editor draws the locks on every part
        let ctx = Context::default();
        crate::theme::apply(&ctx, crate::theme::ThemeKind::Dark);
        let key = st.active.unwrap();
        for section in [ReqSection::Params, ReqSection::Auth, ReqSection::Headers, ReqSection::Body] {
            st.tab_mut(key).unwrap().section = section;
            for _ in 0..2 {
                let input = RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
                    ..Default::default()
                };
                let out = ctx.run_ui(input, |ui| crate::ui::request::show(ui, &mut st, key));
                assert!(!out.shapes.is_empty());
                out.drop_without_applying_deltas();
            }
        }
        assert!(st.active_tab().is_some_and(|t| !t.dirty), "drawing changes nothing");
    }

    /// A copy of a request with another URL.
    trait RequestDataExt {
        fn renamed(self, url: &str) -> Self;
    }
    impl RequestDataExt for apiferry_core::RequestData {
        fn renamed(mut self, url: &str) -> Self {
            self.url = url.into();
            self
        }
    }
}
