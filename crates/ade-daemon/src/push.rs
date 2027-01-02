//! Notifications on phones: Web Push, sent by this server itself. `docs/phone.md` is the contract.
//!
//! An address of a push service is a secret of the phone. It is never in a log or an answer.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use axum::http::header::{
    AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE, HOST, HeaderName, HeaderValue,
};
use axum::http::{Request, StatusCode, Uri};
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use futures_util::StreamExt;
use http_body_util::Full;
use hyper::body::Bytes;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use ring::{aead, agreement, digest, hkdf};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::Message as FarMessage;
use tokio_util::sync::{CancellationToken, DropGuard};
use zeroize::Zeroizing;

use crate::http::Failure;
use crate::model::{Limit, Session, Snoozed, Status, Waiting};
use crate::store::now_ms;
use crate::{App, far, hex, log, outgoing};

const KEY_FILE: &str = "push.key";
/// Push services want to know whom to write to. Apple refuses messages without it. A real address
/// would say whose server this is, so it is a made-up one.
const SENDER: &str = "mailto:ade@example.com";
/// Every text is filled up to this, so that its length says nothing.
const TEXT_SIZE: usize = 2048;
/// How long a push service keeps it for a phone that is off.
const KEEP_SECONDS: &str = "86400";
const SIGNED_FOR_SECONDS: i64 = 12 * 60 * 60;
const PATIENCE: Duration = Duration::from_secs(20);
/// After an attempt that failed, as a multiple of the time that a session must need the user.
const WAITS: [u32; 4] = [0, 1, 6, 24];
const MAX_NAME: usize = 40;
const MAX_ENDPOINT: usize = 2048;
/// How many notifications one server can cause in a minute. More say nothing that helps.
const MOST_A_MINUTE: usize = 20;
/// Of another server: how many sessions are looked at, and how long an id or a name is, in bytes.
const MOST_SESSIONS: usize = 5000;
const LONGEST_TEXT: usize = 300;
/// Between two attempts to reach another server.
const FIRST_PAUSE: Duration = Duration::from_secs(2);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// Another server gives a sign of life more often than this.
const MAX_SILENCE: Duration = Duration::from_secs(25);

/// Where notifications of a phone go, as its browser gives it. No `Debug`, because it is a secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    endpoint: String,
    keys: Keys,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Keys {
    /// The public key of the browser, and a secret that it shares with this server.
    p256dh: String,
    auth: String,
}

impl Target {
    fn keys(&self) -> Option<([u8; 65], [u8; 16])> {
        let read = |text: &str| {
            let text = text.trim_end_matches('=');
            BASE64_URL_SAFE_NO_PAD.decode(text).ok()
        };
        let key: [u8; 65] = read(&self.keys.p256dh)?.try_into().ok()?;
        let auth = read(&self.keys.auth)?.try_into().ok()?;
        (key[0] == 4).then_some((key, auth))
    }
}

pub struct Push {
    key: EcdsaKeyPair,
    /// Mixed into names that a push service sees.
    salt: Zeroizing<Vec<u8>>,
    random: SystemRandom,
    /// One more address, for tests.
    test: Option<String>,
    wait: Duration,
}

