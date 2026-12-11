//! "Only on this device": parts of a request whose values stay on the computer of whoever
//! typed them. The request carries only a marker ([`Private`], in its settings) saying which
//! parts are kept back; the values themselves are never sent to the server. The app keeps them
//! in a local file ([`Kept`]) and puts them back when the request comes in.
use crate::model::{Auth, Body, RequestData, KV};
use crate::resolve::url_with_params;
use serde::{Deserialize, Serialize};

/// Which parts of a request keep their values on each person's own computer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Private {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub body: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auth: bool,
    /// Header names (any case).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<String>,
    /// Query parameter names.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<String>,
    /// Who first kept something back (shown to teammates).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub by: String,
}

impl Private {
    pub fn is_empty(&self) -> bool {
        !self.body && !self.auth && self.headers.is_empty() && self.params.is_empty()
    }
    pub fn header(&self, key: &str) -> bool {
        !key.is_empty() && self.headers.iter().any(|h| h.eq_ignore_ascii_case(key))
    }
    pub fn param(&self, key: &str) -> bool {
        !key.is_empty() && self.params.iter().any(|p| p == key)
    }
}

/// The values a request keeps on this device.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Body>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<Auth>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<(String, String)>,
}

/// A body with its content emptied (the kind stays, and form keys stay).
fn blank_body(b: &Body) -> Body {
    match b.clone() {
        Body::Raw { lang, .. } => Body::Raw { text: String::new(), lang },
        Body::GraphQl { .. } => Body::GraphQl { query: String::new(), variables: String::new() },
        Body::UrlEncoded { mut fields } => {
            fields.iter_mut().for_each(|f| f.value.clear());
            Body::UrlEncoded { fields }
        }
        Body::FormData { mut fields } => {
            fields.iter_mut().for_each(|f| {
                f.value.clear();
                f.data.clear();
            });
            Body::FormData { fields }
        }
        Body::Binary { .. } => Body::Binary { file_name: String::new(), data: String::new() },
        Body::None => Body::None,
    }
}

/// An auth with its secrets emptied (the type and the plain settings stay).
fn blank_auth(a: &Auth) -> Auth {
    let e = String::new;
    match a.clone() {
        Auth::Bearer { .. } => Auth::Bearer { token: e() },
        Auth::Basic { .. } => Auth::Basic { username: e(), password: e() },
        Auth::ApiKey { key, location, .. } => Auth::ApiKey { key, value: e(), location },
        Auth::Digest { .. } => Auth::Digest { username: e(), password: e() },
        Auth::OAuth2 { grant, token_url, client_id, scope, client_auth, header_prefix, .. } => {
            Auth::OAuth2 { grant, token_url, client_id, client_secret: e(), scope, username: e(), password: e(), client_auth, header_prefix, access_token: e() }
        }
        Auth::AwsV4 { region, service, .. } => Auth::AwsV4 { access_key: e(), secret_key: e(), session_token: e(), region, service },
        other => other,
    }
}

fn same_kind<T>(a: &T, b: &T) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// Rows whose key `hit`s: take their values out (in order), leaving them empty.
fn take_rows(rows: &mut [KV], hit: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    rows.iter_mut().filter(|r| hit(&r.key)).map(|r| (r.key.clone(), std::mem::take(&mut r.value))).collect()
}

/// Put kept values back into rows with the same key, in order.
fn put_rows(rows: &mut [KV], kept: &[(String, String)], same: impl Fn(&str, &str) -> bool) {
    let mut used = vec![false; kept.len()];
    for r in rows.iter_mut() {
        if let Some(i) = (0..kept.len()).find(|&i| !used[i] && same(&kept[i].0, &r.key)) {
            used[i] = true;
            r.value = kept[i].1.clone();
        }
    }
}

