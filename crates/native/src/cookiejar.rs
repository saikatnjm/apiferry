//! The cookie jar, as in Postman: cookies a response sets are kept per domain and sent back
//! with later requests to that domain (port of crates/web/src/cookies.rs). Kept in
//! `cookies.json` in the app's config folder, loaded the first time a request is sent or the
//! Cookies dialog opens. Small and simple: domain and path matching, expiry, Secure.
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Most cookies kept; the oldest go first.
const MAX: usize = 300;
const FILE: &str = "cookies.json";

/// One stored cookie.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cookie {
    pub domain: String,
    pub path: String,
    pub name: String,
    pub value: String,
    /// Unix ms; None: a session cookie (kept until deleted here).
    #[serde(default)]
    pub expires: Option<u64>,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    /// Set without a Domain attribute: sent to exactly that host, not its subdomains.
    #[serde(default)]
    pub host_only: bool,
}

impl Cookie {
    /// The cookie written as a Set-Cookie line (what the dialog edits).
    pub fn to_line(&self) -> String {
        let mut s = format!("{}={}; Path={}", self.name, self.value, self.path);
        if !self.host_only {
            s.push_str(&format!("; Domain={}", self.domain));
        }
        if let Some(e) = self.expires {
            s.push_str(&format!("; Expires={}", http_date(e)));
        }
        if self.secure {
            s.push_str("; Secure");
        }
        if self.http_only {
            s.push_str("; HttpOnly");
        }
        s
    }
}

/// The jar: every cookie, in the order they were set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Jar {
    pub list: Vec<Cookie>,
}

/// The jar shared with the worker threads that send requests.
pub type Shared = Arc<Mutex<Jar>>;

/// Lock the jar, even after a panic elsewhere (the data is still usable).
pub fn lock(j: &Shared) -> std::sync::MutexGuard<'_, Jar> {
    j.lock().unwrap_or_else(|e| e.into_inner())
}

impl Jar {
    /// Read the jar from disk, dropping expired cookies.
    pub fn load() -> Jar {
        let mut j: Jar = crate::persist::load(FILE);
        j.purge(crate::state::now_ms());
        j
    }

    /// Write the jar to disk (the newest `MAX` cookies).
    pub fn save(&self) {
        let start = self.list.len().saturating_sub(MAX);
        crate::persist::save(FILE, &self.list[start..].to_vec());
    }

    /// Drop expired cookies.
    pub fn purge(&mut self, now: u64) {
        self.list.retain(|c| c.expires.is_none_or(|e| e > now));
    }

    /// The domains that have cookies, sorted.
    pub fn domains(&self) -> Vec<String> {
        let mut d: Vec<String> = self.list.iter().map(|c| c.domain.clone()).collect();
        d.sort();
        d.dedup();
        d
    }

    /// The cookies a request to `url` carries, as (name, value), in jar order.
    pub fn for_url(&self, url: &str, now: u64) -> Vec<(String, String)> {
        let Some((https, host, path)) = parts(url) else { return vec![] };
        self.list
            .iter()
            .filter(|c| c.expires.is_none_or(|e| e > now))
            .filter(|c| {
                if c.host_only {
                    host == c.domain
                } else {
                    domain_matches(&host, &c.domain)
                }
            })
            .filter(|c| path_matches(&path, &c.path) && (!c.secure || https))
            .map(|c| (c.name.clone(), c.value.clone()))
            .collect()
    }

    /// The Cookie header for a request, if the jar has any for it.
    #[cfg(test)]
    pub fn header_for(&self, url: &str, now: u64) -> Option<String> {
        let list = self.for_url(url, now);
        (!list.is_empty()).then(|| list.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "))
    }

    /// Put a cookie in, replacing one with the same domain, path and name. An expiry in the
    /// past deletes it instead.
    pub fn put(&mut self, c: Cookie, now: u64) {
        self.list
            .retain(|x| !(x.domain == c.domain && x.path == c.path && x.name == c.name));
        if c.expires.is_none_or(|e| e > now) {
            self.list.push(c);
        }
    }

    /// Keep the cookies a response from `url` sets. True when the jar changed.
    pub fn store_from(&mut self, url: &str, headers: &[(String, String)], now: u64) -> bool {
        let Some((_, host, path)) = parts(url) else { return false };
        let mut changed = false;
        for (_, v) in headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie")) {
            if let Some(c) = parse_set_cookie(v, &host, &path, now) {
                self.put(c, now);
                changed = true;
            }
        }
        changed
    }

    /// Remove one cookie.
    pub fn remove(&mut self, domain: &str, path: &str, name: &str) {
        self.list.retain(|x| !(x.domain == domain && x.path == path && x.name == name));
    }

    /// Remove every cookie of a domain.
    pub fn remove_domain(&mut self, domain: &str) {
        self.list.retain(|x| x.domain != domain);
    }
}

