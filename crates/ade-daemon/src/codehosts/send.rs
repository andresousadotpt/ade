//! Requests to a code host: where they go, how long they take, and what their answers mean.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use axum::http::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HOST, RETRY_AFTER, USER_AGENT};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use http_body_util::{BodyExt, Full, Limited};
use hyper::Request;
use hyper::body::Bytes;
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout};
use tokio_rustls::TlsConnector;
use zeroize::Zeroizing;

use super::programs::Programs;
use super::read::line;
use super::{Kind, Target, With, github};
use crate::agents::lock;
use crate::outgoing;
use crate::secret::Secret;
use crate::store::now_ms;

/// For one answer, with everything that comes before it.
const PATIENCE: Duration = Duration::from_secs(30);
const MAX_ANSWER: usize = 8 * 1024 * 1024;
/// What an answer may hold. A few bytes can become a large object in memory.
const MAX_OBJECTS: usize = 20_000;
const MAX_VALUES: usize = 400_000;
const AT_ONCE: usize = 4;
/// How long ADE waits when a code host says no time, and the longest that it can ask for.
const SHORT_WAIT_MS: i64 = 60 * 1000;
const LONGEST_WAIT_MS: i64 = 2 * 60 * 60 * 1000;
/// How long the token of `gh` stays in memory, and how long `glab` counts as the same person.
const PROGRAM_TIME: Duration = Duration::from_secs(5 * 60);
const GITHUB_API: &str = "https://api.github.com";

/// Why there is no answer. The words are ADE's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Ended,
    NoRights,
    NotFound,
    Limited {
        until: i64,
    },
    Unreachable,
    Certificate,
    Strange,
    /// `gh` or `glab` is not installed.
    Program,
    /// It did not take what was sent, and made nothing of it.
    Refused,
    /// Something was sent, and nobody knows what became of it.
    Unsure,
}

pub struct Answer {
    pub headers: HeaderMap,
    pub body: Value,
}

/// What is known of an account while the server runs.
pub struct Live {
    places: Arc<Semaphore>,
    limited_until: Mutex<Option<i64>>,
    /// The token of `gh`, and since when it is here.
    token: tokio::sync::Mutex<Option<(Arc<Secret>, Instant)>>,
    /// When `glab` was last asked who is signed in.
    person: tokio::sync::Mutex<Option<Instant>>,
    /// What GitHub said last about the rights of this sign-in.
    rights: Mutex<Option<Vec<String>>>,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            places: Arc::new(Semaphore::new(AT_ONCE)),
            limited_until: Mutex::default(),
            token: tokio::sync::Mutex::default(),
            person: tokio::sync::Mutex::default(),
            rights: Mutex::default(),
        }
    }
}

impl Live {
    pub fn limited_until(&self) -> Option<i64> {
        let mut until = lock(&self.limited_until);
        *until = until.filter(|until| *until > now_ms());
        *until
    }

    /// Nothing when nobody said anything new.
    pub fn new_rights(&self) -> Option<Vec<String>> {
        lock(&self.rights).take()
    }
}

pub struct Sender {
    /// Where the requests for github.com go.
    github: String,
    pub test: bool,
    patience: Duration,
    programs: Programs,
}

/// One code host, with a way to ask it.
pub struct Host<'a> {
    sender: &'a Sender,
    pub target: &'a Target,
    live: &'a Arc<Live>,
}

impl Sender {
    pub fn new(test: Option<String>) -> Result<Self> {
        let Some(origin) = test else {
            return Ok(Self {
                github: GITHUB_API.to_owned(),
                test: false,
                patience: PATIENCE,
                programs: Programs::default(),
            });
        };
        let here = ["http://localhost:", "http://127.0.0.1:"];
        let port = here.iter().find_map(|start| origin.strip_prefix(start));
        ensure!(
            port.is_some_and(|port| port.parse::<u16>().is_ok()),
            "--code-test must be on localhost"
        );
        Ok(Self {
            github: origin,
            test: true,
            patience: PATIENCE / 10,
            programs: Programs::default(),
        })
    }

    pub fn to<'a>(&'a self, target: &'a Target, live: &'a Arc<Live>) -> Host<'a> {
        Host {
            sender: self,
            target,
            live,
        }
    }
}

