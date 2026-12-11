//! TLS for the connections this app opens itself (wss://, mqtts://, gRPC over TLS): the usual
//! public roots, or no certificate check when the request's (or the app's) "Check SSL
//! certificates" setting is off. Each of the four set-ups is built once and shared.
use std::sync::{Arc, OnceLock};

/// The client set-up. `h2`: offer HTTP/2 (gRPC).
pub fn config(insecure: bool, h2: bool) -> Result<Arc<rustls::ClientConfig>, String> {
    static CACHE: [OnceLock<Arc<rustls::ClientConfig>>; 4] = [OnceLock::new(), OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let cell = &CACHE[insecure as usize * 2 + h2 as usize];
    if let Some(c) = cell.get() {
        return Ok(c.clone());
    }
    let c = build(insecure, h2)?;
    Ok(cell.get_or_init(|| c).clone())
}

#[allow(deprecated)] // the ring provider, as reqwest and the server use
fn build(insecure: bool, h2: bool) -> Result<Arc<rustls::ClientConfig>, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let b = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| format!("TLS set-up failed: {e}"))?;
    let mut cfg = if insecure {
        b.dangerous()
            .with_custom_certificate_verifier(Arc::new(NoCheck(provider)))
            .with_no_client_auth()
    } else {
        b.with_root_certificates(rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        })
        .with_no_client_auth()
    };
    if h2 {
        cfg.alpn_protocols = vec![b"h2".to_vec()];
    }
    Ok(Arc::new(cfg))
}

/// Accepts any certificate (signatures are still checked), for "Check SSL certificates: off".
#[derive(Debug)]
struct NoCheck(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for NoCheck {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &rustls::pki_types::CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Connect TCP then TLS to `host:port`.
pub async fn connect(
    host: &str,
    tcp: tokio::net::TcpStream,
    insecure: bool,
    h2: bool,
) -> Result<tokio_rustls::client::TlsStream<tokio::net::TcpStream>, String> {
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|e| format!("\"{host}\": {e}"))?;
    tokio_rustls::TlsConnector::from(config(insecure, h2)?)
        .connect(name, tcp)
        .await
        .map_err(|e| format!("Secure connection failed: {e}"))
}
