//! Requests to tool servers and to where one signs in: where they may go, how long they take, and
//! how their answers are read.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use axum::http::header::{ACCEPT, CONTENT_TYPE, HOST, USER_AGENT};
use axum::http::uri::{Authority, PathAndQuery};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use http_body_util::{BodyExt, Full, Limited};
use hyper::Request;
use hyper::body::{Body, Bytes, Incoming};
use rustls::pki_types::ServerName;
use serde_json::Value;
use tokio::net::{TcpStream, lookup_host};
use tokio::time::timeout;

use super::Problem;
use crate::codehosts::{connector, is_small};
use crate::outgoing;

/// The longest answer, also of one that comes in pieces.
pub const MAX_ANSWER: usize = 8 * 1024 * 1024;
const MAX_ADDRESS: usize = 1_000;
/// Of one that a server sends to, for a download. They have a long signature in them.
const MAX_SIGNED: usize = 8_000;
/// For the first answer of the other side, when nothing else is said.
pub const PATIENCE: Duration = Duration::from_secs(30);

/// Where a request may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The user gave the address.
    Any,
    /// Someone on the internet gave it, so it must not be in a network of the user.
    Public,
}

/// An address that ADE may ask: `https`, or `http` on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(Uri);

impl Address {
    /// The error is for the user.
    pub fn read(text: &str) -> Result<Self, String> {
        Self::read_up_to(text, MAX_ADDRESS)
    }

    /// Where a redirect from here leads. Nothing when that is no address.
    pub fn redirected(&self, to: &str) -> Option<Self> {
        let to = match to.starts_with('/') && !to.starts_with("//") {
            true => format!("{}{to}", self.origin()),
            false => to.to_owned(),
        };
        // What follows a `#` is not for the server.
        let to = to.split('#').next().unwrap_or_default();
        Self::read_up_to(to, MAX_SIGNED).ok()
    }

    fn read_up_to(text: &str, max: usize) -> Result<Self, String> {
        let wrong = || "An address looks like https://mcp.example.com/mcp".to_owned();
        let text = text.trim();
        let plain = text.bytes().all(|byte| byte.is_ascii_graphic());
        if text.len() > max || !plain || text.contains(['#', '\\', '"', '<', '>']) {
            return Err(wrong());
        }
        let uri: Uri = text.parse().map_err(|_| wrong())?;
        let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
            return Err(wrong());
        };
        if authority.as_str().contains('@') {
            return Err("An address must have no name or password in it".to_owned());
        }
        let host = authority.host().to_ascii_lowercase();
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        let is_number = bare.parse::<IpAddr>().is_ok();
        let letters = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let is_name = host
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(letters));
        // `80:` has a port that is nothing.
        let port_fits = match authority.as_str()[authority.host().len()..].strip_prefix(':') {
            Some(port) => {
                port.bytes().all(|byte| byte.is_ascii_digit())
                    && port.parse::<u16>().is_ok_and(|port| port > 0)
            }
            None => true,
        };
        if !(is_number || is_name) || !port_fits {
            return Err(wrong());
        }
        let is_secure = scheme == "https";
        if !(is_secure || (scheme == "http" && is_here(bare))) {
            return Err(
                "An address must begin with https://. Only one on this computer can begin with \
                 http://"
                    .to_owned(),
            );
        }
        let usual = if is_secure { 443 } else { 80 };
        let authority = match authority.port_u16().filter(|port| *port != usual) {
            Some(port) => format!("{host}:{port}"),
            None => host,
        };
        let path = uri.path_and_query().map_or("/", PathAndQuery::as_str);
        let path = if path.starts_with('/') {
            path.to_owned()
        } else {
            format!("/{path}")
        };
        let steps = path.split('?').next().unwrap_or_default().split('/');
        let climbs = |step: &str| {
            let step = step.to_ascii_lowercase().replace("%2e", ".");
            step == "." || step == ".."
        };
        if { steps }.any(climbs) {
            return Err(wrong());
        }
        format!("{scheme}://{authority}{path}")
            .parse()
            .map(Self)
            .map_err(|_| wrong())
    }

    pub fn is_here(&self) -> bool {
        is_here(self.host())
    }

    /// Without the brackets of a number.
    pub fn host(&self) -> &str {
        let host = self.0.host().unwrap_or_default();
        host.trim_start_matches('[').trim_end_matches(']')
    }

    /// The host, with the port when it has one.
    pub fn place(&self) -> &str {
        self.0.authority().map_or("", Authority::as_str)
    }

    pub fn path(&self) -> &str {
        self.0.path()
    }

    pub fn query(&self) -> Option<&str> {
        self.0.query()
    }

    /// The scheme with the place.
    pub fn origin(&self) -> String {
        let scheme = self.0.scheme_str().unwrap_or("https");
        format!("{scheme}://{}", self.place())
    }

    /// Another path at the same place.
    pub fn at(&self, path: &str) -> Result<Self, Problem> {
        Self::read(&format!("{}{path}", self.origin())).map_err(|_| Problem::Strange)
    }

    /// Without what follows a `?`.
    pub fn without_query(&self) -> String {
        format!("{}{}", self.origin(), self.path())
    }

    fn port(&self) -> u16 {
        let usual = if self.is_secure() { 443 } else { 80 };
        self.0.port_u16().unwrap_or(usual)
    }

    fn is_secure(&self) -> bool {
        self.0.scheme_str() == Some("https")
    }
}