impl Push {
    pub fn open(folder: &Path, test: Option<String>, wait: Duration) -> Result<Self> {
        let test = test.map(|origin| {
            let port = origin.strip_prefix("http://localhost:");
            let is_port = port.is_some_and(|port| port.parse::<u16>().is_ok());
            ensure!(is_port, "--push-test must be http://localhost:<port>");
            Ok(origin)
        });
        let random = SystemRandom::new();
        let salt = read_key(&folder.join(KEY_FILE), &random)?;
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &salt, &random)
            .map_err(|_| anyhow!("push.key in the data folder is damaged"))?;
        Ok(Self {
            key,
            salt,
            random,
            test: test.transpose()?,
            wait,
        })
    }

    /// As browsers want it.
    pub fn public_key(&self) -> String {
        BASE64_URL_SAFE_NO_PAD.encode(self.key.public_key())
    }

    /// Whether this is an address of a known push service, with usable keys.
    pub fn may_send_to(&self, target: &Target) -> bool {
        target.keys().is_some() && self.place(&target.endpoint).is_some()
    }

    fn place(&self, endpoint: &str) -> Option<Place> {
        if endpoint.len() > MAX_ENDPOINT || !endpoint.bytes().all(|b| b.is_ascii_graphic()) {
            return None;
        }
        let uri: Uri = endpoint.parse().ok()?;
        let path = uri.path_and_query()?.as_str().to_owned();
        if let Some(test) = &self.test
            && endpoint.starts_with(&format!("{test}/"))
        {
            let host = test.strip_prefix("http://")?.to_owned();
            let origin = test.clone();
            return Some(Place {
                origin,
                host,
                path,
                secure: false,
            });
        }
        let authority = uri.authority()?.as_str();
        let host = authority.strip_suffix(":443").unwrap_or(authority);
        let is_name =
            |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.';
        let is_known = ["fcm.googleapis.com", "updates.push.services.mozilla.com"].contains(&host)
            || [".push.apple.com", ".notify.windows.com"]
                .iter()
                .any(|end| host.strip_suffix(end).is_some_and(|name| !name.is_empty()));
        (uri.scheme_str() == Some("https") && host.bytes().all(is_name) && is_known).then(|| {
            Place {
                origin: format!("https://{host}"),
                host: host.to_owned(),
                path,
                secure: true,
            }
        })
    }

    /// The same for the same session, and it says nothing to a push service.
    fn topic(&self, name: &str) -> String {
        let mut text = self.salt.to_vec();
        text.extend_from_slice(name.as_bytes());
        let text = Zeroizing::new(text);
        let sum = digest::digest(&digest::SHA256, &text);
        BASE64_URL_SAFE_NO_PAD.encode(&sum.as_ref()[..24])
    }

    /// Shows a push service that this comes from the server with this key.
    fn signature(&self, origin: &str) -> Result<HeaderValue> {
        let part = |value: serde_json::Value| BASE64_URL_SAFE_NO_PAD.encode(value.to_string());
        let until = now_ms() / 1000 + SIGNED_FOR_SECONDS;
        let text = format!(
            "{}.{}",
            part(json!({ "typ": "JWT", "alg": "ES256" })),
            part(json!({ "aud": origin, "exp": until, "sub": SENDER }))
        );
        let signature = self
            .key
            .sign(&self.random, text.as_bytes())
            .map_err(|_| anyhow!("cannot sign"))?;
        let signature = BASE64_URL_SAFE_NO_PAD.encode(signature);
        let value = format!("vapid t={text}.{signature}, k={}", self.public_key());
        Ok(HeaderValue::from_str(&value)?)
    }

    /// RFC 8291: only the browser of the phone can read it.
    fn seal(&self, text: &str, target: &Target) -> Result<Vec<u8>> {
        let (theirs, auth) = target.keys().context("wrong keys")?;
        let wrong = |_| anyhow!("cannot encrypt");
        let own = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &self.random)
            .map_err(wrong)?;
        let own_public = own.compute_public_key().map_err(wrong)?;
        let mut salt = [0; 16];
        self.random.fill(&mut salt).map_err(wrong)?;
        let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, theirs);
        let sealed = agreement::agree_ephemeral(own, &peer, |shared| {
            seal_with(text, shared, &theirs, own_public.as_ref(), &auth, salt)
        });
        sealed.map_err(wrong)?
    }
}

/// The steps of RFC 8291 and RFC 8188, with one record.
fn seal_with(
    text: &str,
    shared: &[u8],
    theirs: &[u8],
    ours: &[u8],
    auth: &[u8],
    salt: [u8; 16],
) -> Result<Vec<u8>> {
    struct Length(usize);
    impl hkdf::KeyType for Length {
        fn len(&self) -> usize {
            self.0
        }
    }
    let wrong = |_| anyhow!("cannot encrypt");
    fn derive<const N: usize>(from: &hkdf::Prk, info: &[&[u8]]) -> Result<[u8; N]> {
        let mut out = [0; N];
        from.expand(info, Length(N))
            .and_then(|made| made.fill(&mut out))
            .map_err(|_| anyhow!("cannot encrypt"))?;
        Ok(out)
    }
    ensure!(text.len() < TEXT_SIZE, "this text is too long");
    let both = hkdf::Salt::new(hkdf::HKDF_SHA256, auth).extract(shared);
    let both: [u8; 32] = derive(&both, &[b"WebPush: info\0", theirs, ours])?;
    let secret = hkdf::Salt::new(hkdf::HKDF_SHA256, &salt).extract(&both);
    let key: [u8; 16] = derive(&secret, &[b"Content-Encoding: aes128gcm\0"])?;
    let nonce: [u8; 12] = derive(&secret, &[b"Content-Encoding: nonce\0"])?;

    // 2 ends the last record, and zeros fill it up.
    let mut record = text.as_bytes().to_vec();
    record.push(2);
    record.resize(TEXT_SIZE, 0);
    let key = aead::UnboundKey::new(&aead::AES_128_GCM, &key).map_err(wrong)?;
    aead::LessSafeKey::new(key)
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::empty(),
            &mut record,
        )
        .map_err(wrong)?;

    let mut message = salt.to_vec();
    message.extend_from_slice(&4096_u32.to_be_bytes());
    message.push(u8::try_from(ours.len())?);
    message.extend_from_slice(ours);
    message.extend_from_slice(&record);
    Ok(message)
}

