//! Visual check before a release (build with `--features shots`, never in the shipped app):
//! `APIFERRY_SHOTS=DIR apiferry` opens each screen and dialog in the real window, saves a picture
//! of each to DIR (PPM), then quits. `APIFERRY_SHOTS_CLICKS="name:x,y,r;..."` adds clicks
//! (r = right click) to picture menus. Headless tests measure; this is for a person's eyes.

use crate::state::{Modal, State};
use crate::ui::settings::Page;
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

enum Step {
    Set(&'static str, fn(&mut State)),
    Click(String, egui::Pos2, bool),
}

pub struct Shots {
    dir: std::path::PathBuf,
    steps: Vec<Step>,
    at: usize,
    frames: u32,
    saved: Arc<AtomicBool>,
    asked: bool,
}

fn clear(st: &mut State) {
    st.modal = None;
    st.console_open = false;
    st.team.dialog = None;
    if let Some(me) = st.me.as_mut() {
        me.must_change = false;
    }
    st.update = crate::update::Update::None;
}

/// Server admin with sample people (long names, so a squeezed column shows).
fn admin(st: &mut State) {
    clear(st);
    let user = |id: &str, name: &str, email: &str, is_admin| apiferry_core::User {
        id: id.into(),
        name: name.into(),
        email: email.into(),
        is_admin,
    };
    st.team.dialog = Some(crate::team::Dialog::Admin(crate::team::AdminDlg {
        users: crate::team::Load::Ready(vec![
            user("1", "saikat", "njmsaikat@gmail.com", true),
            user("2", "Shihab Ahmed", "ahmedshihab7@gmail.com", false),
        ]),
        requests: crate::team::Load::Ready(vec![]),
        access: vec![crate::team::AccessReq {
            created_at: crate::team::now_s() - 600,
            user: user("3", "Diureza", "diureza@gmail.com", false),
        }],
        audit: crate::team::Load::Ready(vec![]),
        ..Default::default()
    }));
}

impl Shots {
    pub fn from_env() -> Option<Shots> {
        let dir = std::path::PathBuf::from(std::env::var_os("APIFERRY_SHOTS")?);
        std::fs::create_dir_all(&dir).ok()?;
        let mut steps: Vec<Step> = vec![
            Step::Set("01-main", clear),
            Step::Set("02-console", |st| {
                clear(st);
                st.console_open = true;
            }),
            Step::Set("10-settings-general", |st| {
                clear(st);
                st.extras.settings_page = Page::General;
                st.modal = Some(Modal::Settings);
            }),
            Step::Set("11-settings-themes", |st| {
                st.extras.settings_page = Page::Themes;
            }),
            Step::Set("12-settings-shortcuts", |st| {
                st.extras.settings_page = Page::Shortcuts;
            }),
            Step::Set("13-settings-data", |st| {
                st.extras.settings_page = Page::Data;
            }),
            Step::Set("14-settings-certificates", |st| {
                st.extras.settings_page = Page::Certificates;
            }),
            Step::Set("15-settings-proxy", |st| {
                st.extras.settings_page = Page::Proxy;
            }),
            Step::Set("16-settings-about", |st| {
                st.extras.settings_page = Page::About;
            }),
            Step::Set("20-shortcuts", |st| {
                clear(st);
                st.modal = Some(Modal::Shortcuts);
            }),
            Step::Set("21-under-the-hood", |st| {
                clear(st);
                st.modal = Some(Modal::UnderTheHood);
            }),
            Step::Set("22-cookies", |st| {
                clear(st);
                crate::ui::cookies::open(st);
            }),
            Step::Set("23-import", |st| {
                clear(st);
                crate::ui::import::open(st);
            }),
            // APIFERRY_SHOTS_IMPORT=file: the Import dialog with that file read (to see its preview)
            Step::Set("23b-import-file", |st| {
                clear(st);
                if let Some(f) = std::env::var_os("APIFERRY_SHOTS_IMPORT") {
                    crate::ui::import::open_file(st, std::path::Path::new(&f));
                }
            }),
            Step::Set("24-new-collection", |st| {
                clear(st);
                st.modal = Some(Modal::NewCollection { name: String::new() });
            }),
            Step::Set("25-save-as", |st| {
                clear(st);
                if let Some(tab) = st.active {
                    st.modal = Some(Modal::SaveAs {
                        tab,
                        name: "Copy of request".into(),
                        collection: None,
                        parent: None,
                    });
                }
            }),
            Step::Set("03-update", |st| st.update = crate::update::Update::Available("0.2.6".into())),
            Step::Set("27-server-admin", admin),
            Step::Set("28-first-signin", |st| {
                clear(st);
                if let Some(me) = st.me.as_mut() {
                    me.must_change = true; // the bell opens "Choose your own password"
                }
            }),
            Step::Set("27b-admin-requests", |st| {
                admin(st);
                if let Some(crate::team::Dialog::Admin(a)) = st.team.dialog.as_mut() {
                    a.page = crate::team::AdminPage::Requests;
                }
            }),
            Step::Set("26-unsaved", |st| {
                clear(st);
                if let Some(tab) = st.active {
                    st.modal = Some(Modal::Unsaved(tab));
                }
            }),
        ];
        steps.push(Step::Set("29-closed", clear));
        for c in std::env::var("APIFERRY_SHOTS_CLICKS").unwrap_or_default().split(';') {
            let Some((name, xy)) = c.split_once(':') else { continue };
            let v: Vec<&str> = xy.split(',').collect();
            if let [x, y, rest @ ..] = v.as_slice() {
                if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                    steps.push(Step::Click(name.to_owned(), egui::pos2(x, y), rest.first() == Some(&"r")));
                }
            }
        }
        Some(Shots {
            dir,
            steps,
            at: 0,
            frames: 0,
            saved: Arc::new(AtomicBool::new(false)),
            asked: false,
        })
    }

