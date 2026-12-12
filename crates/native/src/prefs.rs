//! The send settings from Settings > General, Proxy and Certificates, and the one place they
//! are applied: [`SendHook`] wraps the engine's send for the request tabs, the Runner and
//! scripts' `pm.sendRequest`. It adds the cookie jar, the proxy and certificates for the
//! request's host, the optional extra headers, trims body keys, and enforces the largest
//! response size.
use crate::cookiejar::{self, Shared};
use apiferry_core::{NetConfig, SendBody, SendRequest, SendResponse};
use serde::{Deserialize, Serialize};

/// Which proxy requests go through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    /// The system's proxy (HTTP_PROXY / HTTPS_PROXY / NO_PROXY).
    #[default]
    System,
    /// No proxy at all.
    Off,
    /// The proxy below.
    Custom,
}

/// A client certificate sent to one host (Settings > Certificates).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClientCert {
    /// "api.example.test" or "api.example.test:8443".
    pub host: String,
    /// PEM text of the certificate and of its private key.
    pub cert: String,
    pub key: String,
    /// The files they came from (shown only).
    pub cert_file: String,
    pub key_file: String,
}

/// Settings that change how requests are sent, kept with the app's settings on this device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Largest response kept, in MB (1 to 50).
    pub max_response_mb: u32,
    /// Add "Cache-Control: no-cache" to every request.
    pub send_no_cache: bool,
    /// Add a random "Apiferry-Token" header to every request (helps servers tell retries apart).
    pub send_token: bool,
    /// Trim spaces around keys and values of form bodies.
    pub trim_keys: bool,
    pub proxy: ProxyMode,
    /// "http://proxy.local:3128"
    pub proxy_url: String,
    pub proxy_user: String,
    pub proxy_pass: String,
    /// Hosts that skip the proxy, comma separated ("localhost,.corp.test").
    pub no_proxy: String,
    /// Extra trusted CA certificates (PEM) and the file they came from.
    pub ca_on: bool,
    pub ca_pem: String,
    pub ca_file: String,
    pub certs: Vec<ClientCert>,
    /// Domains whose cookies scripts may read and change (pm.cookies.jar()).
    pub script_cookie_domains: Vec<String>,
    /// Code snippet panel: the language last picked, and whether {{variables}} stay as they are.
    pub code_lang: String,
    pub code_keep_vars: bool,
    /// Offer an update when the team server runs a newer Apiferry (one button, nothing in the background).
    pub update_offer: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            max_response_mb: 50,
            send_no_cache: false,
            send_token: false,
            trim_keys: false,
            proxy: ProxyMode::System,
            proxy_url: String::new(),
            proxy_user: String::new(),
            proxy_pass: String::new(),
            no_proxy: String::new(),
            ca_on: false,
            ca_pem: String::new(),
            ca_file: String::new(),
            certs: vec![],
            script_cookie_domains: vec![],
            code_lang: "curl".into(),
            code_keep_vars: false,
            update_offer: true,
        }
    }
}

/// Percent-encode a user name or password for a proxy URL.
fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

impl Prefs {
    /// The proxy URL to use: "" (system), "none", or the custom proxy with its sign-in.
    pub fn proxy_url(&self) -> String {
        match self.proxy {
            ProxyMode::System => String::new(),
            ProxyMode::Off => "none".into(),
            ProxyMode::Custom => {
                let url = self.proxy_url.trim();
                let (scheme, rest) = url.split_once("://").unwrap_or(("http", url));
                if rest.trim_matches('/').is_empty() {
                    return String::new(); // still being typed: use the system proxy meanwhile
                }
                let auth = if self.proxy_user.is_empty() {
                    String::new()
                } else {
                    format!("{}:{}@", enc(&self.proxy_user), enc(&self.proxy_pass))
                };
                format!("{scheme}://{auth}{rest}")
            }
        }
    }

    /// Proxy and certificates for a request to `url`.
    pub fn net_for(&self, url: &str) -> NetConfig {
        let cert = self.cert_for(url);
        NetConfig {
            proxy: self.proxy_url(),
            no_proxy: if self.proxy == ProxyMode::Custom {
                self.no_proxy.trim().to_string()
            } else {
                String::new()
            },
            client_cert: cert.map(|c| c.cert.clone()).unwrap_or_default(),
            client_key: cert.map(|c| c.key.clone()).unwrap_or_default(),
            ca_pem: if self.ca_on { self.ca_pem.clone() } else { String::new() },
        }
    }