/// (scheme is https, host, path) of a URL, loosely.
pub fn parts(url: &str) -> Option<(bool, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..end];
    let host = auth.rsplit('@').next()?;
    let host = if host.starts_with('[') {
        host.split(']').next()?.trim_start_matches('[')
    } else {
        host.split(':').next()?
    };
    let path = rest[end..].split(['?', '#']).next().unwrap_or("");
    let path = if path.is_empty() { "/" } else { path };
    Some((scheme.eq_ignore_ascii_case("https"), host.to_ascii_lowercase(), path.to_string()))
}

/// `host` is `domain` or one of its subdomains.
pub fn domain_matches(host: &str, domain: &str) -> bool {
    let d = domain.trim_start_matches('.');
    host == d || host.ends_with(&format!(".{d}"))
}

fn path_matches(path: &str, cpath: &str) -> bool {
    path == cpath || (path.starts_with(cpath) && (cpath.ends_with('/') || path[cpath.len()..].starts_with('/')))
}

/// Parse one Set-Cookie header value for a response from `host` / `req_path`.
pub fn parse_set_cookie(line: &str, host: &str, req_path: &str, now: u64) -> Option<Cookie> {
    let mut it = line.split(';');
    let (name, value) = it.next()?.split_once('=')?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    let default_path = match req_path.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => req_path[..i].to_string(),
    };
    let mut c = Cookie {
        domain: host.to_string(),
        path: default_path,
        name: name.into(),
        value: value.trim().into(),
        expires: None,
        secure: false,
        http_only: false,
        host_only: true,
    };
    let mut max_age: Option<i64> = None;
    for attr in it {
        let (k, v) = attr.split_once('=').map(|(k, v)| (k.trim(), v.trim())).unwrap_or((attr.trim(), ""));
        match k.to_ascii_lowercase().as_str() {
            "domain" if !v.is_empty() => {
                let d = v.trim_start_matches('.').to_ascii_lowercase();
                // a site may only set cookies for itself or a parent domain, never for a
                // whole top-level domain ("test", "com"), and an IP address only for itself
                let ip = host.parse::<std::net::IpAddr>().is_ok();
                if !domain_matches(host, &d) || (d != host && (ip || !d.contains('.'))) {
                    return None;
                }
                c.domain = d;
                c.host_only = false;
            }
            "path" if v.starts_with('/') => c.path = v.into(),
            "secure" => c.secure = true,
            "httponly" => c.http_only = true,
            "max-age" => max_age = v.parse().ok(),
            "expires" => c.expires = parse_http_date(v),
            _ => {}
        }
    }
    if let Some(m) = max_age {
        c.expires = Some(if m <= 0 {
            0
        } else {
            now.saturating_add((m as u64).saturating_mul(1000))
        });
    }
    Some(c)
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

/// Days since 1970-01-01 of a calendar date (Howard Hinnant's days_from_civil).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The calendar date of a day number (inverse of `days_from_civil`).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Parse a cookie date ("Wed, 21 Oct 2015 07:28:00 GMT", "Wednesday, 21-Oct-15 07:28:00 GMT",
/// "Wed Oct 21 07:28:00 2015") into unix ms. Loose, like browsers: finds a time, a day, a
/// month name and a year in any order.
pub fn parse_http_date(s: &str) -> Option<u64> {
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    for tok in s.split([' ', ',', '-', '\t']).filter(|t| !t.is_empty()) {
        if time.is_none() && tok.contains(':') {
            let n: Vec<i64> = tok.split(':').filter_map(|x| x.parse().ok()).collect();
            if n.len() == 3 {
                time = Some((n[0], n[1], n[2]));
                continue;
            }
        }
        let low = tok.to_ascii_lowercase();
        if month.is_none() {
            if let Some(m) = MONTHS.iter().position(|m| low.starts_with(m)) {
                month = Some(m as i64 + 1);
                continue;
            }
        }
        if let Ok(n) = tok.parse::<i64>() {
            if day.is_none() && tok.len() <= 2 && (1..=31).contains(&n) {
                day = Some(n);
            } else if year.is_none() {
                year = Some(match n {
                    0..=69 => 2000 + n,
                    70..=99 => 1900 + n,
                    _ => n,
                });
            }
        }
    }
    let (h, mi, se) = time?;
    let (d, m, y) = (day?, month?, year?);
    if y < 1601 || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let y = y.min(9999); // later years overflow the sum below; 9999 is "forever" anyway
    let secs = days_from_civil(y, m, d) * 86_400 + h * 3600 + mi * 60 + se;
    u64::try_from(secs).ok().map(|s| s * 1000)
}