    /// Clicks of the current step, put into this frame's input.
    pub fn input(&mut self, raw: &mut egui::RawInput) {
        if let Some(Step::Click(_, at, right)) = self.steps.get(self.at) {
            let button = if *right {
                egui::PointerButton::Secondary
            } else {
                egui::PointerButton::Primary
            };
            let ev = |pressed| egui::Event::PointerButton {
                pos: *at,
                button,
                pressed,
                modifiers: Default::default(),
            };
            match self.frames {
                0 => raw.events.push(egui::Event::PointerMoved(*at)),
                1 => raw.events.push(ev(true)),
                2 => raw.events.push(ev(false)),
                _ => {}
            }
        }
    }

    /// Before the frame is drawn: set up the step, picture it once it has settled, move on.
    pub fn step(&mut self, ctx: &egui::Context, st: &mut State) {
        ctx.request_repaint();
        if !matches!(st.screen, crate::state::Screen::Main) {
            return; // wait for the main screen
        }
        let Some(step) = self.steps.get(self.at) else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        if self.frames == 0 {
            if let Step::Set(_, f) = step {
                f(st);
            }
        }
        self.frames += 1;
        if self.frames == 12 && !self.asked {
            self.asked = true;
            let name = match step {
                Step::Set(n, _) => n.to_string(),
                Step::Click(n, ..) => format!("30-{n}"),
            };
            let path = self.dir.join(format!("{name}.ppm"));
            let saved = self.saved.clone();
            ctx.request_screenshot(move |img| {
                let [w, h] = img.resolution();
                let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
                for c in img.pixels() {
                    out.extend_from_slice(&[c.r(), c.g(), c.b()]);
                }
                let _ = std::fs::write(path, out);
                saved.store(true, Ordering::SeqCst);
            });
        }
        if self.asked && self.saved.swap(false, Ordering::SeqCst) {
            self.at += 1;
            self.frames = 0;
            self.asked = false;
        }
    }
}