/// Makes the key at the first start.
fn read_key(file: &Path, random: &SystemRandom) -> Result<Zeroizing<Vec<u8>>> {
    let unhex = |text: &str| -> Option<Vec<u8>> {
        let text = text.trim().as_bytes();
        let pairs = text.chunks(2).map(|pair| {
            let pair = std::str::from_utf8(pair).ok().filter(|p| p.len() == 2)?;
            u8::from_str_radix(pair, 16).ok()
        });
        pairs.collect()
    };
    match std::fs::read_to_string(file) {
        Ok(text) => {
            let key = unhex(&Zeroizing::new(text)).context("push.key is damaged")?;
            return Ok(Zeroizing::new(key));
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("cannot read push.key"),
    }
    let key = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, random)
        .map_err(|_| anyhow!("no random numbers"))?;
    let new = file.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut options = std::fs::OpenOptions::new();
    let mut open = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&new)?;
    open.write_all(Zeroizing::new(hex(key.as_ref())).as_bytes())?;
    open.sync_all()?;
    std::fs::rename(&new, file)?;
    Ok(Zeroizing::new(key.as_ref().to_vec()))
}

// ---- Sending ----

struct Place {
    origin: String,
    host: String,
    path: String,
    secure: bool,
}

static TLS: LazyLock<Result<TlsConnector, rustls::Error>> = LazyLock::new(|| {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.into(),
    };
    #[expect(
        deprecated,
        reason = "the other one is far larger. The text in here is encrypted once more"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
});

impl Push {
    /// Gives the status of the answer. It never follows one to another address.
    async fn post(&self, target: &Target, text: &str, topic: &str) -> Result<StatusCode> {
        let place = self.place(&target.endpoint).context("a wrong address")?;
        let request = Request::post(place.path)
            .header(HOST, &place.host)
            .header(AUTHORIZATION, self.signature(&place.origin)?)
            .header(CONTENT_TYPE, "application/octet-stream")
            .header(CONTENT_ENCODING, "aes128gcm")
            .header(HeaderName::from_static("ttl"), KEEP_SECONDS)
            .header(HeaderName::from_static("urgency"), "high")
            .header(HeaderName::from_static("topic"), topic)
            .body(Full::new(Bytes::from(self.seal(text, target)?)))?;
        let answer = async {
            if !place.secure {
                return outgoing::send(TcpStream::connect(&place.host).await?, request).await;
            }
            let stream = TcpStream::connect((place.host.as_str(), 443)).await?;
            let tls = TLS.as_ref().map_err(|error| anyhow!(error.clone()))?;
            let name = ServerName::try_from(place.host.clone())?;
            outgoing::send(tls.connect(name, stream).await?, request).await
        };
        Ok(timeout(PATIENCE, answer).await??.status())
    }
}

/// Sends one notification to one phone, and tries again when the push service fails. `over` ends it
/// when it is not true any more.
async fn deliver(
    app: Arc<App>,
    phone: String,
    text: Arc<str>,
    topic: Arc<str>,
    over: CancellationToken,
) {
    for wait in WAITS {
        tokio::select! {
            biased;
            () = app.stop.cancelled() => return,
            () = over.cancelled() => return,
            () = tokio::time::sleep(app.push.wait * wait) => {}
        }
        // The phone can be gone by now, or someone looks at it.
        let Some(target) = app.phones.push_of(&phone) else {
            return;
        };
        match app.push.post(&target, &text, &topic).await {
            Ok(status) if status.is_success() => return,
            Ok(StatusCode::NOT_FOUND | StatusCode::GONE) => {
                if let Err(error) = app.phones.forget_push(&phone, &target).await {
                    log(format_args!(
                        "cannot forget where a phone gets notifications: {error:#}"
                    ));
                }
                return;
            }
            Ok(StatusCode::TOO_MANY_REQUESTS | StatusCode::REQUEST_TIMEOUT) | Err(_) => {}
            Ok(status) if status.is_server_error() => {}
            Ok(status) => {
                log(format_args!(
                    "a push service refused a notification: {status}"
                ));
                return;
            }
        }
    }
    log(format_args!("a notification could not be sent"));
}

