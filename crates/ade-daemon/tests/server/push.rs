//! Notifications, against a pretend push service that decrypts them as a phone does.
//! `docs/phone.md` is the contract.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use p256::elliptic_curve::sec1::ToSec1Point;
use ring::{aead, hkdf, signature};
use serde_json::{Value, json};

use crate::agents::Home;
use crate::phone_far::Two;
use crate::phones::{Phone, connect, home_with};
use crate::support::PATIENCE;

const AUTH: [u8; 16] = [7; 16];
/// In the place of 5 seconds.
pub const WAIT: &str = "100";

fn text64(bytes: &[u8]) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(bytes)
}

fn read64(text: &str) -> Vec<u8> {
    BASE64_URL_SAFE_NO_PAD.decode(text).unwrap()
}

/// What arrived, as the browser of the phone reads it.
pub struct Note {
    pub path: String,
    head: String,
    length: usize,
    pub text: Value,
}

pub struct Service {
    port: u16,
    key: p256::SecretKey,
    pub notes: Arc<Mutex<Vec<Note>>>,
    /// What it answers.
    pub status: Arc<Mutex<u16>>,
}

impl Service {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let service = Self {
            port: listener.local_addr().unwrap().port(),
            key: p256::SecretKey::from_slice(&[9; 32]).unwrap(),
            notes: Arc::default(),
            status: Arc::new(Mutex::new(201)),
        };
        let (key, notes) = (service.key.clone(), Arc::clone(&service.notes));
        let status = Arc::clone(&service.status);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = BufReader::new(stream.unwrap());
                let (mut head, mut length) = (String::new(), 0);
                while !head.ends_with("\r\n\r\n") {
                    let start = head.len();
                    if stream.read_line(&mut head).unwrap() == 0 {
                        break;
                    }
                    let line = head[start..].to_lowercase();
                    if let Some(size) = line.strip_prefix("content-length:") {
                        length = size.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let path = head.split(' ').nth(1).unwrap().to_owned();
                let text = open(&key, &body);
                notes.lock().unwrap().push(Note {
                    path,
                    head,
                    length,
                    text,
                });
                let status = *status.lock().unwrap();
                let answer = format!(
                    "HTTP/1.1 {status} x\r\ncontent-length: 0\r\nlocation: http://localhost:1/\r\nconnection: close\r\n\r\n"
                );
                let _ = stream.get_mut().write_all(answer.as_bytes());
            }
        });
        service
    }

    pub fn origin(&self) -> String {
        format!("http://localhost:{}", self.port)
    }

    pub fn target(&self, path: &str) -> Value {
        let public = self.key.public_key().to_sec1_point(false);
        json!({
            "endpoint": format!("{}/{path}", self.origin()), "expirationTime": null,
            "keys": { "p256dh": text64(public.as_bytes()), "auth": text64(&AUTH) },
        })
    }

    pub fn count(&self) -> usize {
        self.notes.lock().unwrap().len()
    }

    /// The texts, when there are so many.
    pub async fn texts(&self, count: usize) -> Vec<Value> {
        let ends = Instant::now() + PATIENCE;
        while self.count() < count {
            assert!(Instant::now() < ends, "{} and not {count}", self.count());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let notes = self.notes.lock().unwrap();
        assert_eq!(notes.len(), count);
        notes.iter().map(|note| note.text.clone()).collect()
    }
}

/// RFC 8291, from the side of the phone.
fn open(key: &p256::SecretKey, body: &[u8]) -> Value {
    struct Length(usize);
    impl hkdf::KeyType for Length {
        fn len(&self) -> usize {
            self.0
        }
    }
    let derive = |salt: &[u8], from: &[u8], info: &[&[u8]], length: usize| {
        let mut out = vec![0; length];
        let secret = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(from);
        let made = secret.expand(info, Length(length)).unwrap();
        made.fill(&mut out).unwrap();
        out
    };
    let (salt, rest) = body.split_at(16);
    let (sender, sealed) = rest[5..].split_at(usize::from(rest[4]));
    let theirs = p256::PublicKey::from_sec1_bytes(sender).unwrap();
    let shared = p256::ecdh::diffie_hellman(key.to_nonzero_scalar(), theirs.as_affine());
    let own = key.public_key().to_sec1_point(false);
    let info: [&[u8]; 3] = [b"WebPush: info\0", own.as_bytes(), sender];
    let both = derive(&AUTH, shared.raw_secret_bytes(), &info, 32);
    let key = derive(salt, &both, &[b"Content-Encoding: aes128gcm\0"], 16);
    let nonce = derive(salt, &both, &[b"Content-Encoding: nonce\0"], 12);
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).unwrap());
    let nonce = aead::Nonce::try_assume_unique_for_key(&nonce).unwrap();
    let mut text = sealed.to_vec();
    let text = key.open_in_place(nonce, aead::Aad::empty(), &mut text);
    let text = text.unwrap();
    let end = text.iter().rposition(|&byte| byte != 0).unwrap();
    assert_eq!(text[end], 2, "the last record");
    serde_json::from_slice(&text[..end]).unwrap()
}

