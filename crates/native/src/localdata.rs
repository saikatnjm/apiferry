//! Values kept "Only on this device": a request's body, auth or single header and parameter
//! values that its marker (`settings.private`, see apiferry_core::private) keeps back. They live
//! in one small file in the app's config folder, keyed by connection and request id, and are
//! never sent to the server: saving sends the request with them emptied and keeps them here,
//! and every copy that comes from the server gets them put back. The file is read only once a
//! request with a marker shows up.
use apiferry_core::private::Kept;
use apiferry_core::{Item, ItemData, RequestData};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const FILE: &str = "device-values.json";

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    /// "<connection>|<request id>" -> values.
    kept: HashMap<String, Kept>,
    /// The one-line explanation was read.
    seen: bool,
}

/// This device's kept-back values (loaded on first need).
#[derive(Default)]
pub struct DeviceValues {
    store: Option<Store>,
}

impl DeviceValues {
    fn store(&mut self) -> &mut Store {
        // (tests never touch the real config folder)
        self.store
            .get_or_insert_with(|| if cfg!(test) { Store::default() } else { crate::persist::load(FILE) })
    }

    fn save(&mut self) {
        if let (Some(s), false) = (&self.store, cfg!(test)) {
            crate::persist::save(FILE, s);
        }
    }

    /// Put this device's values into requests that keep something back.
    pub fn overlay(&mut self, conn: &str, items: &mut [Item]) {
        for it in items.iter_mut() {
            if let ItemData::Request(r) = &mut it.data {
                if !r.settings.private.is_empty() {
                    if let Some(k) = self.store().kept.get(&format!("{conn}|{}", it.id)) {
                        r.merge_private(k);
                    }
                }
            }
        }
    }

    /// Keep a request's kept-back values here; returns the copy for the server.
    pub fn keep(&mut self, conn: &str, id: &str, req: &RequestData) -> RequestData {
        let (shared, kept) = req.split_private();
        let key = format!("{conn}|{id}");
        // nothing marked and nothing stored: don't even read the file
        if req.settings.private.is_empty() && self.store.as_ref().is_none_or(|s| !s.kept.contains_key(&key)) {
            return shared;
        }
        let s = self.store();
        let changed = if req.settings.private.is_empty() {
            s.kept.remove(&key).is_some()
        } else if s.kept.get(&key) != Some(&kept) {
            s.kept.insert(key, kept);
            true
        } else {
            false
        };
        if changed {
            self.save();
        }
        shared
    }

    /// Whether the one-line explanation still needs showing.
    pub fn explain(&mut self) -> bool {
        !self.store().seen
    }

    pub fn explained(&mut self) {
        self.store().seen = true;
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use apiferry_core::{Auth, KV};

    fn item(r: RequestData) -> Item {
        Item {
            id: "r1".into(),
            collection_id: "c".into(),
            parent_id: None,
            name: "Login".into(),
            sort: 1.0,
            data: ItemData::Request(r),
            rev: 2,
            updated_by: String::new(),
            updated_at: 0,
        }
    }

    #[test]
    fn saved_values_stay_here_and_come_back_on_every_server_copy() {
        let mut full = RequestData {
            headers: vec![KV::new("X-Key", "abc"), KV::new("Accept", "*/*")],
            auth: Auth::Bearer { token: "zq9".into() },
            ..Default::default()
        };
        full.settings.private.auth = true;
        full.settings.private.headers = vec!["x-key".into()];
        let mut dv = DeviceValues::default();
        let shared = dv.keep("srv", "r1", &full);
        assert!(!serde_json::to_string(&shared).unwrap().contains("zq9"));
        // the server's copy (and a teammate's later save of it) gets the values back here...
        let mut items = vec![item(shared.clone())];
        dv.overlay("srv", &mut items);
        assert_eq!(items[0].data, ItemData::Request(full.clone()));
        // ...but not on another server
        let mut items = vec![item(shared.clone())];
        dv.overlay("other", &mut items);
        assert_eq!(items[0].data, ItemData::Request(shared.clone()));
        // shared again: the stored values go, the server gets everything
        let mut open = full.clone();
        open.settings.private = Default::default();
        assert_eq!(dv.keep("srv", "r1", &open), open);
        assert!(!dv.store().kept.contains_key("srv|r1"));
    }
}