    /// The client certificate whose host (and port, when given) matches the URL.
    pub fn cert_for(&self, url: &str) -> Option<&ClientCert> {
        let hp = url.split_once("://").map(|x| x.1).unwrap_or(url);
        let hp = hp.split(['/', '?', '#']).next().unwrap_or("");
        let hp = hp.rsplit('@').next().unwrap_or(hp).to_ascii_lowercase();
        let (host, port) = match hp.rsplit_once(':') {
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) && !h.is_empty() => (h.to_string(), Some(p.to_string())),
            _ => (hp, None),
        };
        self.certs.iter().find(|c| {
            let ch = c.host.trim().to_ascii_lowercase();
            let ch = ch.split_once("://").map(|x| x.1.to_string()).unwrap_or(ch);
            match ch.rsplit_once(':') {
                Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h == host && Some(p) == port.as_deref(),
                _ => !ch.is_empty() && ch == host,
            }
        })
    }

    /// Whether scripts may use the cookies of `host`.
    pub fn script_may_use(&self, host: &str) -> bool {
        self.script_cookie_domains
            .iter()
            .any(|d| !d.trim().is_empty() && cookiejar::domain_matches(host, d.trim()))
    }
}

/// Everything a send needs besides the request: copied off the settings, so worker threads
/// own it.
#[derive(Clone, Default)]
pub struct SendHook {
    pub prefs: Prefs,
    /// The cookie jar (None: this request doesn't use it).
    pub jar: Option<Shared>,
}

impl SendHook {
    /// A hook for the app's settings, with or without the cookie jar.
    pub fn new(prefs: &Prefs, jar: Option<Shared>) -> SendHook {
        SendHook { prefs: prefs.clone(), jar }
    }

    /// Change the request as the settings say (before it is sent).
    pub fn prepare(&self, req: &mut SendRequest) {
        let p = &self.prefs;
        if p.trim_keys {
            if let SendBody::Form(f) | SendBody::Multipart(f) = &mut req.body {
                for (k, v) in f.iter_mut() {
                    *k = k.trim().to_string();
                    *v = v.trim().to_string();
                }
            }
        }
        let has = |hs: &[(String, String)], n: &str| hs.iter().any(|(k, _)| k.eq_ignore_ascii_case(n));
        if p.send_no_cache && !has(&req.headers, "cache-control") {
            req.headers.push(("Cache-Control".into(), "no-cache".into()));
        }
        if p.send_token && !has(&req.headers, "apiferry-token") {
            req.headers.push(("Apiferry-Token".into(), apiferry_core::resolve::new_uuid()));
        }
        if req.net.is_default() {
            req.net = p.net_for(&req.url);
        }
        if let Some(j) = &self.jar {
            let jar = cookiejar::lock(j).for_url(&req.url, crate::state::now_ms());
            add_cookies(&mut req.headers, &jar);
        }
    }

    /// Keep the cookies the response set; refuse a response over the size limit.
    pub fn finish(&self, url: &str, res: Result<SendResponse, String>) -> Result<SendResponse, String> {
        let r = res?;
        let max = u64::from(self.prefs.max_response_mb.clamp(1, 50)) * 1_000_000;
        if r.size > max {
            return Err(format!(
                "The response is {}, more than the {} MB limit (Settings > General).",
                crate::ui::human_size(r.size),
                self.prefs.max_response_mb
            ));
        }
        if let Some(j) = &self.jar {
            let mut jar = cookiejar::lock(j);
            if jar.store_from(url, &r.headers, crate::state::now_ms()) {
                jar.save();
            }
        }
        Ok(r)
    }

    /// What pm.cookies.jar() may see: the allowed domains and their cookies.
    pub fn script_jar(&self) -> crate::script::JarAccess {
        let allowed: Vec<String> = self
            .prefs
            .script_cookie_domains
            .iter()
            .map(|d| d.trim().to_ascii_lowercase())
            .filter(|d| !d.is_empty())
            .collect();
        let cookies = match (&self.jar, allowed.is_empty()) {
            (Some(j), false) => cookiejar::lock(j)
                .list
                .iter()
                .filter(|c| self.prefs.script_may_use(&c.domain))
                .cloned()
                .collect(),
            _ => vec![],
        };
        crate::script::JarAccess { allowed, cookies }
    }

    /// Apply what pm.cookies.jar() changed (only for allowed domains), and save the jar.
    pub fn apply_jar_ops(&self, ops: &[crate::script::JarOp]) {
        use crate::script::JarOp;
        let Some(j) = &self.jar else { return };
        if ops.is_empty() {
            return;
        }
        let now = crate::state::now_ms();
        let mut jar = cookiejar::lock(j);
        for op in ops {
            match op {
                JarOp::Set { host, name, value } if self.prefs.script_may_use(host) => jar.put(
                    cookiejar::Cookie {
                        domain: host.clone(),
                        path: "/".into(),
                        name: name.clone(),
                        value: value.clone(),
                        expires: None,
                        secure: false,
                        http_only: false,
                        host_only: true,
                    },
                    now,
                ),
                JarOp::Unset { host, name } if self.prefs.script_may_use(host) => jar.list.retain(|c| {
                    !(c.name == *name
                        && if c.host_only {
                            *host == c.domain
                        } else {
                            cookiejar::domain_matches(host, &c.domain)
                        })
                }),
                JarOp::Clear { host } if self.prefs.script_may_use(host) => jar.list.retain(|c| {
                    !(if c.host_only {
                        *host == c.domain
                    } else {
                        cookiejar::domain_matches(host, &c.domain)
                    })
                }),
                _ => {}
            }
        }
        jar.save();
    }