/// What goes out, and whether it has left.
struct Out<'a> {
    path: &'a str,
    /// Something new. Without it, this only reads.
    body: Option<&'a str>,
    left: AtomicBool,
}

impl Host<'_> {
    /// `path` begins after the address of the API, and has its question with it.
    pub async fn get(&self, path: &str) -> Result<Answer, Problem> {
        self.send_out(&Out {
            path,
            body: None,
            left: AtomicBool::new(false),
        })
        .await
    }

    /// Makes something new there. It is never sent a second time, because nobody knows what became
    /// of the first when there is no good answer.
    pub async fn post(&self, path: &str, body: &Value) -> Result<Answer, Problem> {
        let body = body.to_string();
        let out = Out {
            path,
            body: Some(&body),
            left: AtomicBool::new(false),
        };
        match self.send_out(&out).await {
            Err(Problem::Unreachable) if out.left.load(Ordering::Relaxed) => Err(Problem::Unsure),
            result => result,
        }
    }

    async fn send_out(&self, out: &Out<'_>) -> Result<Answer, Problem> {
        let ask = async {
            let place = self.live.places.acquire().await;
            let _place = place.map_err(|_| Problem::Unreachable)?;
            // Here, because it can come while this one waits for its place.
            if let Some(until) = self.live.limited_until() {
                return Err(Problem::Limited { until });
            }
            let result = self.ask(out).await;
            if let Err(Problem::Limited { until }) = result {
                *lock(&self.live.limited_until) = Some(until);
            }
            result
        };
        let result = timeout(self.sender.patience, ask)
            .await
            .unwrap_or(Err(Problem::Unreachable));
        if let Ok(answer) = &result
            && self.target.kind == Kind::Github
            && let Some(rights) = github::rights(&answer.headers)
        {
            *lock(&self.live.rights) = Some(rights);
        }
        result
    }

    async fn ask(&self, out: &Out<'_>) -> Result<Answer, Problem> {
        let raw = match (&self.target.with, self.target.kind) {
            (With::Token(token), _) => self.send(out, token).await?,
            (With::Program, Kind::Gitlab) => {
                self.check_person().await?;
                let programs = &self.sender.programs;
                out.left.store(true, Ordering::Relaxed);
                programs
                    .glab(&self.target.address, out.path, out.body)
                    .await?
            }
            (With::Program, Kind::Github) => {
                let token = self.gh_token(None).await?;
                let raw = self.send(out, &token).await?;
                if raw.status == StatusCode::UNAUTHORIZED {
                    // `gh` can have another one by now.
                    let next = self.gh_token(Some(&token)).await?;
                    self.send(out, &next).await?
                } else {
                    raw
                }
            }
        };
        let (writes, done) = (out.body.is_some(), raw.status.is_success());
        let no = matches!(raw.status.as_u16(), 400 | 409 | 422);
        match raw.read(now_ms()) {
            Err(Problem::Strange) if writes && done => Err(Problem::Unsure),
            Err(Problem::Strange) if writes && no => Err(Problem::Refused),
            result => result,
        }
    }

    /// The user can sign in to a program as someone else. That is then another account.
    fn is_same_person(&self, user: Raw, name: &str) -> Result<(), Problem> {
        let user = user.read(now_ms())?;
        match &self.target.login {
            Some(login) if line(&user.body[name]).as_ref() != Some(login) => Err(Problem::Ended),
            _ => Ok(()),
        }
    }

    async fn check_person(&self) -> Result<(), Problem> {
        if self.target.login.is_none() {
            return Ok(());
        }
        let mut seen = self.live.person.lock().await;
        if seen.is_none_or(|seen| seen.elapsed() >= PROGRAM_TIME) {
            *seen = None;
            let programs = &self.sender.programs;
            let user = programs.glab(&self.target.address, "/user", None).await?;
            self.is_same_person(user, "username")?;
            *seen = Some(Instant::now());
        }
        Ok(())
    }

    /// `not` is one that did not work.
    async fn gh_token(&self, not: Option<&Secret>) -> Result<Arc<Secret>, Problem> {
        let mut kept = self.live.token.lock().await;
        if let Some((token, since)) = &*kept
            && since.elapsed() < PROGRAM_TIME
            && !not.is_some_and(|not| not.is_same(token))
        {
            return Ok(Arc::clone(token));
        }
        *kept = None;
        let login = self.target.login.as_deref();
        let token = Arc::new(self.sender.programs.gh_token(login).await?);
        if login.is_some() {
            let user = Out {
                path: "/user",
                body: None,
                left: AtomicBool::new(false),
            };
            self.is_same_person(self.send(&user, &token).await?, "login")?;
        }
        *kept = Some((Arc::clone(&token), Instant::now()));
        Ok(token)
    }

    async fn send(&self, out: &Out<'_>, token: &Secret) -> Result<Raw, Problem> {
        let strange = |_| Problem::Strange;
        let (base, accept) = match self.target.kind {
            Kind::Github => (self.sender.github.clone(), "application/vnd.github+json"),
            Kind::Gitlab => (
                format!("{}/api/v4", self.target.address),
                "application/json",
            ),
        };
        let uri: Uri = format!("{base}{}", out.path)
            .parse()
            .map_err(|_| Problem::Strange)?;
        let host = uri.host().ok_or(Problem::Strange)?.to_owned();
        let secure = uri.scheme_str() == Some("https");
        // Only for tests, and only on this computer.
        if !secure && !self.sender.test {
            return Err(Problem::Strange);
        }
        let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
        let mut text = Zeroizing::new(String::with_capacity(7 + token.reveal().len()));
        text.push_str("Bearer ");
        text.push_str(token.reveal());
        let mut bearer = HeaderValue::from_str(&text).map_err(|_| Problem::Strange)?;
        bearer.set_sensitive(true);
        let method = match out.body {
            Some(_) => Method::POST,
            None => Method::GET,
        };
        let mut request = Request::builder()
            .method(method)
            .uri(uri.path_and_query().map_or("/", |path| path.as_str()))
            .header(HOST, uri.authority().ok_or(Problem::Strange)?.as_str())
            .header(USER_AGENT, "ade")
            .header(ACCEPT, accept)
            .header(AUTHORIZATION, bearer);
        if out.body.is_some() {
            request = request.header(CONTENT_TYPE, "application/json");
        }
        let body = out.body.unwrap_or_default().to_owned();
        let request = request
            .body(Full::new(Bytes::from(body)))
            .map_err(strange)?;

        let gone = |_| Problem::Unreachable;
        let stream = TcpStream::connect((host.as_str(), port)).await;
        let stream = stream.map_err(|_| Problem::Unreachable)?;
        let answer = if secure {
            let tls =
                connector(self.target.certificate.as_deref()).map_err(|_| Problem::Certificate)?;
            let name = ServerName::try_from(host).map_err(|_| Problem::Strange)?;
            let stream = tls.connect(name, stream).await.map_err(|error| {
                let inner = error.get_ref().and_then(|e| e.downcast_ref());
                match inner {
                    Some(rustls::Error::InvalidCertificate(_)) => Problem::Certificate,
                    _ => Problem::Unreachable,
                }
            })?;
            out.left.store(true, Ordering::Relaxed);
            outgoing::send(stream, request).await.map_err(gone)?
        } else {
            out.left.store(true, Ordering::Relaxed);
            outgoing::send(stream, request).await.map_err(gone)?
        };
        let (head, body) = answer.into_parts();
        let body = Limited::new(body, MAX_ANSWER).collect().await;
        let body = body.map_err(
            |error| match error.is::<http_body_util::LengthLimitError>() {
                true => Problem::Strange,
                false => Problem::Unreachable,
            },
        )?;
        let body = body.to_bytes().to_vec();
        // Nothing that shows the token goes on. An error is not read in any case.
        if head.status.is_success() && has(&body, token) {
            return Err(match out.body {
                Some(_) => Problem::Unsure,
                None => Problem::Strange,
            });
        }
        Ok(Raw {
            status: head.status,
            headers: head.headers,
            body,
        })
    }
}