// ---- When ----

/// What is looked at in a session, on this server or on another one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Light {
    id: String,
    project: String,
    agent: String,
    status: Status,
    status_at: i64,
    waiting: Option<Waiting>,
    settled: bool,
    live: bool,
    link: Option<User>,
    #[serde(default)]
    asker: Option<String>,
    #[serde(default)]
    side: bool,
    #[serde(default)]
    schedule: Option<OfSchedule>,
    #[serde(default)]
    limit: Option<Limit>,
    #[serde(default)]
    snoozed: Option<Snoozed>,
}

/// The run of a schedule.
#[derive(Deserialize)]
struct OfSchedule {
    over: bool,
    waits: bool,
}

/// Another server, whose agents use the session.
#[derive(Deserialize)]
struct User {
    name: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Seen {
    linked: bool,
    /// It works for another agent here.
    helps: bool,
    /// Nobody can answer a schedule. What its run found is news when it is over.
    alone: bool,
    /// The run of a schedule needed the user.
    left: bool,
    /// A limit ended the turn.
    limited: bool,
    status: Status,
    status_at: i64,
    waiting: Option<Waiting>,
    settled: bool,
    /// The user wants to see it then.
    until: Option<i64>,
}

struct News {
    at: Instant,
    seen: Seen,
    /// It was snoozed, and its time has come.
    back: bool,
    project: String,
    agent: String,
    /// When something else is true of the session.
    over: CancellationToken,
}

/// The sessions of one server.
#[derive(Default)]
struct Watch {
    known: HashMap<String, Seen>,
    /// What to say when it is still so a moment later.
    due: HashMap<String, News>,
    /// What was said of a session stays true until the guard goes.
    true_now: HashMap<String, DropGuard>,
    /// The first list is not news.
    started: bool,
    said: Vec<Instant>,
}

impl Watch {
    /// The whole list of another server, after each connection. What is not in it is gone.
    fn hear_all(&mut self, sessions: &[Light], wait: Duration) {
        let ids: HashSet<_> = sessions.iter().map(|one| one.id.as_str()).collect();
        self.known.retain(|id, _| ids.contains(id.as_str()));
        self.due.retain(|id, _| ids.contains(id.as_str()));
        self.true_now.retain(|id, _| ids.contains(id.as_str()));
        for session in sessions {
            self.hear(session, wait);
        }
        self.started = true;
    }

    /// Another server can be hacked, so it can't fill the memory of this one.
    fn hear(&mut self, session: &Light, wait: Duration) {
        let Light {
            id, project, agent, ..
        } = session;
        let fits = [id, project, agent].iter().all(|t| t.len() <= LONGEST_TEXT);
        if fits && (self.known.len() < MOST_SESSIONS || self.known.contains_key(id)) {
            self.note(session, wait);
        }
    }

    fn note(&mut self, session: &Light, wait: Duration) {
        let seen = Seen {
            linked: session.link.is_some(),
            helps: session.asker.is_some(),
            alone: session.schedule.as_ref().is_some_and(|run| !run.over),
            left: session.schedule.as_ref().is_some_and(|run| run.waits),
            limited: session.limit.is_some(),
            status: session.status,
            status_at: session.status_at,
            waiting: session.waiting,
            settled: session.settled,
            until: session.snoozed.map(|snoozed| snoozed.until),
        };
        let before = self.known.insert(session.id.clone(), seen);
        if before == Some(seen) {
            return;
        }
        self.due.remove(&session.id);
        self.true_now.remove(&session.id);
        // The user knew all of it, and wants it back.
        let until = before.and_then(|before| before.until);
        let slept = before.filter(|before| before.until.is_some());
        let nothing_new = slept.map(|before| Seen {
            until: None,
            ..before
        }) == Some(seen);
        // The clock of another server is not quite the same.
        let back = nothing_new && until.is_some_and(|until| until <= now_ms() + 60_000);
        if seen.until.is_some() || nothing_new && !back {
            return;
        }
        // The end of its work is news for the agent there, and not for the user.
        let is_news = match seen.status {
            _ if session.side => false,
            _ if back => true,
            _ if seen.alone => false,
            Status::Running => false,
            Status::Done => !seen.linked && !seen.helps,
            Status::NeedsYou => true,
        };
        if self.started && session.live && !seen.settled && is_news {
            let news = News {
                at: Instant::now() + wait,
                seen,
                back,
                project: session.project.clone(),
                agent: match &session.link {
                    Some(user) => user.name.clone(),
                    None => session.agent.clone(),
                },
                over: CancellationToken::new(),
            };
            self.due.insert(session.id.clone(), news);
        }
    }