impl std::fmt::Display for Address {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(to)
    }
}

/// Only names and numbers that can mean nothing else.
fn is_here(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || (host.parse::<IpAddr>())
            .is_ok_and(|ip| ip == Ipv4Addr::LOCALHOST || ip == Ipv6Addr::LOCALHOST)
}

/// Whether this is an address of the internet, and not one of a network at home, at work or of
/// this computer.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (18..20).contains(&b)))
        }
        IpAddr::V6(ip) => {
            let parts = ip.segments();
            let inner = Ipv4Addr::from(((parts[6] as u32) << 16) | parts[7] as u32);
            match parts {
                // An address of the older kind, written in the newer way.
                [0, 0, 0, 0, 0, 0 | 0xffff, ..] | [0x64, 0xff9b, 0, 0, 0, 0, ..] => {
                    is_public(inner.into())
                }
                [0x2002, high, low, ..] => {
                    is_public(Ipv4Addr::from(((high as u32) << 16) | low as u32).into())
                }
                // Only this part is given to the internet.
                [first, second, ..] => {
                    (0x2000..0x4000).contains(&first)
                        && !(first == 0x2001 && second < 0x200)
                        && !(first == 0x2001 && second == 0xdb8)
                }
            }
        }
    }
}

/// What goes out.
pub struct Out<'a> {
    pub method: Method,
    pub to: &'a Address,
    pub reach: Reach,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl<'a> Out<'a> {
    pub fn get(to: &'a Address, reach: Reach) -> Self {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        Self {
            method: Method::GET,
            to,
            reach,
            headers,
            body: Vec::new(),
        }
    }

    pub fn post(to: &'a Address, reach: Reach, kind: &'static str, body: Vec<u8>) -> Self {
        let mut out = Self::get(to, reach);
        out.method = Method::POST;
        out.headers
            .insert(CONTENT_TYPE, HeaderValue::from_static(kind));
        out.body = body;
        out
    }
}

/// The start of an answer.
pub struct Head {
    pub status: StatusCode,
    pub headers: HeaderMap,
    body: Incoming,
    /// The other side is on the internet.
    pub is_public: bool,
}

/// Sends it, and waits for the start of the answer. Follows no redirect.
pub async fn send(out: Out<'_>) -> Result<Head, Problem> {
    let gone = |_| Problem::Unreachable;
    let (host, port) = (out.to.host(), out.to.port());
    let found = lookup_host((host, port)).await.map_err(gone)?;
    let found: Vec<SocketAddr> = found
        .filter(|found| out.reach == Reach::Any || is_public(found.ip()))
        .collect();
    let stream = TcpStream::connect(&*found).await.map_err(gone)?;
    let is_public = is_public(stream.peer_addr().map_err(gone)?.ip());
    let strange = |_| Problem::Strange;
    let mut request = Request::builder()
        .method(out.method)
        .uri(out.to.0.path_and_query().map_or("/", PathAndQuery::as_str))
        .header(HOST, out.to.place())
        .header(USER_AGENT, concat!("ade/", env!("CARGO_PKG_VERSION")))
        .body(Full::new(Bytes::from(out.body)))
        .map_err(strange)?;
    request.headers_mut().extend(out.headers);

    let answer = if out.to.is_secure() {
        let tls = connector(None).map_err(|_| Problem::Certificate)?;
        let name = ServerName::try_from(host.to_owned()).map_err(|_| Problem::Strange)?;
        let stream = tls.connect(name, stream).await.map_err(|error| {
            let inner = error.get_ref().and_then(|error| error.downcast_ref());
            match inner {
                Some(rustls::Error::InvalidCertificate(_)) => Problem::Certificate,
                _ => Problem::Unreachable,
            }
        })?;
        outgoing::send(stream, request).await
    } else {
        outgoing::send(stream, request).await
    };
    let (head, body) = answer.map_err(|_| Problem::Unsure)?.into_parts();
    Ok(Head {
        status: head.status,
        headers: head.headers,
        body,
        is_public,
    })
}