pub fn with_service(more: &[&str]) -> (Service, tempfile::TempDir, Home, Phone) {
    let service = Service::start();
    let flags = ["--push-test", &service.origin(), "--push-wait-ms", WAIT];
    let (app, home) = home_with(&[&flags, more].concat());
    let phone = connect(&home.server, "phone");
    (service, app, home, phone)
}

pub fn turn_on(phone: &Phone, target: &Value) {
    let answer = phone.post("/push", target);
    assert_eq!((answer.status, &*answer.body), (200, r#"{"ok":true}"#));
    assert_eq!(phone.get("/push").json()["on"], true);
}

#[tokio::test]
async fn each_state_should_be_said_without_anything_that_someone_wrote() {
    let (service, _app, home, phone) = with_service(&[]);
    assert_eq!(phone.get("/push").json()["on"], false);
    turn_on(&phone, &service.target("one"));
    let mut wanted = Vec::new();
    for (text, body) in [
        ("hello SECRET-TITLE", "Pretend is done"),
        ("ask SECRET-TITLE", "Pretend needs your approval"),
        ("question-one SECRET-TITLE", "Pretend has a question"),
    ] {
        let chat = home.start(text).await;
        wanted.push((chat.id.clone(), body));
        let said = service.texts(wanted.len()).await.pop().unwrap();
        assert_eq!(said["body"], body);
        assert_eq!(said["session"], chat.id);
        assert_eq!(said["server"], "");
        let title = said["title"].as_str().unwrap();
        assert!(title.starts_with("project on "), "{title}");
        let keys: Vec<_> = said.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 5, "{keys:?}");
    }
    let notes = service.notes.lock().unwrap();
    let key = phone.get("/push").json()["key"]
        .as_str()
        .unwrap()
        .to_owned();
    for note in notes.iter() {
        assert_eq!(note.length, notes[0].length, "all have the same size");
        let all = note.text.to_string();
        for hidden in ["SECRET", "/", "rm "] {
            assert!(!all.contains(hidden), "{all}");
        }
        assert_eq!(note.path, "/one");
        check_head(&note.head, &key);
    }
    let topics: Vec<_> = notes.iter().map(|note| &note.text["tag"]).collect();
    assert!(topics[0] != topics[1] && topics[1] != topics[2]);
}

fn check_head(head: &str, key: &str) {
    assert!(head.contains(&format!(", k={key}\r\n")), "{head}");
    let head = head.to_lowercase();
    for wanted in ["content-encoding: aes128gcm", "ttl: 86400", "topic: "] {
        assert!(head.contains(wanted), "{head}");
    }
}

#[tokio::test]
async fn nothing_should_be_sent_when_it_went_on_or_someone_looks() {
    let (service, _app, home, phone) = with_service(&[]);
    turn_on(&phone, &service.target("one"));
    let mut looking = phone.socket().await;
    looking
        .send(json!({ "type": "watching", "on": true }))
        .await;
    looking.send(json!({ "type": "ping", "id": 1 })).await;
    looking.next_of("pong").await;
    let mut chat = home.start("hello").await;
    chat.done().await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(service.count(), 0, "someone looks");

    // The app is hidden now.
    looking
        .send(json!({ "type": "watching", "on": false }))
        .await;
    looking.send(json!({ "type": "ping", "id": 2 })).await;
    looking.next_of("pong").await;
    chat.say("hello").await;
    service.texts(1).await;
    looking
        .send(json!({ "type": "watching", "on": true }))
        .await;
    drop(looking);
    // A connection that ended looks at nothing.
    let ends = Instant::now() + PATIENCE;
    while home.server.get("/phones").json()["phones"][0]["connected"] == true {
        assert!(Instant::now() < ends);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    chat.say("hello").await;
    service.texts(2).await;

    assert_eq!(phone.post("/push/off", &json!({})).status, 200);
    assert_eq!(phone.get("/push").json()["on"], false);
    chat.say("hello").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(service.count(), 2, "it is off");
}

#[tokio::test]
async fn a_removed_phone_should_get_nothing_and_the_others_should() {
    let (service, _app, home, first) = with_service(&[]);
    let second = connect(&home.server, "second");
    turn_on(&first, &service.target("first"));
    turn_on(&second, &service.target("second"));
    let mut chat = home.start("hello").await;
    chat.done().await;
    service.texts(2).await;
    first.post("/leave", &json!({}));
    chat.say("hello").await;
    service.texts(3).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let notes = service.notes.lock().unwrap();
    assert_eq!(notes.len(), 3);
    assert_eq!(notes[2].path, "/second");
}

#[tokio::test]
async fn an_address_that_is_over_should_be_forgotten_and_a_failure_tried_again() {
    let (service, _app, home, phone) = with_service(&[]);
    turn_on(&phone, &service.target("one"));
    *service.status.lock().unwrap() = 503;
    let mut chat = home.start("hello").await;
    chat.done().await;
    let same = service.texts(4).await;
    assert!(same.iter().all(|text| *text == same[0]));
    assert_eq!(phone.get("/push").json()["on"], true);

    // It follows nobody to another address, and doesn't ask again.
    *service.status.lock().unwrap() = 307;
    chat.say("hello").await;
    service.texts(5).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(service.count(), 5);

    *service.status.lock().unwrap() = 410;
    chat.say("hello").await;
    service.texts(6).await;
    let ends = Instant::now() + PATIENCE;
    while phone.get("/push").json()["on"] == true {
        assert!(Instant::now() < ends, "it is not forgotten");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn an_address_should_be_checked_and_stay_secret() {
    let (service, _app, mut home, phone) = with_service(&[]);
    let good = service.target("SECRET-ADDRESS");
    let other = |endpoint: &str| {
        let mut target = good.clone();
        target["endpoint"] = endpoint.into();
        target
    };
    let mut short = good.clone();
    short["keys"]["auth"] = "AAAA".into();
    for bad in [
        other("http://localhost:1/SECRET-ADDRESS"),
        other("https://example.com/SECRET-ADDRESS"),
        other("http://169.254.169.254/SECRET-ADDRESS"),
        other(""),
        short,
        json!({ "endpoint": "SECRET-ADDRESS" }),
        json!({}),
    ] {
        let answer = phone.post("/push", &bad);
        assert_eq!(answer.status, 400, "{bad}");
        assert!(!answer.body.contains("SECRET"), "{}", answer.body);
    }
    assert_eq!(phone.get("/push").json()["on"], false);
    turn_on(&phone, &good);
    for (path, by_phone) in [("/push", true), ("/phones", false), ("/sessions", false)] {
        let body = if by_phone {
            phone.get(path).body
        } else {
            home.server.get(path).body
        };
        assert!(!body.contains("SECRET"), "{body}");
    }
    *service.status.lock().unwrap() = 400;
    let mut chat = home.start("hello").await;
    chat.done().await;
    service.texts(1).await;
    let key = phone.get("/push").json()["key"].clone();

    // It is still on after a restart, with the same key.
    home.restart();
    let phone = Phone {
        port: home.server.ready["phonePort"].as_u64().unwrap() as u16,
        ..phone
    };
    assert_eq!(phone.get("/push").json(), json!({ "key": key, "on": true }));
    let logs = home.logs();
    assert!(logs.contains("refused a notification"), "{logs}");
    assert!(
        !logs.contains("SECRET") && !logs.contains(&service.port.to_string()),
        "{logs}"
    );
    let file = home.folder.path().join("ade.sqlite3");
    let saved = rusqlite::Connection::open(file).unwrap();
    let count = || -> i64 {
        let with = "SELECT count(*) FROM phones WHERE push IS NOT NULL";
        saved.query_row(with, [], |row| row.get(0)).unwrap()
    };
    assert_eq!(count(), 1);
    phone.post("/leave", &json!({}));
    assert_eq!(count(), 0);
}

#[tokio::test]
async fn sessions_of_another_server_should_be_said_too() {
    let service = Service::start();
    let origin = service.origin();
    let two = Two::new(true, &["--push-test", &origin, "--push-wait-ms", WAIT]);
    // What was there before is no news.
    two.far.start("hello").await.done().await;
    turn_on(&two.phone, &service.target("one"));
    let mut chat = two.far.start("ask").await;
    chat.asks(1).await;
    let ends = Instant::now() + PATIENCE;
    while service.count() == 0 {
        // The first connection to the other one can take longer than this session.
        assert!(Instant::now() < ends, "nothing came");
        tokio::time::sleep(Duration::from_millis(100)).await;
        if service.count() == 0 {
            chat = two.far.start("ask").await;
            chat.asks(1).await;
        }
    }
    let said = service.notes.lock().unwrap().last().unwrap().text.clone();
    assert_eq!(said["title"], "project on hetzner-1");
    assert_eq!(said["body"], "Pretend needs your approval");
    assert_eq!(said["server"], two.id);
}

#[tokio::test]
async fn a_push_service_should_be_able_to_check_who_sends() {
    let (service, _app, home, phone) = with_service(&[]);
    turn_on(&phone, &service.target("one"));
    home.start("hello").await.done().await;
    service.texts(1).await;
    let key = phone.get("/push").json()["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let head = service.notes.lock().unwrap()[0].head.clone();
    let token = head.split_once("vapid t=").unwrap().1;
    let token = token.split_once(',').unwrap().0;
    let (text, signed) = token.rsplit_once('.').unwrap();
    let claims: Value = serde_json::from_slice(&read64(text.split_once('.').unwrap().1)).unwrap();
    assert_eq!(claims["aud"], service.origin());
    let key = signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, read64(&key));
    key.verify(text.as_bytes(), &read64(signed)).unwrap();
}
