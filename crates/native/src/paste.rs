//! Shift+Insert pastes on Linux, as it does in GTK apps and terminals (egui treats it as paste on
//! Windows only). Clipboard managers press it to paste: SuperV's default is Shift+Insert, so
//! without this, picking an entry from its history pasted nothing in Apiferry.
//!
//! Uses egui-winit's own clipboard (Wayland, then X11), already in the build through eframe.

use eframe::egui;

#[derive(Default)]
pub struct ShiftInsert {
    clip: Option<egui_winit::clipboard::Clipboard>,
}

impl ShiftInsert {
    /// Connect to the clipboard once the window exists (the first frame).
    pub fn attach(&mut self, frame: &eframe::Frame) {
        if self.clip.is_none() {
            use raw_window_handle::HasDisplayHandle;
            let display = frame.display_handle().ok().map(|d| d.as_raw());
            // SAFETY: the display belongs to the app's one window, which is open for as long
            // as the app (and so this clipboard) exists; egui-winit keeps its own the same way.
            self.clip = Some(unsafe { egui_winit::clipboard::Clipboard::new(display) });
        }
    }

    /// Turn Shift+Insert into a paste of the clipboard's text.
    pub fn input(&mut self, raw: &mut egui::RawInput) {
        let Some(clip) = self.clip.as_mut() else { return };
        for e in raw.events.iter_mut() {
            if let egui::Event::Key {
                key: egui::Key::Insert,
                pressed: true,
                modifiers,
                ..
            } = e
            {
                if is_shift_insert(*modifiers) {
                    if let Some(text) = clip.get().map(|t| t.replace("\r\n", "\n")).filter(|t| !t.is_empty()) {
                        *e = egui::Event::Paste(text);
                    }
                }
            }
        }
    }
}

fn is_shift_insert(m: egui::Modifiers) -> bool {
    m.shift && !m.ctrl && !m.alt && !m.command && !m.mac_cmd
}

#[cfg(test)]
mod tests {
    use eframe::egui::Modifiers;

    #[test]
    fn only_shift_insert_pastes() {
        assert!(super::is_shift_insert(Modifiers::SHIFT));
        assert!(!super::is_shift_insert(Modifiers::NONE));
        assert!(!super::is_shift_insert(Modifiers::SHIFT | Modifiers::CTRL));
        assert!(!super::is_shift_insert(Modifiers::CTRL));
    }
}