/// A unix ms time as an HTTP date ("Wed, 21 Oct 2015 07:28:00 GMT").
pub fn http_date(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let month = MONTHS[(m - 1) as usize];
    let month = format!("{}{}", month[..1].to_ascii_uppercase(), &month[1..]);
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        d,
        month,
        y,
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_700_000_000_000;

    #[test]
    fn dates_round_trip() {
        let t = parse_http_date("Wed, 21 Oct 2015 07:28:00 GMT");
        assert_eq!(t, Some(1_445_412_480_000));
        assert_eq!(http_date(1_445_412_480_000), "Wed, 21 Oct 2015 07:28:00 GMT");
        assert_eq!(parse_http_date("Wednesday, 21-Oct-15 07:28:00 GMT"), t);
        assert_eq!(parse_http_date("Wed Oct 21 07:28:00 2015"), t);
        assert_eq!(parse_http_date("not a date"), None);
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        // a far-off year means "keep it", not an overflow
        let far = parse_http_date("Wed, 21 Oct 9999999999999999 07:28:00 GMT");
        assert!(far.is_some_and(|f| f > t.unwrap_or(0)), "{far:?}");
    }

    #[test]
    fn set_cookie_attributes() {
        let c = parse_set_cookie(
            "sid=abc; Path=/api; Domain=.example.test; Secure; HttpOnly; Max-Age=60",
            "www.example.test",
            "/x",
            NOW,
        );
        let c = c.expect("parsed");
        assert_eq!((c.name.as_str(), c.value.as_str(), c.path.as_str()), ("sid", "abc", "/api"));
        assert_eq!(c.domain, "example.test");
        assert!(c.secure && c.http_only && !c.host_only);
        assert_eq!(c.expires, Some(NOW + 60_000));
        // another site can't set a cookie for this one
        assert!(parse_set_cookie("a=1; Domain=other.test", "www.example.test", "/", NOW).is_none());
        // default path is the request path's folder
        let d = parse_set_cookie("a=1", "h.test", "/one/two", NOW).expect("parsed");
        assert!(d.host_only && d.path == "/one");
    }

    #[test]
    fn jar_sends_matching_cookies_only() {
        let mut j = Jar::default();
        let hs = vec![
            ("Set-Cookie".to_string(), "a=1; Path=/".to_string()),
            ("set-cookie".to_string(), "b=2; Path=/api; Secure".to_string()),
            ("set-cookie".to_string(), "c=3; Domain=example.test; Path=/".to_string()),
        ];
        assert!(j.store_from("http://www.example.test/login", &hs, NOW));
        assert_eq!(j.header_for("http://www.example.test/", NOW).as_deref(), Some("a=1; c=3"));
        assert_eq!(
            j.header_for("https://www.example.test/api/v1", NOW).as_deref(),
            Some("a=1; b=2; c=3")
        );
        // a=1 was host-only; c=3 goes to subdomains of example.test
        assert_eq!(j.header_for("http://api.example.test/", NOW).as_deref(), Some("c=3"));
        assert_eq!(j.header_for("http://elsewhere.test/", NOW), None);
        assert_eq!(j.domains(), vec!["example.test".to_string(), "www.example.test".to_string()]);
    }

    #[test]
    fn expiry_in_the_past_deletes() {
        let mut j = Jar::default();
        j.store_from("http://h.test/", &[("Set-Cookie".into(), "a=1".into())], NOW);
        assert_eq!(j.list.len(), 1);
        j.store_from("http://h.test/", &[("Set-Cookie".into(), "a=; Max-Age=0".into())], NOW);
        assert!(j.list.is_empty());
    }

    #[test]
    fn a_cookie_line_parses_back() {
        let c = parse_set_cookie(
            "k=v; Domain=h.test; Path=/p; Expires=Wed, 21 Oct 2037 07:28:00 GMT; Secure",
            "h.test",
            "/",
            NOW,
        )
        .expect("parsed");
        let again = parse_set_cookie(&c.to_line(), "h.test", "/", NOW).expect("parsed");
        assert_eq!(c, again);
    }

    #[test]
    fn a_huge_max_age_keeps_the_cookie() {
        let c = parse_set_cookie("a=1; Max-Age=9223372036854775807", "h.test", "/", NOW).expect("parsed");
        assert!(c.expires.is_some_and(|e| e > NOW), "{:?}", c.expires);
    }

    #[test]
    fn a_cookie_cant_be_set_for_a_whole_top_level_domain_or_another_ip() {
        // "Domain=test" would send it to every *.test site
        assert!(parse_set_cookie("a=1; Domain=test", "h.test", "/", NOW).is_none());
        assert!(parse_set_cookie("a=1; Domain=.com", "shop.example.com", "/", NOW).is_none());
        // an IP address is only ever its own domain
        assert!(parse_set_cookie("a=1; Domain=0.0.5", "10.0.0.5", "/", NOW).is_none());
        assert!(parse_set_cookie("a=1; Domain=10.0.0.5", "10.0.0.5", "/", NOW).is_some());
        // a single-label host may name itself
        assert!(parse_set_cookie("a=1; Domain=localhost", "localhost", "/", NOW).is_some());
    }

    #[test]
    fn url_parts() {
        assert_eq!(
            parts("https://u:p@Host.test:8443/a/b?q#f"),
            Some((true, "host.test".into(), "/a/b".into()))
        );
        assert_eq!(parts("http://[::1]:80").map(|p| p.1).as_deref(), Some("::1"));
        assert_eq!(parts("nope"), None);
    }
}