impl Head {
    pub fn header(&self, name: &HeaderName) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    /// The next piece of the answer. Nothing at its end.
    pub async fn piece(&mut self) -> Result<Option<Bytes>, Problem> {
        loop {
            let Some(frame) = self.body.frame().await else {
                return Ok(None);
            };
            if let Ok(data) = frame.map_err(|_| Problem::Unsure)?.into_data() {
                return Ok(Some(data));
            }
        }
    }

    /// The whole answer, when it isn't larger than this.
    pub async fn bytes(self, max: usize) -> Result<Vec<u8>, Problem> {
        let body = Limited::new(self.body, max).collect().await;
        Ok(body.map_err(|_| Problem::Strange)?.to_bytes().to_vec())
    }

    fn is(&self, kind: &str) -> bool {
        let given = self.header(&CONTENT_TYPE).unwrap_or_default();
        let given = given.split(';').next().unwrap_or_default().trim();
        given.eq_ignore_ascii_case(kind)
    }

    /// The whole answer as JSON.
    pub async fn json(self) -> Result<Value, Problem> {
        let body = Limited::new(self.body, MAX_ANSWER).collect().await;
        let body = body.map_err(
            |error| match error.is::<http_body_util::LengthLimitError>() {
                true => Problem::Strange,
                false => Problem::Unsure,
            },
        )?;
        read_json(&body.to_bytes())
    }

    /// The answer to one message of the protocol, which comes as JSON or in a stream.
    pub async fn message(mut self, id: u64) -> Result<Value, Problem> {
        if !self.is("text/event-stream") {
            return self.json().await;
        }
        let mut events = Events::default();
        let mut left = MAX_ANSWER;
        loop {
            while let Some(data) = events.next() {
                // Anything else is news about the call, or a question that ADE has said it can't
                // answer.
                if let Ok(message) = read_json(&data)
                    && message["id"] == id
                    && (message.get("result").is_some() || message.get("error").is_some())
                {
                    return Ok(message);
                }
            }
            if self.body.is_end_stream() {
                return Err(Problem::Unsure);
            }
            let Some(frame) = self.body.frame().await else {
                return Err(Problem::Unsure);
            };
            if let Ok(data) = frame.map_err(|_| Problem::Unsure)?.into_data() {
                left = left.checked_sub(data.len()).ok_or(Problem::Strange)?;
                events.add(&data);
            }
        }
    }
}

fn read_json(text: &[u8]) -> Result<Value, Problem> {
    if !is_small(text) {
        return Err(Problem::Strange);
    }
    serde_json::from_slice(text).map_err(|_| Problem::Strange)
}

/// Waits no longer than this.
pub async fn within<T>(
    time: Duration,
    work: impl Future<Output = Result<T, Problem>>,
) -> Result<T, Problem> {
    timeout(time, work).await.unwrap_or(Err(Problem::Unsure))
}

/// Server-sent events, of which only the data counts.
#[derive(Default)]
struct Events {
    held: Vec<u8>,
    /// How much of it was searched already.
    seen: usize,
    data: Vec<u8>,
    has_data: bool,
}

impl Events {
    fn add(&mut self, bytes: &[u8]) {
        self.held.extend_from_slice(bytes);
    }

