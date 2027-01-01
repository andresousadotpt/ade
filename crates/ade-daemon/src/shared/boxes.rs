//! The variables of all servers, as far as they are shared settings. `docs/server-variables.md` is
//! the contract. Nothing here can open a box.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::Result;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::change::Entry;
use super::log::Log;
use super::{GONE, SPLIT, Shared, State, bad, sign_next, too_many};
use crate::http::Failure;
use crate::store::now_ms;

pub(super) const VARIABLE: &str = "variable/";
pub(super) const KEY: &str = "key/";
/// How many one request can have.
const MAX_BOXES: usize = 1_000;
/// A value of 32 KiB, its label, and what sealing adds. A change has room for that in Base64.
const MAX_BOX: usize = 47 * 1024;
/// Every sealed text of `age` begins with this.
const BEGINS: &[u8] = b"age-encryption.org/v1\n";

/// A variable for one server. Without a text, that server loses it.
#[derive(Deserialize, Serialize)]
pub struct SealedBox {
    pub id: String,
    pub machine: String,
    pub sealed: Option<String>,
    /// What its label should be, sealed like it, when another server made the box. That one could
    /// have put anything into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// How old the value is, when it isn't a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
}

/// Which change it was. Its number says that for sure, and the rest is for when the change is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub machine: String,
    pub number: u64,
    pub print: String,
    pub at: i64,
}

/// A box, and the one with its label when it has to be compared.
pub struct Sealed {
    pub text: Vec<u8>,
    pub label: Option<Vec<u8>>,
}

/// A variable of this server, for its own box.
pub struct OwnBox {
    pub sealed: Vec<u8>,
    pub value_at: i64,
}

/// A change for a variable of this server.
pub struct News {
    pub id: String,
    /// Nothing takes it away. `Err` is for a text that is no box.
    pub sealed: Option<Result<Sealed, ()>>,
    /// Since when there is this value. 0: nobody knows.
    pub value_at: i64,
    pub told: Told,
}

/// What the group says about the variables of this server.
pub struct Mine {
    pub group: String,
    /// The group and this machine. It gets another key when it comes back to a group.
    pub place: String,
    /// There is nobody else, so nobody needs a copy.
    pub alone: bool,
    /// What the others seal for.
    pub recipient: Option<String>,
    pub news: Vec<News>,
}

fn told(entry: &Entry) -> Told {
    Told {
        machine: entry.change.machine.clone(),
        number: entry.change.number,
        print: entry.print.clone(),
        // When the change is gone one day, its time decides. It must not be one that never comes.
        at: entry.change.at.min(now_ms()),
    }
}

/// What a change says about a variable of one machine.
#[derive(Serialize, Deserialize)]
pub(super) struct Content {
    sealed: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
}

/// Nothing for `null`, and for what is no box.
pub(super) fn content_of(entry: &Entry) -> Option<Content> {
    serde_json::from_str(entry.change.content.get()).ok()
}

pub(super) fn is_gone(entry: &Entry) -> bool {
    entry.change.content.get() == "null"
}

/// The variable and its server. Nothing for what is no variable, because nobody can take that away.
pub(super) fn parts(item: &str) -> Option<(&str, &str)> {
    id_and_machine(item.strip_prefix(VARIABLE)?)
}

pub(super) fn id_and_machine(both: &str) -> Option<(&str, &str)> {
    let (id, machine) = both.split_once('/')?;
    is_id(id).then_some((id, machine))
}

pub fn is_id(id: &str) -> bool {
    let is_hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    id.len() == 16 && id.bytes().all(is_hex)
}

pub(super) fn read_box(text: &str) -> Option<Vec<u8>> {
    let sealed = STANDARD.decode(text).ok()?;
    (sealed.len() <= MAX_BOX && sealed.starts_with(BEGINS)).then_some(sealed)
}

pub fn write_box(sealed: &[u8]) -> String {
    STANDARD.encode(sealed)
}

fn content(one: Option<Content>) -> Value {
    json!(one)
}

/// The key that this machine said itself. What others say about it is worth nothing.
fn recipient(log: &Log, machine: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Key {
        recipient: String,
    }
    let said = log.said_by(&format!("{KEY}{machine}"), machine)?;
    let key: Key = serde_json::from_str(said.change.content.get()).ok()?;
    crate::variables::is_recipient(&key.recipient).then_some(key.recipient)
}

impl State {
    pub(super) fn recipient(&self, machine: &str) -> Option<String> {
        recipient(&self.log, machine)
    }

    /// Signs all of these, or none.
    pub(super) fn sign_all(&self, items: Vec<(String, Value)>) -> Result<Vec<Arc<Entry>>, Failure> {
        if self.is_split() {
            return Err(bad(SPLIT));
        }
        let mut log = self.log.clone();
        let mut entries = Vec::with_capacity(items.len());
        for (item, content) in items {
            let entry = sign_next(&self.me, &log, &item, &content);
            let entry = entry.map_err(|error| bad(error.to_string()))?;
            log.keep_own(&entry).map_err(|refused| too_many(&refused))?;
            entries.push(entry);
        }
        Ok(entries)
    }
}