    fn next(&self) -> Option<Instant> {
        self.due.values().map(|news| news.at).min()
    }

    fn take(&mut self) -> Vec<(String, News)> {
        let now = Instant::now();
        let mut taken: Vec<_> = self.due.extract_if(|_, news| news.at <= now).collect();
        self.said.retain(|at| now - *at < Duration::from_secs(60));
        taken.truncate(MOST_A_MINUTE.saturating_sub(self.said.len()));
        self.said.extend(taken.iter().map(|_| now));
        for (session, news) in &taken {
            let guard = news.over.clone().drop_guard();
            self.true_now.insert(session.clone(), guard);
        }
        taken
    }

    /// Waits for the next one that is due. Never ends without one.
    async fn ready(&self) {
        match self.next() {
            Some(at) => tokio::time::sleep_until(at).await,
            None => std::future::pending().await,
        }
    }
}

/// Only names, and nothing that the user or the agent wrote.
fn words(seen: &Seen, back: bool, agent: &str) -> String {
    match (seen.status, seen.waiting) {
        (Status::NeedsYou, Some(Waiting::Question)) => format!("{agent} has a question"),
        (Status::NeedsYou, Some(Waiting::Value)) => {
            format!("{agent} needs a value. Answer on your computer")
        }
        (Status::NeedsYou, Some(Waiting::Command)) if seen.linked => {
            format!("{agent} wants to use this server. Answer on your computer")
        }
        (Status::NeedsYou, Some(Waiting::Command)) => {
            format!("{agent} wants to run a command with secrets. Answer on your computer")
        }
        (Status::NeedsYou, Some(Waiting::Proposal)) => {
            format!("{agent} wrote something to send. Look at it on your computer")
        }
        (Status::NeedsYou, _) => format!("{agent} needs your approval"),
        _ if back => format!("A snoozed session of {agent} is back"),
        _ if seen.limited => format!("{agent} reached a limit"),
        _ if seen.left => format!("{agent} needs you to go on"),
        (Status::Done | Status::Running, _) => format!("{agent} is done"),
    }
}

/// On one line, without hidden characters, and short.
fn name(text: &str) -> String {
    let shown: String = text
        .chars()
        .filter(|&c| !crate::describe::is_hidden(c))
        .take(MAX_NAME + 1)
        .collect();
    let shown = shown.trim();
    if shown.chars().count() > MAX_NAME {
        let cut: String = shown.chars().take(MAX_NAME - 1).collect();
        return format!("{cut}…");
    }
    shown.to_owned()
}

/// `machine` is empty for this server.
fn say(app: &Arc<App>, machine: &str, server: &str, agent: &str, session: &str, news: &News) {
    let topic: Arc<str> = app.push.topic(&format!("{machine}/{session}")).into();
    let text = json!({
        "title": format!("{} on {}", name(&news.project), name(server)),
        "body": words(&news.seen, news.back, &name(agent)),
        "server": machine,
        "session": session,
        "tag": &*topic,
    });
    let text: Arc<str> = text.to_string().into();
    for phone in app.phones.ids() {
        if app.phones.push_of(&phone).is_some() {
            let (text, topic) = (Arc::clone(&text), Arc::clone(&topic));
            let over = news.over.clone();
            app.tasks
                .spawn(deliver(Arc::clone(app), phone, text, topic, over));
        }
    }
}

/// Looks at all servers while a phone wants notifications.
pub async fn run(app: Arc<App>) {
    let mut wanted = app.phones.wanted();
    loop {
        tokio::select! {
            () = app.stop.cancelled() => return,
            on = wanted.wait_for(|on| *on) => if on.is_err() { return },
        }
        tokio::select! {
            () = app.stop.cancelled() => return,
            _ = wanted.wait_for(|on| !*on) => {}
            () = async { tokio::join!(watch_here(&app), watch_others(&app)); } => {}
        }
    }
}

async fn watch_here(app: &Arc<App>) {
    let mut commits = app.store.sessions();
    let mut watch = Watch::default();
    loop {
        {
            let sessions = commits.borrow_and_update();
            for entry in sessions.values() {
                watch.note(&Light::from(&entry.session), app.push.wait);
            }
        }
        watch.started = true;
        tokio::select! {
            changed = commits.changed() => if changed.is_err() { return },
            () = watch.ready() => {}
        }
        for (session, news) in watch.take() {
            let server = own_name(app).await;
            let agent = app.agents.program(&news.agent);
            let agent = agent
                .as_ref()
                .map_or(news.agent.as_str(), |program| &program.name);
            say(app, "", &server, agent, &session, &news);
        }
    }
}

async fn own_name(app: &App) -> String {
    let machines = app.shared.machines().await.unwrap_or_default();
    let own = machines.into_iter().next();
    own.map_or_else(|| "your computer".to_owned(), |own| own.name)
}

impl From<&Session> for Light {
    fn from(session: &Session) -> Self {
        Self {
            id: session.id.clone(),
            project: session.project.clone(),
            agent: session.agent.clone(),
            status: session.status,
            status_at: session.status_at,
            waiting: session.waiting,
            settled: session.settled,
            live: session.live,
            link: session.link.as_ref().map(|link| User {
                name: link.name.clone(),
            }),
            asker: session.asker.clone(),
            side: session.side,
            schedule: session.schedule.as_ref().map(|run| OfSchedule {
                over: run.over,
                waits: run.waits,
            }),
            limit: session.limit,
            snoozed: session.snoozed,
        }
    }
}

/// One task for each other server of the group. They end with this function.
async fn watch_others(app: &Arc<App>) {
    let mut shared = app.shared.changes();
    let mut running = JoinSet::new();
    let mut known: HashMap<String, tokio::task::AbortHandle> = HashMap::new();
    loop {
        let machines = app.shared.machines().await.unwrap_or_default();
        let servers = machines.into_iter().skip(1).filter(|one| !one.client);
        let servers: HashMap<_, _> = servers.map(|one| (one.id, one.name)).collect();
        known.retain(|id, task| {
            let stays = servers.contains_key(id);
            if !stays {
                task.abort();
            }
            stays
        });
        for id in servers.into_keys() {
            if let Entry::Vacant(place) = known.entry(id) {
                let other = watch_other(Arc::clone(app), place.key().clone());
                place.insert(running.spawn(other));
            }
        }
        if shared.changed().await.is_err() {
            return;
        }
        while running.try_join_next().is_some() {}
    }
}

async fn watch_other(app: Arc<App>, machine: String) {
    let mut watch = Watch::default();
    let mut pause = FIRST_PAUSE;
    loop {
        let started = Instant::now();
        // It can be off for hours, and that is no news.
        let _ = listen(&app, &machine, &mut watch).await;
        pause = if started.elapsed() > LONGEST_PAUSE {
            FIRST_PAUSE
        } else {
            (pause * 2).min(LONGEST_PAUSE)
        };
        tokio::time::sleep(pause).await;
    }
}

/// Hears of the sessions of another server until the connection ends. After a no of that server,
/// nothing is said of it any more.
async fn listen(app: &Arc<App>, machine: &str, watch: &mut Watch) -> Result<()> {
    #[derive(Deserialize)]
    struct Agent {
        id: String,
        name: String,
    }
    #[derive(Deserialize)]
    struct AgentList {
        agents: Vec<Agent>,
    }
    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Said {
        Ready {
            sessions: Vec<Light>,
        },
        Session {
            session: Light,
        },
        #[serde(other)]
        Other,
    }
    let failed = |failure: Failure| anyhow!(failure.1);
    let mut socket = match far::join(app, machine).await {
        Ok(socket) => socket,
        Err(failure) => {
            if matches!(failure.0, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND) {
                *watch = Watch::default();
            }
            return Err(failed(failure));
        }
    };
    let agents: AgentList = far::small(app, machine, "/agents".to_owned())
        .await
        .map_err(failed)?;
    let agents: HashMap<_, _> = agents
        .agents
        .into_iter()
        .map(|one| (one.id, one.name))
        .collect();
    loop {
        tokio::select! {
            said = timeout(MAX_SILENCE, socket.next()) => {
                let message = said?.context("it is gone")??;
                if far::is_over(&message) {
                    *watch = Watch::default();
                    return Ok(());
                }
                let FarMessage::Text(text) = message else {
                    continue;
                };
                match serde_json::from_str(&text) {
                    Ok(Said::Ready { sessions }) => {
                        watch.hear_all(&sessions, app.push.wait);
                    }
                    Ok(Said::Session { session }) => watch.hear(&session, app.push.wait),
                    Ok(Said::Other) | Err(_) => {}
                }
            }
            () = watch.ready() => {}
        }
        for (session, news) in watch.take() {
            let machines = app.shared.machines().await?;
            let server = machines.into_iter().find(|one| one.id == machine);
            let server = server.context("it left the group")?.name;
            let agent = agents.get(&news.agent).map_or("An agent", String::as_str);
            say(app, machine, &server, agent, &session, &news);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push() -> (tempfile::TempDir, Push) {
        let folder = tempfile::tempdir().unwrap();
        let test = Some("http://localhost:4000".to_owned());
        let push = Push::open(folder.path(), test, Duration::ZERO).unwrap();
        (folder, push)
    }

    #[test]
    fn only_known_push_services_should_get_something() {
        let (_folder, push) = push();
        for good in [
            "https://fcm.googleapis.com/fcm/send/abc:def",
            "https://fcm.googleapis.com:443/wp/abc",
            "https://updates.push.services.mozilla.com/wpush/v2/abc",
            "https://web.push.apple.com/abc",
            "https://wns2-par02p.notify.windows.com/w/?token=abc",
            "http://localhost:4000/abc",
        ] {
            assert!(push.place(good).is_some(), "{good}");
        }
        for bad in [
            "",
            "http://fcm.googleapis.com/a",
            "https://fcm.googleapis.com:444/a",
            "https://fcm.googleapis.com.example.com/a",
            "https://x@fcm.googleapis.com/a",
            "https://fcm.googleapis.com@example.com/a",
            "https://example.com/fcm.googleapis.com",
            "https://example.com#.push.apple.com/",
            "https://example.com?.push.apple.com/",
            "https://.push.apple.com/a",
            "https://evil-push.apple.com.example.com/a",
            "https://127.0.0.1/a",
            "https://localhost:4000/a",
            "http://localhost:4001/a",
            "http://localhost:40000/a",
            "http://localhost:4000@example.com/a",
            "https://fcm.googleapis.com/a b",
            "https://fcm.googleapis.com/a\r\nX: y",
        ] {
            assert!(push.place(bad).is_none(), "{bad}");
        }
        assert!(
            push.place(&format!("https://web.push.apple.com/{}", "a".repeat(2048)))
                .is_none()
        );
    }

    #[test]
    fn a_key_should_stay_the_same_and_be_private() {
        use std::os::unix::fs::PermissionsExt;
        let (folder, push) = push();
        let again = Push::open(folder.path(), None, Duration::ZERO).unwrap();
        assert_eq!(push.public_key(), again.public_key());
        let mode = folder
            .path()
            .join(KEY_FILE)
            .metadata()
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_ne!(push.topic("/a"), push.topic("/b"));
        assert_eq!(push.topic("/a"), again.topic("/a"));
        assert_eq!(push.topic("/a").len(), 32);
    }

    /// The example in appendix A of RFC 8291.
    #[test]
    fn a_text_should_be_sealed_as_the_standard_says() {
        let read = |text: &str| BASE64_URL_SAFE_NO_PAD.decode(text).unwrap();
        let theirs = read(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        );
        let ours = read(
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        );
        let shared = read("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs");
        let auth = read("BTBZMqHH6r4Tts7J_aSIgg");
        let salt: [u8; 16] = read("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let text = "When I grow up, I want to be a watermelon";
        let message = seal_with(text, &shared, &theirs, &ours, &auth, salt).unwrap();
        let wanted = read(
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN",
        );
        // Here the text is filled up, so only the beginning is the same, and the tag is not.
        let same = 16 + 4 + 1 + 65 + text.len() + 1;
        assert_eq!(message[..same], wanted[..same]);
        assert_eq!(message.len(), 16 + 4 + 1 + 65 + TEXT_SIZE + 16);
    }

    #[test]
    fn names_should_be_short_and_have_nothing_hidden() {
        assert_eq!(name("acme-api"), "acme-api");
        assert_eq!(name("a\u{202e}b\nc\u{200b}"), "abc");
        assert_eq!(name(&"x".repeat(41)), format!("{}…", "x".repeat(39)));
    }

    fn light(status: Status, status_at: i64) -> Light {
        Light {
            id: "a".into(),
            project: "acme-api".into(),
            agent: "fake".into(),
            status,
            status_at,
            waiting: None,
            settled: false,
            live: true,
            link: None,
            asker: None,
            side: false,
            schedule: None,
            limit: None,
            snoozed: None,
        }
    }

    #[test]
    fn what_another_server_does_here_should_be_news_only_when_it_asks() {
        let mut watch = Watch {
            started: true,
            ..Watch::default()
        };
        let linked = |status| Light {
            waiting: (status == Status::NeedsYou).then_some(Waiting::Command),
            link: Some(User {
                name: "hetzner-1".into(),
            }),
            ..light(status, 1)
        };
        watch.note(&linked(Status::NeedsYou), Duration::ZERO);
        let (_, news) = watch.take().remove(0);
        assert_eq!(
            words(&news.seen, news.back, &news.agent),
            "hetzner-1 wants to use this server. Answer on your computer"
        );
        watch.note(&linked(Status::Done), Duration::ZERO);
        assert!(watch.take().is_empty());
    }

    #[test]
    fn only_what_is_new_and_stays_should_be_said() {
        let mut watch = Watch::default();
        watch.note(&light(Status::Done, 1), Duration::ZERO);
        watch.started = true;
        assert!(watch.take().is_empty(), "the first list is not news");
        watch.note(&light(Status::Done, 1), Duration::ZERO);
        assert!(watch.take().is_empty());
        watch.note(&light(Status::NeedsYou, 2), Duration::ZERO);
        watch.note(&light(Status::Running, 3), Duration::ZERO);
        assert!(watch.take().is_empty(), "it went on");
        watch.note(&light(Status::Done, 4), Duration::ZERO);
        assert_eq!(watch.take().len(), 1);
        assert!(watch.take().is_empty(), "once");
        for at in 5..100 {
            watch.note(&light(Status::Done, at), Duration::ZERO);
            watch.take();
        }
        assert_eq!(watch.said.len(), MOST_A_MINUTE);
    }

    #[test]
    fn a_snoozed_session_should_be_quiet_until_it_is_back() {
        let now = now_ms();
        let slept = |until, status, at| Light {
            snoozed: Some(Snoozed { until, since: 1 }),
            ..light(status, at)
        };
        let mut watch = Watch::default();
        watch.hear_all(&[light(Status::Running, 1)], Duration::ZERO);
        let mut hear = |session: Light| {
            watch.hear(&session, Duration::ZERO);
            let said = watch.take();
            let words = |(_, news): &(String, News)| words(&news.seen, news.back, "Claude");
            said.first().map(words)
        };
        assert_eq!(hear(slept(now - 1, Status::Running, 1)), None);
        assert_eq!(hear(slept(now - 1, Status::Done, 2)), None, "it sleeps");
        let back = Some("A snoozed session of Claude is back".to_owned());
        assert_eq!(hear(light(Status::Done, 2)), back);
        let later = now + 3_600_000;
        assert_eq!(hear(slept(later, Status::Done, 2)), None);
        assert_eq!(hear(light(Status::Done, 2)), None, "the user woke it");
        assert_eq!(hear(slept(later, Status::Running, 3)), None);
        let needs = Some("Claude needs your approval".to_owned());
        assert_eq!(hear(light(Status::NeedsYou, 4)), needs);
    }

    #[test]
    fn what_was_said_should_be_over_when_something_else_is_true() {
        let mut watch = Watch::default();
        watch.hear_all(&[light(Status::Running, 1)], Duration::ZERO);
        let say = |watch: &mut Watch, at| {
            watch.hear(&light(Status::Done, at), Duration::ZERO);
            watch.take().remove(0).1.over
        };
        let first = say(&mut watch, 2);
        watch.hear(&light(Status::Done, 2), Duration::ZERO);
        assert!(!first.is_cancelled(), "nothing is new");
        watch.hear(&light(Status::Running, 3), Duration::ZERO);
        assert!(first.is_cancelled(), "it went on");
        let second = say(&mut watch, 4);
        watch.hear_all(&[], Duration::ZERO);
        assert!(second.is_cancelled(), "the session is gone");
        let third = say(&mut watch, 5);
        drop(watch);
        assert!(third.is_cancelled(), "nobody looks at this server any more");
    }

    #[test]
    fn another_server_should_not_fill_the_memory() {
        let mut watch = Watch::default();
        let named = |id: String| Light {
            id,
            ..light(Status::Done, 1)
        };
        watch.hear_all(&[], Duration::ZERO);
        watch.hear(&named("x".repeat(LONGEST_TEXT + 1)), Duration::ZERO);
        assert!(watch.known.is_empty(), "too long");
        for number in 0..MOST_SESSIONS + 10 {
            watch.hear(&named(number.to_string()), Duration::ZERO);
        }
        assert_eq!(watch.known.len(), MOST_SESSIONS);
        assert_eq!(watch.due.len(), MOST_SESSIONS);
        watch.hear_all(&[named("a".into())], Duration::ZERO);
        assert_eq!(
            (watch.known.len(), watch.due.len()),
            (1, 1),
            "only its list"
        );
    }
}
