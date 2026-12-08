//! One port, two protocols: TLS, and the plaintext that arrives on it by mistake.
//!
//! A TLS port answers a plaintext HTTP request with an alert record, and a
//! browser paints that record as garbage. It is the *correct* protocol
//! response — the client spoke the wrong protocol — but to whoever typed the
//! address it is indistinguishable from a crashed server.
//!
//! The everyday case is Docker Desktop. It publishes a TLS port and still hands
//! out an `http://` link, because it ignores the `app_protocol: https` hint
//! (docker/for-win#13200). Every click on that link shows
//! `15 03 03 00 02 02 32` where the interface should be.
//!
//! So the listener looks at the first byte before choosing. A TLS record opens
//! with `0x16` (handshake); a plaintext request opens with an ASCII method
//! name — `G`et, `P`ost, `H`EAD, and the rest. Plaintext is answered with a
//! redirect onto the https URL of the same host and port, which is what the
//! person meant to type.
//!
//! The `Host` header is echoed into `Location` only when it is one of the
//! names the certificate actually carries. An unvalidated `Host` reflected
//! into a redirect is an open redirect, and whoever controls that header is
//! not us.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Body;
use axum::http::header::{self, HeaderValue};
use axum::http::{Request, Response, StatusCode};
use axum_server::accept::Accept;
use hyper::body::Incoming;
use pin_project_lite::pin_project;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tower_service::Service;

/// The first byte of a TLS record that carries a ClientHello.
const TLS_HANDSHAKE: u8 = 0x16;

/// The stream handed to the HTTP layer: encrypted, or not.
///
/// Both variants are `Unpin`, which is what lets the read and write polls
/// below dispatch with a plain match instead of a projection.
pub enum MaybeTlsStream {
    Plain(TcpStream),
    Tls(tokio_rustls::server::TlsStream<TcpStream>),
}