    /// The data of the next event that is complete.
    fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            let line = self.line()?;
            if line.is_empty() {
                if std::mem::take(&mut self.has_data) {
                    return Some(std::mem::take(&mut self.data));
                }
                continue;
            }
            let Some(data) = line.strip_prefix(b"data") else {
                continue;
            };
            let data = match data {
                [] => data,
                [b':', b' ', data @ ..] | [b':', data @ ..] => data,
                _ => continue,
            };
            if self.has_data {
                self.data.push(b'\n');
            }
            self.data.extend_from_slice(data);
            self.has_data = true;
        }
    }

    /// Lines end with `\n`, `\r\n` or `\r`.
    fn line(&mut self) -> Option<Vec<u8>> {
        let found = self.held[self.seen..]
            .iter()
            .position(|byte| matches!(byte, b'\n' | b'\r'));
        let Some(found) = found else {
            self.seen = self.held.len();
            return None;
        };
        let end = self.seen + found;
        let mut next = end + 1;
        if self.held[end] == b'\r' {
            match self.held.get(next) {
                Some(b'\n') => next += 1,
                Some(_) => {}
                // A `\n` can still follow.
                None => {
                    self.seen = end;
                    return None;
                }
            }
        }
        let line = self.held[..end].to_vec();
        self.held.drain(..next);
        self.seen = 0;
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_should_be_safe_and_always_look_the_same() {
        for (text, clean) in [
            ("https://mcp.example.com/mcp", "https://mcp.example.com/mcp"),
            (" https://MCP.Example.com:443 ", "https://mcp.example.com/"),
            (
                "https://example.com:8443/a?b=c",
                "https://example.com:8443/a?b=c",
            ),
            ("http://127.0.0.1:3000/mcp", "http://127.0.0.1:3000/mcp"),
            ("http://localhost/", "http://localhost/"),
            ("http://[::1]:3000/mcp", "http://[::1]:3000/mcp"),
            ("https://192.168.1.4/mcp", "https://192.168.1.4/mcp"),
        ] {
            assert_eq!(Address::read(text).unwrap().to_string(), clean);
        }
        for text in [
            "",
            "mcp.example.com",
            "http://mcp.example.com",
            "http://127.0.0.1.example.com/",
            "http://127.0.0.2/",
            "ftp://example.com",
            "https://",
            "https://a@example.com/",
            "https://a:b@example.com/",
            "https://example.com:0/",
            "https://example.com:/",
            "https://example.com:99999/",
            "https://example.com/#a",
            "https://example.com/a/../b",
            "https://example.com/a/%2E./b",
            "https://example.com\\@evil.example/",
            "https://exa mple.com/",
            "https://.example.com/",
            "https://ex\u{e4}mple.com/",
            "file:///etc/passwd",
        ] {
            assert!(Address::read(text).is_err(), "{text}");
        }
    }

    #[test]
    fn only_addresses_of_the_internet_should_be_public() {
        for ip in [
            "1.1.1.1",
            "93.184.216.34",
            "2606:4700::1111",
            "::ffff:1.1.1.1",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.100.1.1",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "192.0.0.1",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::10.0.0.1",
            "64:ff9b::a00:1",
            "2002:a00:1::",
            "2001:db8::1",
            "2001::1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    /// RFC 8215 gives 64:ff9b:1::/48 to networks for their own translation, so the last 32 bits say
    /// nothing. RFC 6052 puts the address of a /48 into bits 48 to 88.
    #[test]
    fn a_translated_address_of_a_network_should_not_be_public() {
        // 192.168.1.1 behind 64:ff9b:1::/48, and 1.1.1.1 in the last 32 bits.
        assert!(!is_public("64:ff9b:1:c0a8:1:100:101:101".parse().unwrap()));
    }

    #[test]
    fn events_should_be_read_however_they_are_cut() {
        let text = ": hello\r\n\r\nevent: message\r\ndata: {\"a\":\r\ndata: 1}\r\n\r\n\
                    id: 3\rdata:two\r\rdata\n\ndatax: no\n\ndata: open";
        let all = |size: usize| {
            let mut events = Events::default();
            let mut found = Vec::new();
            for piece in text.as_bytes().chunks(size) {
                events.add(piece);
                while let Some(data) = events.next() {
                    found.push(String::from_utf8(data).unwrap());
                }
            }
            found
        };
        for size in [1, 2, 3, 7, 1000] {
            assert_eq!(all(size), ["{\"a\":\n1}", "two", ""], "{size}");
        }
    }
}