    /// Send on the runtime (blocking: call on a worker thread).
    pub fn send(&self, rt: &tokio::runtime::Handle, mut req: SendRequest) -> Result<SendResponse, String> {
        self.prepare(&mut req);
        let url = req.url.clone();
        let res = rt.block_on(apiferry_core::engine::send(req));
        self.finish(&url, res)
    }
}

/// Add jar cookies to the request's Cookie header, without repeating a name it already has.
fn add_cookies(headers: &mut Vec<(String, String)>, jar: &[(String, String)]) {
    if jar.is_empty() {
        return;
    }
    match headers.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case("cookie")) {
        Some((_, v)) => {
            let have: Vec<String> = v
                .split(';')
                .filter_map(|p| p.split_once('=').map(|(k, _)| k.trim().to_string()))
                .collect();
            for (k, val) in jar.iter().filter(|(k, _)| !have.contains(k)) {
                if !v.trim().is_empty() {
                    v.push_str("; ");
                }
                v.push_str(&format!("{k}={val}"));
            }
        }
        None => headers.push((
            "Cookie".into(),
            jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_proxy_carries_its_sign_in() {
        let mut p = Prefs {
            proxy: ProxyMode::Custom,
            proxy_url: "proxy.test:3128".into(),
            proxy_user: "me".into(),
            proxy_pass: "p@ss word".into(),
            no_proxy: " localhost ".into(),
            ..Default::default()
        };
        assert_eq!(p.proxy_url(), "http://me:p%40ss%20word@proxy.test:3128");
        assert_eq!(p.net_for("http://x.test").no_proxy, "localhost");
        p.proxy_url = "http://".into();
        assert_eq!(p.proxy_url(), "");
        p.proxy = ProxyMode::Off;
        assert_eq!(p.proxy_url(), "none");
        p.proxy = ProxyMode::System;
        assert!(p.net_for("http://x.test").is_default());
    }

    #[test]
    fn client_certificate_by_host_and_port() {
        let p = Prefs {
            certs: vec![
                ClientCert {
                    host: "a.test:8443".into(),
                    cert: "A".into(),
                    ..Default::default()
                },
                ClientCert {
                    host: "https://b.test".into(),
                    cert: "B".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        assert_eq!(p.cert_for("https://a.test:8443/x").map(|c| c.cert.as_str()), Some("A"));
        assert!(p.cert_for("https://a.test/x").is_none());
        assert_eq!(p.cert_for("https://user@B.test/y?z").map(|c| c.cert.as_str()), Some("B"));
        assert_eq!(p.net_for("https://b.test").client_cert, "B");
    }

    #[test]
    fn prepare_adds_headers_and_trims() {
        let hook = SendHook::new(
            &Prefs {
                send_no_cache: true,
                send_token: true,
                trim_keys: true,
                ..Default::default()
            },
            None,
        );
        let mut req = SendRequest {
            url: "http://x.test".into(),
            body: SendBody::Form(vec![(" a ".into(), " 1 ".into())]),
            ..Default::default()
        };
        hook.prepare(&mut req);
        assert!(req.headers.iter().any(|(k, v)| k == "Cache-Control" && v == "no-cache"));
        assert!(req.headers.iter().any(|(k, v)| k == "Apiferry-Token" && v.len() == 36));
        assert_eq!(req.body, SendBody::Form(vec![("a".into(), "1".into())]));
    }

    #[test]
    fn jar_cookies_join_the_cookie_header() {
        let mut hs = vec![("Cookie".to_string(), "a=mine".to_string())];
        add_cookies(&mut hs, &[("a".into(), "jar".into()), ("b".into(), "2".into())]);
        assert_eq!(hs[0].1, "a=mine; b=2");
        let mut hs = vec![];
        add_cookies(&mut hs, &[("b".into(), "2".into())]);
        assert_eq!(hs, vec![("Cookie".to_string(), "b=2".to_string())]);
    }

    #[test]
    fn responses_over_the_limit_are_refused() {
        let hook = SendHook::new(
            &Prefs {
                max_response_mb: 1,
                ..Default::default()
            },
            None,
        );
        let r = SendResponse {
            size: 2_000_000,
            ..Default::default()
        };
        assert!(hook.finish("http://x.test", Ok(r)).is_err());
        let ok = SendResponse {
            size: 10,
            ..Default::default()
        };
        assert!(hook.finish("http://x.test", Ok(ok)).is_ok());
    }

    #[test]
    fn scripts_reach_listed_domains_only() {
        let p = Prefs {
            script_cookie_domains: vec!["example.test".into()],
            ..Default::default()
        };
        assert!(p.script_may_use("api.example.test"));
        assert!(!p.script_may_use("other.test"));
    }
}
