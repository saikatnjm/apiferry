//! The office network: the app talks to the server directly on the LAN when it can, and through
//! the public address (a tunnel) otherwise. The server tells a signed-in person its LAN address
//! and a key of their own; on the LAN the app asks for proof of that key before it sends its
//! session there, so another machine at the same address on some other network gets nothing.
use crate::api::{ApiError, ApiResult, AuthUser, S};
use crate::db;
use apiferry_core::sign::{hex, hmac, lan_proof};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

/// The server's own secret for LAN keys (made once, kept in the database).
fn secret(st: &crate::AppState) -> Result<String, ApiError> {
    let c = st.conn();
    if let Some(s) = db::setting(&c, "lan_secret")? {
        return Ok(s);
    }
    let mut b = [0u8; 32];
    getrandom::getrandom(&mut b)
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "random"))?;
    let s = hex(&b);
    db::set_setting(&c, "lan_secret", &s)?;
    Ok(s)
}

fn user_key(secret: &str, user: &str) -> String {
    hex(&hmac(secret.as_bytes(), format!("user {user}").as_bytes()))
}

/// The public address, as a tunnel or proxy on this machine (cloudflared, nginx) forwards it:
/// "https://host". Only from this machine itself, so nobody on the network can set it.
pub struct Public(Option<String>);

impl<S2: Send + Sync> axum::extract::FromRequestParts<S2> for Public {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S2,
    ) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
            .map(|c| c.0.ip());
        let header = |n: &str| {
            parts
                .headers
                .get(n)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
        };
        let https = header("x-forwarded-proto") == Some("https");
        let host = header("x-forwarded-host")
            .or_else(|| header("host"))
            .unwrap_or("");
        let fine = !host.is_empty()
            && host.len() <= 253
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-:[]".contains(&b));
        Ok(Public(
            (peer.is_some_and(|ip| ip.is_loopback()) && https && fine)
                .then(|| format!("https://{host}")),
        ))
    }
}

/// GET /api/lan (signed in): the server's LAN address, its public address when one has been
/// seen (for those who signed in on the LAN and later work from outside), and this person's key.
pub async fn info(State(st): S, AuthUser(u): AuthUser, Public(seen): Public) -> ApiResult<Value> {
    let key = user_key(&secret(&st)?, &u.id);
    let public = {
        let c = st.conn();
        let kept = db::setting(&c, "public_url")?;
        match seen {
            Some(p) if kept.as_deref() != Some(p.as_str()) => {
                db::set_setting(&c, "public_url", &p)?;
                Some(p)
            }
            _ => kept,
        }
    };
    let urls: Vec<String> = st.team_url.iter().cloned().collect();
    Ok(Json(
        json!({ "urls": urls, "public": public, "user": u.id, "key": key }),
    ))
}

#[derive(Deserialize)]
pub struct ProofQuery {
    user: String,
    nonce: String,
}

/// A request straight from the local network: a private address, not through a proxy or tunnel
/// (those connect from this machine itself, or add forwarding headers).
pub struct OnLan(bool);

impl<S2: Send + Sync> axum::extract::FromRequestParts<S2> for OnLan {
    type Rejection = std::convert::Infallible;
    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S2,
    ) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
            .map(|c| c.0.ip());
        let proxied = [
            "x-forwarded-for",
            "forwarded",
            "x-real-ip",
            "cf-connecting-ip",
        ]
        .iter()
        .any(|h| parts.headers.contains_key(*h));
        Ok(OnLan(!proxied && peer.is_some_and(private)))
    }
}

/// 10/8, 172.16/12, 192.168/16, 169.254/16, and IPv6 unique-local or link-local.
fn private(ip: std::net::IpAddr) -> bool {
    match ip.to_canonical() {
        std::net::IpAddr::V4(v) => v.is_private() || v.is_link_local(),
        std::net::IpAddr::V6(v) => {
            (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// GET /api/lan/proof?user=&nonce= (no session): proof this is the server that gave the key.
/// Answered only on the local network, so nobody can pass a check on to the real server
/// through its public address and pose as it somewhere else.
pub async fn proof(
    State(st): S,
    OnLan(on_lan): OnLan,
    Query(q): Query<ProofQuery>,
) -> ApiResult<Value> {
    if !on_lan {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "The LAN check works on the local network only.",
        ));
    }
    let ok = |s: &str, max: usize| {
        !s.is_empty()
            && s.len() <= max
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    if !ok(&q.user, 64) || !ok(&q.nonce, 64) || q.nonce.len() < 16 {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "Bad LAN check."));
    }
    let key = user_key(&secret(&st)?, &q.user);
    Ok(Json(json!({ "proof": lan_proof(&key, &q.nonce) })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_differ_per_person_and_server() {
        assert_ne!(user_key("s1", "a"), user_key("s1", "b"));
        assert_ne!(user_key("s1", "a"), user_key("s2", "a"));
        assert_eq!(user_key("s1", "a").len(), 64);
        // the proof depends on the nonce, so an old answer can't be replayed
        let k = user_key("s1", "a");
        assert_ne!(
            lan_proof(&k, "0123456789abcdef"),
            lan_proof(&k, "0123456789abcdeg")
        );
    }

    #[test]
    fn only_local_network_addresses_count() {
        for ip in [
            "192.168.15.55",
            "10.0.0.2",
            "172.20.1.1",
            "169.254.3.4",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.9",
        ] {
            assert!(private(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["127.0.0.1", "::1", "8.8.8.8", "172.32.0.1", "2606:4700::1"] {
            assert!(!private(ip.parse().unwrap()), "{ip}");
        }
    }
}