impl Shared {
    /// What is new for this server. `taken` is what it took last, by the variable.
    ///
    /// Only what it signed itself counts, and what a machine signed whose app may use this server.
    /// An older change does not come back when the one who signed the newer one may not any more.
    pub async fn my_variables(&self, taken: &BTreeMap<String, Told>) -> Result<Mine> {
        let state = self.state().await?;
        let me = &state.me.id;
        let may = |machine: &str| machine == me || state.may_control(machine);
        let news = state.log.names(VARIABLE).filter_map(|name| {
            let (id, machine) = parts(name)?;
            if machine != me {
                return None;
            }
            let won = state.log.item_from(name, may)?.won;
            let last = taken.get(id);
            if last.is_some_and(|last| !state.log.replaces(&won, last)) {
                return None;
            }
            let told = told(&won);
            let content = content_of(&won);
            let since = content.as_ref().and_then(|content| content.since);
            let sealed = (!is_gone(&won)).then(|| {
                let content = content.ok_or(())?;
                let label = content.label.as_deref().map(read_box);
                Ok(Sealed {
                    text: read_box(&content.sealed).ok_or(())?,
                    label: label.map(|label| label.ok_or(())).transpose()?,
                })
            });
            Some(News {
                id: id.to_owned(),
                sealed,
                value_at: since.map_or(told.at, |since| since.min(told.at)),
                told,
            })
        });
        let mut news: Vec<_> = news.collect();
        news.sort_by_key(|one| one.told.at);
        Ok(Mine {
            group: state.log.group.clone(),
            place: format!("{} {me}", state.log.group),
            alone: state.others().next().is_none(),
            recipient: recipient(&state.log, me),
            news,
        })
    }

    /// Says what this server has: the boxes of its own variables, and its key. The answer has the
    /// changes of the boxes. None when it is in another group by now.
    pub async fn say_variables(
        &self,
        group: &str,
        recipient: Option<&str>,
        boxes: &[(String, Option<OwnBox>)],
    ) -> Result<Option<Vec<Told>>, Failure> {
        let mut state = self.state().await?;
        if state.log.group != group {
            return Ok(None);
        }
        let me = state.me.id.clone();
        let key = recipient.map(|recipient| {
            let content = json!({ "recipient": recipient });
            (format!("{KEY}{me}"), content)
        });
        let own = boxes.iter().map(|(id, sealed)| {
            let sealed = sealed.as_ref().map(|own| Content {
                sealed: write_box(&own.sealed),
                label: None,
                since: Some(own.value_at),
            });
            (format!("{VARIABLE}{id}/{me}"), content(sealed))
        });
        let count = usize::from(key.is_some());
        let entries = state.sign_all(key.into_iter().chain(own).collect())?;
        let all = entries.iter().skip(count).map(|entry| told(entry));
        let all = all.collect();
        self.add(&mut state, entries).await?;
        Ok(Some(all))
    }

    /// Passes on what the app sealed. This server can't know what is in it.
    pub async fn give_boxes(&self, boxes: Vec<SealedBox>) -> Result<(), Failure> {
        if !(1..=MAX_BOXES).contains(&boxes.len()) {
            return Err(bad("Send 1 to 1,000 variables at a time"));
        }
        let mut state = self.state().await?;
        let mut items = Vec::with_capacity(boxes.len());
        for one in boxes {
            let (id, machine) = (one.id, one.machine);
            let is_there = match one.sealed {
                Some(_) => state.is_member(&machine),
                None => state.log.knows(&machine),
            };
            if !is_there {
                return Err(bad(GONE));
            }
            let mut texts = one.sealed.iter().chain(&one.label);
            if !is_id(&id) || texts.any(|text| read_box(text).is_none()) {
                return Err(bad("This is no sealed variable"));
            }
            let (label, since) = (one.label, one.since);
            let sealed = one.sealed.map(|sealed| Content {
                sealed,
                label,
                since,
            });
            items.push((format!("{VARIABLE}{id}/{machine}"), content(sealed)));
        }
        let entries = state.sign_all(items)?;
        self.add(&mut state, entries).await?;
        Ok(())
    }

    /// The keys of these machines, for sealing.
    pub async fn recipients(&self, machines: &[&str]) -> Result<Vec<String>, Failure> {
        let state = self.state().await?;
        let keys = machines.iter().map(|machine| {
            if !state.is_member(machine) {
                return Err(bad(GONE));
            }
            let old = "One of these servers has no key for variables yet. Update ADE there";
            state.recipient(machine).ok_or_else(|| bad(old))
        });
        keys.collect()
    }
}