fn has(text: &[u8], token: &Secret) -> bool {
    memchr::memmem::find(text, token.reveal().as_bytes()).is_some()
}

/// Whether this fits in memory once it is read. It only counts, and doesn't know JSON.
pub fn is_small(text: &[u8]) -> bool {
    let (mut objects, mut values) = (0, 0);
    let (mut in_text, mut escaped) = (false, false);
    for &byte in text {
        if in_text {
            in_text = escaped || byte != b'"';
            escaped = byte == b'\\' && !escaped;
            continue;
        }
        match byte {
            b'"' => in_text = true,
            b'{' | b'[' => objects += 1,
            b',' => values += 1,
            _ => {}
        }
    }
    objects <= MAX_OBJECTS && values <= MAX_VALUES
}

/// An answer as it came.
pub struct Raw {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Raw {
    fn read(self, now: i64) -> Result<Answer, Problem> {
        let status = self.status;
        if status.is_success() {
            if !is_small(&self.body) {
                return Err(Problem::Strange);
            }
            let body = serde_json::from_slice(&self.body).map_err(|_| Problem::Strange)?;
            return Ok(Answer {
                headers: self.headers,
                body,
            });
        }
        let used_up = [REMAINING, GITHUB_REMAINING]
            .iter()
            .any(|name| number(&self.headers, name) == Some(0));
        let must_wait = status == StatusCode::TOO_MANY_REQUESTS
            || (status == StatusCode::FORBIDDEN
                && (used_up || self.headers.contains_key(RETRY_AFTER)));
        Err(match status {
            _ if must_wait => Problem::Limited {
                until: wait_until(&self.headers, now),
            },
            StatusCode::UNAUTHORIZED => Problem::Ended,
            StatusCode::FORBIDDEN => Problem::NoRights,
            StatusCode::NOT_FOUND | StatusCode::GONE => Problem::NotFound,
            _ if status.is_server_error() => Problem::Unreachable,
            // Also a redirect, which could lead the token somewhere else.
            _ => Problem::Strange,
        })
    }
}

const REMAINING: HeaderName = HeaderName::from_static("ratelimit-remaining");
const GITHUB_REMAINING: HeaderName = HeaderName::from_static("x-ratelimit-remaining");
const RESET: HeaderName = HeaderName::from_static("ratelimit-reset");
const GITHUB_RESET: HeaderName = HeaderName::from_static("x-ratelimit-reset");

fn number(headers: &HeaderMap, name: &HeaderName) -> Option<i64> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

/// In milliseconds since 1970. `Retry-After` has seconds from now, the others since 1970.
fn wait_until(headers: &HeaderMap, now: i64) -> i64 {
    let after = number(headers, &RETRY_AFTER)
        .map(|seconds| now.saturating_add(seconds.saturating_mul(1000)));
    let reset = || {
        let seconds = number(headers, &GITHUB_RESET).or_else(|| number(headers, &RESET));
        seconds.map(|seconds| seconds.saturating_mul(1000))
    };
    let until = after.or_else(reset).unwrap_or(now + SHORT_WAIT_MS);
    until.clamp(now + 1000, now + LONGEST_WAIT_MS)
}

// ---- Certificates ----

type Connector = Result<TlsConnector, rustls::Error>;

static KNOWN: LazyLock<Connector> = LazyLock::new(|| connector_with(Vec::new()));

/// With the usual certificates, and the ones in this text.
pub fn connector(certificate: Option<&str>) -> Result<TlsConnector> {
    let Some(text) = certificate else {
        return KNOWN
            .as_ref()
            .map(Clone::clone)
            .map_err(|error| error.clone().into());
    };
    Ok(connector_with(read_certificates(text)?)?)
}

fn connector_with(more: Vec<CertificateDer<'static>>) -> Connector {
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.into(),
    };
    for one in &more {
        roots.add(one.clone())?;
    }
    #[expect(deprecated, reason = "the other one is far larger")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let usual = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider));
    let usual = usual
        .build()
        .map_err(|error| rustls::Error::General(error.to_string()))?;
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Verifier { usual, own: more }))
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

