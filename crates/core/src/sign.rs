//! Request signing the engine does at send time: HTTP Digest (answers the server's 401
//! challenge) and AWS Signature Version 4. Pure functions, so they are tested offline.
use sha2::{Digest as _, Sha256};

// ---------- MD5 (RFC 1321): only for Digest auth, which still commonly uses it ----------
pub fn md5(input: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32).collect();
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let mut msg = input.to_vec();
    let bits = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = chunk.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    for (i, v) in [a0, b0, c0, d0].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    out
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn sha256(b: &[u8]) -> Vec<u8> {
    Sha256::digest(b).to_vec()
}

/// HMAC-SHA256.
pub fn hmac(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut k = if key.len() > 64 { sha256(key) } else { key.to_vec() };
    k.resize(64, 0);
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).chain(msg.iter().copied()).collect();
    let inner = sha256(&ipad);
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).chain(inner).collect();
    sha256(&opad)
}

// ---------- office network (LAN) check ----------

/// The team server's answer to a LAN check: proof it holds this person's LAN key (given to them
/// over the address they signed in with), so the app sends its session only to the real server.
pub fn lan_proof(key: &str, nonce: &str) -> String {
    hex(&hmac(key.as_bytes(), format!("apiferry-lan {nonce}").as_bytes()))
}

// ---------- Digest (RFC 7616 / 2617) ----------

/// `Digest realm="x", nonce="y", qop="auth"` → its parameters (lowercase names).
fn challenge_params(h: &str) -> Option<Vec<(String, String)>> {
    let rest = h.trim().strip_prefix("Digest").or_else(|| h.trim().strip_prefix("digest"))?;
    let mut out = vec![];
    let mut s = rest.trim();
    while !s.is_empty() {
        let (k, after) = s.split_once('=')?;
        let k = k.trim().trim_start_matches(',').trim().to_ascii_lowercase();
        let after = after.trim_start();
        let (v, next) = if let Some(q) = after.strip_prefix('"') {
            let end = q.find('"')?;
            (q[..end].to_string(), &q[end + 1..])
        } else {
            let end = after.find(',').unwrap_or(after.len());
            (after[..end].trim().to_string(), &after[end..])
        };
        out.push((k, v));
        s = next.trim_start().trim_start_matches(',').trim_start();
    }
    Some(out)
}

/// The Authorization header answering a Digest challenge; `uri` is the path and query.
pub fn digest_authorization(challenge: &str, method: &str, uri: &str, user: &str, pass: &str, cnonce: &str) -> Option<String> {
    let p = challenge_params(challenge)?;
    let get = |k: &str| p.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let realm = get("realm").unwrap_or_default();
    let nonce = get("nonce")?;
    let algorithm = get("algorithm").unwrap_or_else(|| "MD5".into());
    let alg = algorithm.to_ascii_uppercase();
    let h = |s: &str| if alg.starts_with("SHA-256") { hex(&sha256(s.as_bytes())) } else { hex(&md5(s.as_bytes())) };
    if !(alg.starts_with("MD5") || alg.starts_with("SHA-256")) {
        return None;
    }
    // "auth" when offered (auth-int would need the body hashed in; rarely required)
    let qop = get("qop").and_then(|q| q.split(',').map(str::trim).find(|x| *x == "auth").map(String::from));
    let mut ha1 = h(&format!("{user}:{realm}:{pass}"));
    if alg.ends_with("-SESS") {
        ha1 = h(&format!("{ha1}:{nonce}:{cnonce}"));
    }
    let ha2 = h(&format!("{method}:{uri}"));
    let nc = "00000001";
    let response = match &qop {
        Some(q) => h(&format!("{ha1}:{nonce}:{nc}:{cnonce}:{q}:{ha2}")),
        None => h(&format!("{ha1}:{nonce}:{ha2}")),
    };
    let mut out = format!("Digest username=\"{user}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{uri}\", algorithm={algorithm}, response=\"{response}\"");
    if let Some(q) = qop {
        out.push_str(&format!(", qop={q}, nc={nc}, cnonce=\"{cnonce}\""));
    }
    if let Some(o) = get("opaque") {
        out.push_str(&format!(", opaque=\"{o}\""));
    }
    Some(out)
}

// ---------- AWS Signature Version 4 ----------

pub struct AwsCreds<'a> {
    pub access_key: &'a str,
    pub secret_key: &'a str,
    pub session_token: &'a str,
    pub region: &'a str,
    pub service: &'a str,
}

