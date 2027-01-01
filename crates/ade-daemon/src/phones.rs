//! Phones that may connect, and the code that lets in a new one. `docs/phone.md` is the contract.
//!
//! A phone has a random key, and the server has only its hash. Keys, codes and names never go to
//! a log, also not inside an error.

use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Result, anyhow};
use rusqlite::params;
use serde::Serialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::{oneshot, watch};
use tokio_util::sync::CancellationToken;

use crate::agents::lock;
use crate::push::Target;
use crate::store::{Store, now_ms};
use crate::{random_hex, random_id};

/// Without letters and numbers that look alike: I, L, O, 0 and 1.
const CODE_LETTERS: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_LENGTH: usize = 6;
const MAX_TRIES: u32 = 5;
const MAX_PHONES: usize = 20;
const MAX_SOCKETS: usize = 4;
/// A phone that was not seen for this long is removed.
const MAX_ABSENCE_MS: i64 = 90 * 24 * 60 * 60 * 1000;
/// How often the date of a phone is saved while it is in use.
const SAVE_SEEN_MS: i64 = 60 * 1000;

type Hash = [u8; 32];

/// A phone as the desktop app sees it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    id: String,
    name: String,
    added_at: i64,
    last_seen_at: i64,
    connected: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewCode {
    code: String,
    expires_at: i64,
}

/// A phone that has shown its key.
#[derive(Clone)]
pub struct Known {
    pub id: String,
    pub name: String,
    /// Ends when the phone is removed.
    pub removed: CancellationToken,
}

/// Why the server closes a WebSocket of a phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closing {
    Removed,
    /// The phone opened more than the allowed number.
    Replaced,
}

struct Phone {
    id: String,
    name: String,
    key_hash: Hash,
    added_at: i64,
    last_seen_at: i64,
    /// The last date that was saved.
    saved_seen_at: i64,
    /// Where its notifications go. None while the user has not turned them on.
    push: Option<Target>,
    /// Oldest first.
    sockets: Vec<OpenSocket>,
    removed: CancellationToken,
}

/// However it goes, what it is asking for right now ends too.
impl Drop for Phone {
    fn drop(&mut self) {
        self.removed.cancel();
    }
}

struct OpenSocket {
    number: u64,
    /// The other server that it leads to. None for this one.
    to: Option<String>,
    /// Someone looks at the app now.
    watching: bool,
    close: oneshot::Sender<Closing>,
}

struct Code {
    text: [u8; CODE_LENGTH],
    made_at: i64,
    expires_at: i64,
    tries: u32,
}

#[derive(Default)]
struct State {
    phones: Vec<Phone>,
    code: Option<Code>,
    next_socket: u64,
}

impl State {
    fn phone(&mut self, id: &str) -> Option<&mut Phone> {
        self.phones.iter_mut().find(|phone| phone.id == id)
    }
}

pub struct Phones {
    store: Arc<Store>,
    code_ms: i64,
    state: Mutex<State>,
    /// Whether a phone wants notifications.
    wanted: watch::Sender<bool>,
}

impl Phones {
    pub async fn open(store: Arc<Store>, code_seconds: u32) -> Result<Arc<Self>> {
        let phones = store
            .read(|conn| {
                let mut query = conn.prepare(
                    "SELECT id, name, key_hash, added_at, last_seen_at, push FROM phones",
                )?;
                let phones = query.query_map([], |row| {
                    let last_seen_at = row.get(4)?;
                    let push: Option<String> = row.get(5)?;
                    Ok(Phone {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        key_hash: row.get(2)?,
                        added_at: row.get(3)?,
                        last_seen_at,
                        saved_seen_at: last_seen_at,
                        push: push.and_then(|push| serde_json::from_str(&push).ok()),
                        sockets: Vec::new(),
                        removed: CancellationToken::new(),
                    })
                })?;
                Ok(phones.collect::<Result<Vec<_>, _>>()?)
            })
            .await?;
        let state = State {
            phones,
            ..State::default()
        };
        let phones = Arc::new(Self {
            wanted: watch::Sender::new(false),
            store,
            code_ms: i64::from(code_seconds) * 1000,
            state: Mutex::new(state),
        });
        let state = phones.current();
        phones.say_wanted(&state);
        drop(state);
        Ok(phones)
    }

    /// The state, without phones that were away for too long.
    fn current(&self) -> MutexGuard<'_, State> {
        let mut state = self.lock();
        let oldest = now_ms() - MAX_ABSENCE_MS;
        let away = |phone: &Phone| phone.last_seen_at < oldest && phone.sockets.is_empty();
        if state.phones.iter().any(away) {
            state.phones.retain(|phone| !away(phone));
            self.say_wanted(&state);
            // If this fails, they are removed again after the next start.
            let _ = self.store.write(move |conn| {
                conn.execute("DELETE FROM phones WHERE last_seen_at < ?1", [oldest])?;
                Ok(())
            });
        }
        state
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub fn list(&self) -> Vec<Listed> {
        let state = self.current();
        let listed = state.phones.iter().map(|phone| Listed {
            id: phone.id.clone(),
            name: phone.name.clone(),
            added_at: phone.added_at,
            last_seen_at: phone.last_seen_at,
            connected: !phone.sockets.is_empty(),
        });
        listed.collect()
    }