/// The usual checks. And the very certificate that the user gave is good in its time: one that someone
/// made for their own server often has no name in it, or says that it is for signing others.
#[derive(Debug)]
struct Verifier {
    usual: Arc<WebPkiServerVerifier>,
    own: Vec<CertificateDer<'static>>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        given: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        use rustls::CertificateError as Wrong;
        let usual = self
            .usual
            .verify_server_cert(given, others, name, ocsp, now);
        match usual {
            // Its time is checked before its name and its use.
            Err(rustls::Error::InvalidCertificate(
                Wrong::Expired
                | Wrong::ExpiredContext { .. }
                | Wrong::NotValidYet
                | Wrong::NotValidYetContext { .. }
                | Wrong::BadEncoding,
            )) => usual,
            Err(_) if self.own.iter().any(|own| own.as_ref() == given.as_ref()) => {
                Ok(ServerCertVerified::assertion())
            }
            _ => usual,
        }
    }

    // That the other side has the key of its certificate is always checked.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        given: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.usual.verify_tls12_signature(message, given, signed)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        given: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.usual.verify_tls13_signature(message, given, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.usual.supported_verify_schemes()
    }
}

fn read_certificates(text: &str) -> Result<Vec<CertificateDer<'static>>> {
    let all: Result<Vec<_>, _> = CertificateDer::pem_slice_iter(text.as_bytes()).collect();
    let all = all.ok().context("this is no certificate")?;
    ensure!(!all.is_empty(), "this is no certificate");
    Ok(all)
}