/// RFC 3986 unreserved characters stay; everything else is %XX (upper case).
fn uri_encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) || (keep_slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// "20150830T123600Z" for a Unix time (UTC).
pub fn amz_date(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// Headers to add (x-amz-date, maybe x-amz-security-token / x-amz-content-sha256, then
/// Authorization) for a request to `url` with these `headers` and `body`.
pub fn aws_headers(method: &str, url: &reqwest::Url, headers: &[(String, String)], body: Option<&[u8]>, c: &AwsCreds, now: i64) -> Vec<(String, String)> {
    let date_time = amz_date(now);
    let date = &date_time[..8];
    let s3 = c.service.eq_ignore_ascii_case("s3");
    let payload = match body {
        Some(b) => hex(&sha256(b)),
        None => "UNSIGNED-PAYLOAD".to_string(),
    };
    let mut add: Vec<(String, String)> = vec![("X-Amz-Date".into(), date_time.clone())];
    if !c.session_token.is_empty() {
        add.push(("X-Amz-Security-Token".into(), c.session_token.to_string()));
    }
    if s3 || body.is_none() {
        add.push(("X-Amz-Content-Sha256".into(), payload.clone()));
    }
    // headers that are signed: host, content-type and every x-amz-*
    let host = match url.port() {
        Some(p) => format!("{}:{p}", url.host_str().unwrap_or("")),
        None => url.host_str().unwrap_or("").to_string(),
    };
    let mut signed: Vec<(String, String)> = vec![("host".into(), host)];
    for (k, v) in headers.iter().chain(add.iter()) {
        let lk = k.to_ascii_lowercase();
        if lk == "content-type" || lk.starts_with("x-amz-") {
            signed.push((lk, v.split_whitespace().collect::<Vec<_>>().join(" ")));
        }
    }
    signed.sort();
    signed.dedup_by(|a, b| a.0 == b.0);
    let canonical_headers: String = signed.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed_names = signed.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    // path: decoded, then encoded once (S3) or twice (other services), as AWS specifies
    let path = if url.path().is_empty() { "/".to_string() } else { url.path().to_string() };
    let once: String = path.split('/').map(|seg| uri_encode(&pct_decode(seg), false)).collect::<Vec<_>>().join("/");
    let canonical_uri = if s3 { once } else { once.split('/').map(|seg| uri_encode(seg, false)).collect::<Vec<_>>().join("/") };
    let mut q: Vec<(String, String)> = url.query().unwrap_or("").split('&').filter(|x| !x.is_empty()).map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (uri_encode(&pct_decode(k), false), uri_encode(&pct_decode(v), false))
    }).collect();
    q.sort();
    let canonical_query = q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let canonical = format!("{}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_names}\n{payload}", method.to_uppercase());
    let scope = format!("{date}/{}/{}/aws4_request", c.region, c.service);
    let to_sign = format!("AWS4-HMAC-SHA256\n{date_time}\n{scope}\n{}", hex(&sha256(canonical.as_bytes())));
    let mut key = hmac(format!("AWS4{}", c.secret_key).as_bytes(), date.as_bytes());
    for part in [c.region, c.service, "aws4_request"] {
        key = hmac(&key, part.as_bytes());
    }
    let sig = hex(&hmac(&key, to_sign.as_bytes()));
    add.push(("Authorization".into(), format!("AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_names}, Signature={sig}", c.access_key)));
    add
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_vectors() {
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"The quick brown fox jumps over the lazy dog")), "9e107d9d372bb6826bd81d3542a419d6");
        assert_eq!(hex(&md5(&[b'a'; 200])), hex(&md5(&vec![b'a'; 200])));
    }

    #[test]
    fn digest_rfc2617_example() {
        let ch = r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#;
        let h = digest_authorization(ch, "GET", "/dir/index.html", "Mufasa", "Circle Of Life", "0a4f113b").unwrap();
        assert!(h.contains(r#"response="6629fae49393a05397450978507c4ef1""#), "{h}");
        assert!(h.contains("qop=auth, nc=00000001") && h.contains(r#"opaque="5ccc069c403ebaf9f0171e9517f40e41""#));
    }

    #[test]
    fn aws_get_vanilla() {
        // AWS's published SigV4 test suite: "get-vanilla"
        let url = reqwest::Url::parse("https://example.amazonaws.com/").unwrap();
        let c = AwsCreds { access_key: "AKIDEXAMPLE", secret_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", session_token: "", region: "us-east-1", service: "service" };
        let t = 1440938160; // 2015-08-30T12:36:00Z
        assert_eq!(amz_date(t), "20150830T123600Z");
        let h = aws_headers("GET", &url, &[], Some(b""), &c, t);
        let auth = &h.iter().find(|(k, _)| k == "Authorization").unwrap().1;
        assert_eq!(auth, "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31");
    }

    #[test]
    fn aws_query_is_sorted() {
        // "get-vanilla-query-order-key-case": same key order rules
        let url = reqwest::Url::parse("https://example.amazonaws.com/?Param2=value2&Param1=value1").unwrap();
        let c = AwsCreds { access_key: "AKIDEXAMPLE", secret_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY", session_token: "", region: "us-east-1", service: "service" };
        let h = aws_headers("GET", &url, &[], Some(b""), &c, 1440938160);
        assert!(h.iter().any(|(k, v)| k == "Authorization" && v.ends_with("Signature=b97d918cfa904a5beff61c982a1b6f458b799221646efd99d3219ec94cdf2500")), "{h:?}");
    }
}