impl AsyncRead for MaybeTlsStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            MaybeTlsStream::Plain(s) => Pin::new(s).poll_read(cx, buf),
            MaybeTlsStream::Tls(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for MaybeTlsStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            MaybeTlsStream::Plain(s) => Pin::new(s).poll_write(cx, buf),
            MaybeTlsStream::Tls(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            MaybeTlsStream::Plain(s) => Pin::new(s).poll_flush(cx),
            MaybeTlsStream::Tls(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            MaybeTlsStream::Plain(s) => Pin::new(s).poll_shutdown(cx),
            MaybeTlsStream::Tls(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

/// Where a plaintext request is sent instead of being answered with an alert.
pub struct Redirect {
    /// Names the certificate is valid for. Only these are echoed back.
    allowed: Arc<[String]>,
    /// Used when the request carries a `Host` we cannot vouch for. Loopback is
    /// always on the certificate, so this always resolves and is always
    /// trusted.
    fallback: String,
    /// The port this server actually listens on.
    port: u16,
}

impl Redirect {
    pub fn new(allowed: Vec<String>, port: u16) -> Self {
        let fallback = allowed
            .iter()
            .find(|s| *s == "localhost")
            .cloned()
            .or_else(|| allowed.first().cloned())
            .unwrap_or_else(|| "localhost".to_string());
        Self {
            allowed: allowed.into(),
            fallback,
            port,
        }
    }

    /// Builds the `Location` value. `host` comes off the request and is only
    /// used if it is one of ours; its port is ignored either way, because the
    /// port we serve on is a fact about us and not something the client gets
    /// to assert.
    fn location(&self, host: Option<&str>, path: &str, query: Option<&str>) -> String {
        let name = match host {
            Some(h) if self.is_allowed(h) => strip_port(h),
            _ => self.fallback.clone(),
        };
        // 443 is what https already means; any other port has to be spelled
        // out or the browser goes looking on a port nobody listens on.
        let authority = if self.port == 443 {
            name
        } else {
            format!("{name}:{}", self.port)
        };
        match query {
            Some(q) => format!("https://{authority}{path}?{q}"),
            None => format!("https://{authority}{path}"),
        }
    }

    /// True when `host` names this server. A port suffix is ignored, and IPv6
    /// brackets are stripped, because the `Host` header spells them and the
    /// certificate does not.
    /// True when `host` names this server. A port suffix is ignored, IPv6
    /// brackets are stripped, and case does not matter: the `Host` header is
    /// case-insensitive by DNS rule while the certificate happens to carry the
    /// machine name in upper case.
    fn is_allowed(&self, host: &str) -> bool {
        let bare = strip_port(host);
        let unbracketed = unbracket(&bare);
        self.allowed.iter().any(|a| {
            let a = a.as_str();
            same_name(a, host) || same_name(a, &bare) || same_name(a, unbracketed)
        })
    }
}

/// ASCII case-insensitive equality. Names and addresses are ASCII, so the
/// cheap form is the correct form here.
fn same_name(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.chars()
            .zip(b.chars())
            .all(|(x, y)| x.to_ascii_lowercase() == y.to_ascii_lowercase())
}

/// `host:8443` -> `host`, `[::1]:8443` -> `[::1]`, `host` -> `host`.
fn strip_port(host: &str) -> String {
    if host.starts_with('[') {
        return match host.find(']') {
            Some(end) => host[..=end].to_string(),
            None => host.to_string(),
        };
    }
    match host.rfind(':') {
        Some(i) if host[i + 1..].chars().all(|c| c.is_ascii_digit()) && i + 1 < host.len() => {
            host[..i].to_string()
        }
        _ => host.to_string(),
    }
}

fn unbracket(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
}

/// The per-connection service, chosen by what the first byte turned out to be.
#[derive(Clone)]
pub enum SniffedService<S> {
    App(S),
    Redirect(Arc<Redirect>),
}

pin_project! {
    /// The two branches have unrelated future types, so the enum carries both
    /// rather than boxing every request on the TLS hot path.
    #[project = SniffedFutureProj]
    pub enum SniffedFuture<F> {
        App { #[pin] inner: F },
        Redirect { response: Option<Response<Body>> },
    }
}

impl<F, E> Future for SniffedFuture<F>
where
    F: Future<Output = Result<Response<Body>, E>>,
{
    type Output = Result<Response<Body>, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match self.project() {
            SniffedFutureProj::App { inner } => inner.poll(cx),
            SniffedFutureProj::Redirect { response } => Poll::Ready(Ok(response
                .take()
                .unwrap_or_else(|| redirect_response("https://localhost/", "already redirected")))),
        }
    }
}

impl<S> Service<Request<Incoming>> for SniffedService<S>
where
    S: Service<Request<Incoming>, Response = Response<Body>> + Clone,
    S::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    S::Future: Send + 'static,
{
    type Response = Response<Body>;
    type Error = S::Error;
    type Future = SniffedFuture<S::Future>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        match self {
            SniffedService::App(s) => s.poll_ready(cx),
            // The redirect has no capacity limit; it is one small response.
            SniffedService::Redirect(_) => Poll::Ready(Ok(())),
        }
    }

    fn call(&mut self, req: Request<Incoming>) -> Self::Future {
        match self {
            SniffedService::App(s) => SniffedFuture::App { inner: s.call(req) },
            SniffedService::Redirect(policy) => {
                let host = req
                    .headers()
                    .get(header::HOST)
                    .and_then(|h| h.to_str().ok());
                let location = policy.location(host, req.uri().path(), req.uri().query());
                tracing::warn!(
                    %location,
                    requested_host = host.unwrap_or("(absent)"),
                    "plaintext request arrived on the TLS port"
                );
                SniffedFuture::Redirect {
                    response: Some(redirect_response(&location, "this port speaks TLS")),
                }
            }
        }
    }
}

fn redirect_response(location: &str, why: &str) -> Response<Body> {
    let body = format!(
        "<!doctype html><html lang=\"fr\"><meta charset=\"utf-8\">\
         <title>{why}</title>\
         <p style=\"font:16px system-ui;margin:3rem auto;max-width:38rem\">\
         {why}. Ouvrez <a href=\"{location}\">{location}</a>.\
         </p>"
    );
    Response::builder()
        // 307 rather than 301: the redirect is a workaround for a client that
        // picked the wrong scheme, not a permanent move, and 307 keeps the
        // request method instead of quietly turning a POST into a GET.
        .status(StatusCode::TEMPORARY_REDIRECT)
        .header(header::LOCATION, location)
        .header(header::CACHE_CONTROL, "no-store")
        .header(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        )
        .body(Body::from(body))
        .expect("the redirect response is built from validated parts")
}

/// Chooses per connection, from the first byte on the wire, between the TLS
/// handshake and the plaintext redirect.
#[derive(Clone)]
pub struct SniffAcceptor {
    tls: Arc<rustls::ServerConfig>,
    redirect: Arc<Redirect>,
    /// How long to wait for the first byte. A port scan connects and says
    /// nothing; without this each probe holds a task open.
    first_byte: Duration,
    handshake: Duration,
}

impl SniffAcceptor {
    pub fn new(tls: Arc<rustls::ServerConfig>, redirect: Arc<Redirect>) -> Self {
        Self {
            tls,
            redirect,
            first_byte: Duration::from_secs(10),
            handshake: Duration::from_secs(10),
        }
    }
}

impl<S> Accept<TcpStream, S> for SniffAcceptor
where
    S: Service<Request<Incoming>, Response = Response<Body>> + Clone + Send + 'static,
    S::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    S::Future: Send + 'static,
{
    type Stream = MaybeTlsStream;
    type Service = SniffedService<S>;
    type Future = Pin<Box<dyn Future<Output = io::Result<(Self::Stream, Self::Service)>> + Send>>;

    fn accept(&self, stream: TcpStream, service: S) -> Self::Future {
        let tls = self.tls.clone();
        let redirect = self.redirect.clone();
        let first_byte = self.first_byte;
        let handshake = self.handshake;

        // Boxed once per connection, not once per request.
        Box::pin(async move {
            // peek leaves the byte in place, so whichever layer takes the
            // connection still reads the full request or ClientHello.
            let mut buf = [0u8; 1];
            match timeout(first_byte, stream.peek(&mut buf)).await {
                Err(_) => return Err(io::Error::from(io::ErrorKind::TimedOut)),
                // The peer connected and sent nothing, or hung up.
                Ok(Ok(0)) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
                Ok(Ok(_)) => {}
                Ok(Err(e)) => return Err(e),
            }

            if buf[0] == TLS_HANDSHAKE {
                let accepted = timeout(
                    handshake,
                    tokio_rustls::TlsAcceptor::from(tls).accept(stream),
                )
                .await
                .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
                .map_err(|e| io::Error::new(e.kind(), format!("tls handshake: {e}")))?;
                Ok((MaybeTlsStream::Tls(accepted), SniffedService::App(service)))
            } else {
                Ok((
                    MaybeTlsStream::Plain(stream),
                    SniffedService::Redirect(redirect),
                ))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> Redirect {
        Redirect::new(
            vec![
                "localhost".into(),
                "UBIVICTUS".into(),
                "127.0.0.1".into(),
                "::1".into(),
                "192.168.1.87".into(),
            ],
            8443,
        )
    }

    #[test]
    fn a_known_host_is_echoed() {
        let p = policy();
        assert_eq!(
            p.location(Some("localhost:8443"), "/cockpit", None),
            "https://localhost:8443/cockpit"
        );
        assert_eq!(
            p.location(Some("192.168.1.87:8443"), "/", Some("a=1")),
            "https://192.168.1.87:8443/?a=1"
        );
    }

    #[test]
    fn the_listening_port_wins_over_the_claimed_one() {
        // A Host header that omits the port, or names someone else's, must not
        // send the client to 443 or to the port it invented. We serve on 8443;
        // that is a fact about us, not a client assertion.
        let p = policy();
        assert_eq!(
            p.location(Some("ubivictus"), "/", None),
            "https://ubivictus:8443/"
        );
        assert_eq!(
            p.location(Some("localhost:9999"), "/x", None),
            "https://localhost:8443/x"
        );
        // And on 443 the port is simply not written out.
        let p443 = Redirect::new(vec!["localhost".into()], 443);
        assert_eq!(
            p443.location(Some("localhost"), "/", None),
            "https://localhost/"
        );
    }

    #[test]
    fn an_unknown_host_is_never_echoed() {
        // The whole point: a Host header we did not issue must not end up in
        // Location, or the redirect becomes an open redirect.
        let p = policy();
        assert_eq!(
            p.location(Some("evil.example.com"), "/admin", None),
            "https://localhost:8443/admin"
        );
        assert_eq!(
            p.location(Some("localhost.evil.example.com"), "/", None),
            "https://localhost:8443/"
        );
    }

    #[test]
    fn a_missing_host_falls_back_to_loopback() {
        let p = policy();
        assert_eq!(p.location(None, "/x", None), "https://localhost:8443/x");
    }

    #[test]
    fn ipv6_brackets_are_reconciled_with_the_certificate() {
        let p = policy();
        // The header spells it [::1]:8443, the certificate says ::1.
        assert_eq!(
            p.location(Some("[::1]:8443"), "/", None),
            "https://[::1]:8443/"
        );
    }

    #[test]
    fn host_case_does_not_matter() {
        // The certificate carries UBIVICTUS; a browser may send any case.
        let p = policy();
        assert_eq!(
            p.location(Some("ubivictus:8443"), "/", None),
            "https://ubivictus:8443/"
        );
        assert_eq!(
            p.location(Some("LOCALHOST"), "/x", None),
            "https://LOCALHOST:8443/x"
        );
        // Still not a licence to echo something merely similar in case.
        assert_eq!(
            p.location(Some("ubivictusX"), "/", None),
            "https://localhost:8443/"
        );
    }

    #[test]
    fn strip_port_leaves_a_bare_host_alone() {
        assert_eq!(strip_port("UBIVICTUS"), "UBIVICTUS");
        assert_eq!(strip_port("UBIVICTUS:8443"), "UBIVICTUS");
        assert_eq!(strip_port("[::1]:8443"), "[::1]");
        // Not a port: no digits after the colon, so it stays.
        assert_eq!(strip_port("weird:host"), "weird:host");
    }

    #[test]
    fn the_redirect_is_temporary_and_carries_no_cache() {
        let r = redirect_response("https://localhost:8443/", "test");
        assert_eq!(r.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(r.headers()[header::LOCATION], "https://localhost:8443/");
        assert_eq!(r.headers()[header::CACHE_CONTROL], "no-store");
    }
}