impl RequestData {
    /// Split into what the team gets (the kept-back values emptied) and what stays here.
    /// A request with nothing kept back is returned as it is.
    pub fn split_private(&self) -> (RequestData, Kept) {
        let mark = &self.settings.private;
        let mut shared = self.clone();
        let mut kept = Kept::default();
        if mark.is_empty() {
            return (shared, kept);
        }
        if mark.body && shared.body != Body::None {
            shared.body = blank_body(&self.body);
            kept.body = Some(self.body.clone());
        }
        if mark.auth {
            shared.auth = blank_auth(&self.auth);
            if shared.auth != self.auth {
                kept.auth = Some(self.auth.clone());
            }
        }
        kept.headers = take_rows(&mut shared.headers, |k| mark.header(k));
        kept.params = take_rows(&mut shared.params, |k| mark.param(k));
        if !kept.params.is_empty() && shared.url.contains('?') {
            shared.url = url_with_params(&shared.url, &shared.params);
        }
        (shared, kept)
    }

    /// Empty the kept-back values (what the server does with anything it is sent).
    pub fn strip_private(&mut self) {
        if !self.settings.private.is_empty() {
            *self = self.split_private().0;
        }
    }

    /// Put this device's values back where the marker says (parts whose kind a teammate
    /// changed meanwhile, e.g. another body type, stay as they came).
    pub fn merge_private(&mut self, kept: &Kept) {
        let mark = self.settings.private.clone();
        if let Some(b) = kept.body.as_ref().filter(|b| mark.body && same_kind(*b, &self.body)) {
            self.body = b.clone();
        }
        if let Some(a) = kept.auth.as_ref().filter(|a| mark.auth && same_kind(*a, &self.auth)) {
            self.auth = a.clone();
        }
        let hs: Vec<_> = kept.headers.iter().filter(|(k, _)| mark.header(k)).cloned().collect();
        put_rows(&mut self.headers, &hs, |a, b| a.eq_ignore_ascii_case(b));
        let ps: Vec<_> = kept.params.iter().filter(|(k, _)| mark.param(k)).cloned().collect();
        if !ps.is_empty() {
            put_rows(&mut self.params, &ps, |a, b| a == b);
            if self.url.contains('?') {
                self.url = url_with_params(&self.url, &self.params);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req() -> RequestData {
        let mut r = RequestData {
            method: "POST".into(),
            url: "https://h.test/pets?limit=5&token=abc".into(),
            params: vec![KV::new("limit", "5"), KV::new("token", "abc")],
            headers: vec![KV::new("X-Key", "s3cret"), KV::new("Accept", "*/*")],
            auth: Auth::Bearer { token: "zq9".into() },
            body: Body::Raw { text: "{\"pw\":1}".into(), lang: "json".into() },
            ..Default::default()
        };
        r.settings.private = Private { body: true, auth: true, headers: vec!["x-key".into()], params: vec!["token".into()], by: "Ann".into() };
        r
    }

    #[test]
    fn kept_values_never_reach_the_shared_copy_and_come_back() {
        let full = req();
        let (shared, kept) = full.split_private();
        let text = serde_json::to_string(&shared).unwrap();
        for secret in ["s3cret", "zq9", "abc", "pw"] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        assert_eq!(shared.url, "https://h.test/pets?limit=5&token=");
        assert_eq!(shared.headers[1].value, "*/*");
        assert_eq!(shared.settings.private, full.settings.private, "the marker travels");
        let mut back = shared.clone();
        back.merge_private(&kept);
        assert_eq!(back, full);
        // the server's own clean-up gives the same shared copy
        let mut s = full.clone();
        s.strip_private();
        assert_eq!(s, shared);
    }

    #[test]
    fn a_part_a_teammate_changed_the_kind_of_stays_theirs() {
        let (mut shared, kept) = req().split_private();
        shared.body = Body::UrlEncoded { fields: vec![KV::new("a", "")] };
        shared.auth = Auth::None;
        shared.merge_private(&kept);
        assert_eq!(shared.body, Body::UrlEncoded { fields: vec![KV::new("a", "")] });
        assert_eq!(shared.auth, Auth::None);
        assert_eq!(shared.headers[0].value, "s3cret");
    }

    #[test]
    fn nothing_marked_changes_nothing_and_the_marker_reads_back() {
        let r = RequestData::default();
        assert_eq!(r.split_private(), (r.clone(), Kept::default()));
        let p: Private = serde_json::from_str(r#"{"auth":true}"#).unwrap();
        assert!(p.auth && !p.body);
        assert_eq!(serde_json::to_string(&Private::default()).unwrap(), "{}");
    }
}