    /// Makes a code, which replaces the previous one. None when there are too many phones.
    pub fn new_code(&self) -> Result<Option<NewCode>> {
        let text = random_code()?;
        let made_at = now_ms();
        let expires_at = made_at + self.code_ms;
        let mut state = self.current();
        if state.phones.len() >= MAX_PHONES {
            return Ok(None);
        }
        state.code = Some(Code {
            text,
            made_at,
            expires_at,
            tries: 0,
        });
        Ok(Some(NewCode {
            code: text.iter().map(|&letter| char::from(letter)).collect(),
            expires_at,
        }))
    }

    /// Adds a phone and gives its key, if the code is right. A right code works only once.
    pub async fn pair(self: &Arc<Self>, code: &str, name: String) -> Result<Option<String>> {
        if !self.use_code(code) {
            return Ok(None);
        }
        let key = random_hex::<32>()?;
        let now = now_ms();
        let phone = Phone {
            id: random_id(),
            name,
            key_hash: hash(key.as_bytes()),
            added_at: now,
            last_seen_at: now,
            saved_seen_at: now,
            push: None,
            sockets: Vec::new(),
            removed: CancellationToken::new(),
        };
        let phones = Arc::clone(self);
        // Both steps are on the writer thread, so a lost connection cannot stop between them.
        let saved = self.store.write(move |conn| {
            conn.execute(
                "INSERT INTO phones (id, name, key_hash, added_at, last_seen_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![phone.id, phone.name, phone.key_hash, now],
            )?;
            phones.lock().phones.push(phone);
            Ok(())
        })?;
        saved.await??;
        Ok(Some(key))
    }

    /// Takes the same steps for a wrong code, an old code and no code.
    fn use_code(&self, given: &str) -> bool {
        let given = given.trim().to_ascii_uppercase();
        let mut state = self.lock();
        let now = now_ms();
        // A clock that was set back must not make a code last longer.
        let valid = state
            .code
            .as_ref()
            .is_some_and(|code| (code.made_at..code.expires_at).contains(&now));
        let text = state.code.as_ref().map_or([0; CODE_LENGTH], |c| c.text);
        let right = bool::from(text.ct_eq(given.as_bytes())) && valid;
        let used_up = state.code.as_mut().is_some_and(|code| {
            code.tries += 1;
            code.tries >= MAX_TRIES
        });
        if right || !valid || used_up {
            state.code = None;
        }
        right
    }

    /// The phone with this key. It counts as seen.
    pub fn find(&self, key: &[u8]) -> Option<Known> {
        let given = hash(key);
        let mut state = self.current();
        let mut found = None;
        // Looks at every phone, so that the time does not tell which one is near.
        for (index, phone) in state.phones.iter().enumerate() {
            if phone.key_hash.ct_eq(&given).into() {
                found = Some(index);
            }
        }
        let phone = &mut state.phones[found?];
        self.seen(phone);
        Some(Known {
            id: phone.id.clone(),
            name: phone.name.clone(),
            removed: phone.removed.clone(),
        })
    }

    fn seen(&self, phone: &mut Phone) {
        let now = now_ms();
        phone.last_seen_at = now;
        if now - phone.saved_seen_at >= SAVE_SEEN_MS {
            phone.saved_seen_at = now;
            let id = phone.id.clone();
            // If this fails, the next date is saved a minute later.
            let _ = self.store.write(move |conn| {
                let change = "UPDATE phones SET last_seen_at = ?2 WHERE id = ?1";
                conn.execute(change, params![id, now])?;
                Ok(())
            });
        }
    }

    /// Removes a phone, and ends its requests and its WebSockets. False when there is no such phone.
    pub async fn remove(self: &Arc<Self>, id: &str) -> Result<bool> {
        let (phones, id) = (Arc::clone(self), id.to_owned());
        // From disk first: a phone that seems removed must not come back after a restart.
        let removed = self.store.write(move |conn| {
            conn.execute("DELETE FROM phones WHERE id = ?1", [&id])?;
            let mut state = phones.lock();
            let Some(index) = state.phones.iter().position(|phone| phone.id == id) else {
                return Ok(false);
            };
            for socket in std::mem::take(&mut state.phones.remove(index).sockets) {
                // The socket may have just ended.
                let _ = socket.close.send(Closing::Removed);
            }
            phones.say_wanted(&state);
            Ok(true)
        })?;
        removed.await?
    }