/// Only the certificates in this text. A key that stands next to them is not kept.
pub fn clean_certificate(text: &str) -> Result<String> {
    let all = read_certificates(text)?;
    connector_with(all.clone())?;
    let mut clean = String::new();
    for one in all {
        clean.push_str("-----BEGIN CERTIFICATE-----\n");
        let text = BASE64_STANDARD.encode(one);
        for line in text.as_bytes().chunks(64) {
            clean.extend(line.iter().map(|&byte| char::from(byte)));
            clean.push('\n');
        }
        clean.push_str("-----END CERTIFICATE-----\n");
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn answer(status: u16, headers: &[(&'static str, &'static str)]) -> Result<Answer, Problem> {
        let headers = headers.iter().map(|(name, value)| {
            (
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            )
        });
        let raw = Raw {
            status: StatusCode::from_u16(status).unwrap(),
            headers: headers.collect(),
            body: b"{}".to_vec(),
        };
        raw.read(NOW)
    }

    #[test]
    fn a_limit_should_say_when_it_is_over() {
        let limited = |seconds: i64| {
            Some(Problem::Limited {
                until: NOW + seconds * 1000,
            })
        };
        for (status, headers, problem) in [
            (429, &[][..], limited(60)),
            (429, &[("retry-after", "30")], limited(30)),
            (403, &[("retry-after", "30")], limited(30)),
            (429, &[("ratelimit-reset", "1800000090")], limited(90)),
            (
                403,
                &[
                    ("x-ratelimit-remaining", "0"),
                    ("x-ratelimit-reset", "1800000600"),
                ],
                limited(600),
            ),
            // No code host can keep ADE waiting for days, or make it ask again at once.
            (429, &[("retry-after", "99999999999999999")], limited(7200)),
            (429, &[("retry-after", "-5")], limited(1)),
            (429, &[("retry-after", "tomorrow")], limited(60)),
            (
                403,
                &[("x-ratelimit-remaining", "12")],
                Some(Problem::NoRights),
            ),
            (200, &[("x-ratelimit-remaining", "0")], None),
        ] {
            assert_eq!(
                answer(status, headers).err(),
                problem,
                "{status} {headers:?}"
            );
        }
    }

    #[test]
    fn a_short_answer_should_not_become_a_large_one() {
        assert!(is_small(br#"[{"a": "{[,,\\\",{"}, {}]"#));
        let many = |part: &str, count: usize| format!("[{}0]", part.repeat(count));
        assert!(is_small(many("{},", MAX_OBJECTS - 1).as_bytes()));
        assert!(!is_small(many("{},", MAX_OBJECTS).as_bytes()));
        assert!(!is_small(many("0,", MAX_VALUES + 1).as_bytes()));
        assert!(!is_small(many("\"\\\\\",{},", MAX_OBJECTS).as_bytes()));
    }

    #[test]
    fn every_other_answer_should_have_a_plain_meaning() {
        for (status, problem) in [
            (401, Problem::Ended),
            (403, Problem::NoRights),
            (404, Problem::NotFound),
            (410, Problem::NotFound),
            (301, Problem::Strange),
            (302, Problem::Strange),
            (400, Problem::Strange),
            (500, Problem::Unreachable),
            (503, Problem::Unreachable),
        ] {
            assert_eq!(answer(status, &[]).err(), Some(problem), "{status}");
        }
    }
}