    /// Registers a WebSocket of a phone, to this server or through it to another one. None when the
    /// phone was removed meanwhile.
    ///
    /// A phone that wakes up can have old connections that nobody has closed yet. So one too many
    /// closes the oldest, instead of keeping the phone out.
    pub fn connect(self: &Arc<Self>, id: &str, to: Option<&str>) -> Option<Connection> {
        let mut state = self.lock();
        let number = state.next_socket;
        state.next_socket += 1;
        let phone = state.phone(id)?;
        let same = |socket: &OpenSocket| socket.to.as_deref() == to;
        if phone.sockets.iter().filter(|socket| same(socket)).count() >= MAX_SOCKETS
            && let Some(oldest) = phone.sockets.iter().position(same)
        {
            let _ = phone.sockets.remove(oldest).close.send(Closing::Replaced);
        }
        let (close, closing) = oneshot::channel();
        phone.sockets.push(OpenSocket {
            number,
            to: to.map(str::to_owned),
            watching: false,
            close,
        });
        let presence = Presence {
            phones: Arc::clone(self),
            phone: id.to_owned(),
            number,
        };
        Some(Connection { presence, closing })
    }

    // ---- Notifications ----

    fn say_wanted(&self, state: &State) {
        let wanted = state.phones.iter().any(|phone| phone.push.is_some());
        self.wanted
            .send_if_modified(|now| std::mem::replace(now, wanted) != wanted);
    }

    /// Whether any phone wants notifications.
    pub fn wanted(&self) -> watch::Receiver<bool> {
        self.wanted.subscribe()
    }

    pub fn has_push(&self, id: &str) -> bool {
        self.lock().phone(id).is_some_and(|p| p.push.is_some())
    }

    /// Where the notifications of a phone go from now on.
    pub async fn set_push(self: &Arc<Self>, id: &str, push: Option<Target>) -> Result<()> {
        let (phones, id) = (Arc::clone(self), id.to_owned());
        let saved = self.store.write(move |conn| {
            let text = push.as_ref().map(serde_json::to_string).transpose()?;
            let change = "UPDATE phones SET push = ?2 WHERE id = ?1";
            conn.execute(change, params![id, text])?;
            let mut state = phones.lock();
            if let Some(phone) = state.phone(&id) {
                phone.push = push;
            }
            phones.say_wanted(&state);
            Ok(())
        })?;
        saved.await?
    }

    /// The push service said that this address is over.
    pub async fn forget_push(self: &Arc<Self>, id: &str, old: &Target) -> Result<()> {
        let is_same = self.push_of(id).is_some_and(|now| now == *old);
        if is_same {
            self.set_push(id, None).await
        } else {
            Ok(())
        }
    }

    /// None while someone looks at the app there, and when it wants none.
    pub fn push_of(&self, id: &str) -> Option<Target> {
        let mut state = self.current();
        let phone = state.phone(id)?;
        let watched = phone.sockets.iter().any(|socket| socket.watching);
        phone.push.clone().filter(|_| !watched)
    }

    pub fn ids(&self) -> Vec<String> {
        let state = self.current();
        state.phones.iter().map(|phone| phone.id.clone()).collect()
    }
}

/// An open WebSocket of a phone.
pub struct Connection {
    pub presence: Presence,
    /// Says when the server must close this connection, and why.
    pub closing: oneshot::Receiver<Closing>,
}

/// Shows the phone as connected until it is dropped.
pub struct Presence {
    phones: Arc<Phones>,
    phone: String,
    number: u64,
}

impl Presence {
    /// Whether someone looks at the app. It ends with this connection.
    pub fn watch(&self, on: bool) {
        let mut state = self.phones.lock();
        let phone = state.phone(&self.phone);
        let sockets = phone.into_iter().flat_map(|phone| &mut phone.sockets);
        for socket in sockets.filter(|socket| socket.number == self.number) {
            socket.watching = on;
        }
    }

    /// Notes that the phone is still here.
    pub fn seen(&self) {
        if let Some(phone) = self.phones.lock().phone(&self.phone) {
            self.phones.seen(phone);
        }
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        if let Some(phone) = self.phones.lock().phone(&self.phone) {
            phone.sockets.retain(|socket| socket.number != self.number);
            self.phones.seen(phone);
        }
    }
}

/// A name for a phone, or why it cannot be used.
pub fn clean_name(name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    // These can make a name look like something else in the list on the computer.
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    if name.is_empty() {
        Err("give this phone a name")
    } else if name.chars().count() > 40 {
        Err("a name has at most 40 characters")
    } else if name.contains(hidden) {
        Err("this name has characters that cannot be shown")
    } else {
        Ok(name.to_owned())
    }
}

fn hash(key: &[u8]) -> Hash {
    Sha256::digest(key).into()
}

fn random_code() -> Result<[u8; CODE_LENGTH]> {
    let mut code = [0; CODE_LENGTH];
    for letter in &mut code {
        // Skips the values that would make the first letters more likely.
        *letter = loop {
            let mut byte = [0];
            getrandom::fill(&mut byte).map_err(|error| anyhow!("no random numbers: {error}"))?;
            if byte[0] < 248 {
                break CODE_LETTERS[usize::from(byte[0]) % CODE_LETTERS.len()];
            }
        };
    }
    Ok(code)
}
