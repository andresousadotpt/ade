//! Settings that every machine of a group can change. `docs/shared-settings.md` is the contract.
//!
//! Each server keeps all changes, and the state follows from them. `log` has the rules, `change`
//! the signatures, `link` talks to other machines, `door` answers them, and this keeps it all in
//! order: one change at a time, and each one on disk before anyone hears of it.

pub mod app;
pub mod boxes;
pub mod change;
pub mod door;
mod known;
pub mod link;
mod log;
pub mod over_ssh;
mod pass;
pub mod right;
mod used;
pub use used::Target;
pub mod saves;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use axum::http::StatusCode;
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use ed25519_dalek::SigningKey;
use hmac::Mac;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use serde_json::{Value, json};
use tokio::sync::{MappedMutexGuard, Mutex, MutexGuard, Notify, watch};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use zeroize::Zeroizing;

use self::boxes::{KEY, VARIABLE};
use self::change::{Change, Entry, MAX_MACHINES, Signed, id_of};
use self::door::Challenges;
use self::link::{Copied, Join, Me, Problem, ROOM, Reply, Sync, parse_address, proof_of};
use self::log::{ACCESS, Batch, Log, MACHINE, Numbers, Offer, Refused, machine_item, removal};
pub use self::pass::Passes;
use self::right::Right;
use self::saves::{KIT, SAVED};
use self::used::LinkEnds;
use crate::http::Failure;
use crate::phones::clean_name;
use crate::secret::Secret;
use crate::store::{Store, now_ms};
use crate::{hex, log as note, rules, unhex};

const KEY_FILE: &str = "machine.key";
/// How often machines look for news without a reason.
const PAUSE: Duration = Duration::from_secs(30);
/// How long to wait after a machine that did not take what it should. It doubles each time.
const STUCK: Duration = Duration::from_secs(60);
const MOST_STUCK: Duration = Duration::from_secs(10 * 60);
/// Several machines can invite at the same time, so this leaves room.
const MAX_INVITED: usize = MAX_MACHINES - 16;
const INVITATION_TIME: Duration = Duration::from_secs(10 * 60);
const INVITATION: &str = "ade-invitation-1.";
/// How old the time may be at which a machine was last seen, in the database.
const SEEN_PAUSE: i64 = 5 * 60 * 1000;
pub const SETTING: &str = "setting/";

pub struct Shared {
    store: Arc<Store>,
    key_file: PathBuf,
    /// The port for other machines. Without it, this one can only ask.
    door: Option<u16>,
    /// It only controls other computers.
    client: bool,
    /// Read when something needs it. Everything that changes it waits here for its turn.
    state: Mutex<Option<State>>,
    changes: watch::Sender<u64>,
    /// There is something new for the others.
    wake: Notify,
    /// There is a no that is not on the disk yet.
    unsaved: Notify,
    challenges: Challenges,
    /// The apps of other machines that are let in.
    pub passes: Passes,
    /// The links of other machines that are in use.
    links: LinkEnds,
    tasks: TaskTracker,
    stop: CancellationToken,
}

struct State {
    me: Me,
    log: Log,
    peers: BTreeMap<String, Peer>,
    invitation: Option<Invitation>,
    /// The name of the machine that removed this one from its last group.
    removed_by: Option<String>,
    /// Something could not be saved, so the database has to say what counts.
    lost: bool,
}

/// What this machine knows and decides about another one. The others don't get it.
#[derive(Default)]
struct Peer {
    /// The most that the user of this machine allowed.
    allowed: Right,
    /// Its app may use this server.
    control: bool,
    /// A no that is not on the disk yet. Until then, a restart would bring the yes back.
    unsaved: bool,
    /// How the user's `ssh` reaches it, when this machine installed it.
    host: Option<String>,
    /// Where this computer reaches it, when that is not what it says itself.
    addresses: Option<Vec<String>>,
    last_seen: Option<i64>,
    /// The time that is in the database.
    saved_seen: Option<i64>,
    /// The last changes that it has, as it said.
    last: Option<Numbers>,
    problem: Option<&'static str>,
    /// After a problem that does not go away by itself.
    not_before: Option<Instant>,
    wait: Duration,
    /// Someone copies with it now, and there is something new since.
    busy: bool,
    again: bool,
}

struct Invitation {
    secret: Zeroizing<String>,
    until: Instant,
}

/// What a phone gets to know about a machine.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Named {
    pub id: String,
    pub name: String,
    last_seen: Option<i64>,
    pub client: bool,
}

/// The line of text that a user carries to another machine.
#[derive(Serialize, Deserialize)]
struct Ticket {
    machine: String,
    addresses: Vec<String>,
    secret: String,
}

/// The other one is not in the group.
pub struct Stranger;

fn bad(problem: impl Into<String>) -> Failure {
    Failure(StatusCode::BAD_REQUEST, problem.into())
}

fn too_many(refused: &Refused) -> Failure {
    note(format_args!("an own change was refused: {refused:?}"));
    bad("There are too many shared changes to make another one")
}

impl State {
    /// The next change of this machine.
    fn sign(&self, item: &str, content: &Value) -> Result<Arc<Entry>> {
        sign_next(&self.me, &self.log, item, content)
    }

    fn is_member(&self, machine: &str) -> bool {
        self.log.is_member(machine)
    }

    /// The name, and where this computer reaches it.
    fn card(&self, machine: &str) -> (String, Vec<String>) {
        let (name, addresses) = link::card(&self.log, machine);
        let here = self
            .peers
            .get(machine)
            .and_then(|peer| peer.addresses.clone());
        (name, here.unwrap_or(addresses))
    }

    /// None while this machine is in its group. Otherwise the name of who removed it.
    fn is_out(&self) -> Option<String> {
        let me = &self.me.id;
        let by = self.log.removed_by(me).unwrap_or_default();
        (!self.is_member(me)).then(|| self.card(by).0)
    }

    /// Machines have a list of their own. Access of one that is gone means nothing any more.
    fn is_shown(&self, item: &str) -> bool {
        let Some(both) = item.strip_prefix(ACCESS) else {
            return ![MACHINE, KEY, VARIABLE, KIT, SAVED]
                .iter()
                .any(|kind| item.starts_with(kind));
        };
        both.split_once('/')
            .is_some_and(|(target, from)| self.is_member(target) && self.is_member(from))
    }

    /// The other machines of the group.
    fn others(&self) -> impl Iterator<Item = &String> {
        self.log.members().filter(|id| **id != self.me.id)
    }

    /// What the group says that another machine may do here. After a clash, only what all versions
    /// allow.
    fn right(&self, from: &str) -> Right {
        let item = self.log.item(&self.access_of(from));
        let Some(item) = item.filter(|_| self.is_member(from)) else {
            return Right::default();
        };
        let others = item
            .others
            .iter()
            .map(|one| Right::read(&one.change.content));
        others.fold(Right::read(item.content()), |all, one| all.and(&one))
    }

    /// What counts here. The user of this machine has said yes to all of it.
    fn link(&self, from: &str) -> Right {
        match self.peers.get(from) {
            Some(peer) if self.can_come_in(from) => self.right(from).and(&peer.allowed),
            _ => Right::default(),
        }
    }

    fn access_of(&self, from: &str) -> String {
        format!("{ACCESS}{}/{from}", self.me.id)
    }

    /// Those whose last no is not on the disk.
    fn unsaved(&self) -> impl Iterator<Item = (&String, &Peer)> {
        self.peers.iter().filter(|(_, peer)| peer.unsaved)
    }

    /// Until this is saved, it counts more than what the disk says.
    fn keep_noes(&mut self, machines: &[String]) {
        for id in machines {
            self.peers.entry(id.clone()).or_default().unsaved = true;
        }
    }

    fn is_split(&self) -> bool {
        self.log.is_split(&self.me.id)
    }

    /// Access that the group takes away is gone here, too. To get it back, it needs another yes.
    /// That also counts for what was given and taken away in one go. Gives the machines that lost
    /// something here.
    fn take_back(&mut self, new: &[Arc<Entry>]) -> Vec<String> {
        let mut lowest: BTreeMap<String, (Right, bool)> = BTreeMap::new();
        for from in self.peers.keys() {
            let item = self.access_of(from);
            let said = new.iter().filter(|one| one.change.item == item);
            let said = said.map(|one| Right::read(&one.change.content));
            let right = said.fold(self.right(from), |all, one| all.and(&one));
            lowest.insert(from.clone(), (right, self.can_come_in(from)));
        }
        let mut less = Vec::new();
        for (from, peer) in &mut self.peers {
            let (right, can_come_in) = &lowest[from];
            if !right.covers(&peer.allowed) || (peer.control && !can_come_in) {
                peer.allowed = peer.allowed.and(right);
                peer.control &= *can_come_in;
                less.push(from.clone());
            }
        }
        less
    }

    /// The settings that a machine takes along when it leaves or joins a group. Variables stay in
    /// their own place, and what was sealed for others is worth nothing in another group.
    fn settings(&self) -> Vec<(String, Value)> {
        let items = self.log.items().filter(|(name, item)| {
            ![MACHINE, ACCESS, KEY, VARIABLE, KIT, SAVED]
                .iter()
                .any(|kind| name.starts_with(kind))
                && item.content().get() != "null"
        });
        let parts = items.filter_map(|(name, item)| {
            Some((
                name.clone(),
                serde_json::from_str(item.content().get()).ok()?,
            ))
        });
        parts.collect()
    }
}

fn sign_next(me: &Me, log: &Log, item: &str, content: &impl Serialize) -> Result<Arc<Entry>> {
    let entries = log.entries(&me.id);
    let change = Change {
        group: log.group.clone(),
        machine: me.id.clone(),
        number: entries.len() as u64 + 1,
        previous: entries
            .last()
            .map_or(String::new(), |last| last.print.clone()),
        seen: log.seen_by(&me.id),
        at: now_ms(),
        item: item.to_owned(),
        content: to_raw_value(content)?,
    };
    Ok(Arc::new(Entry::sign(&me.key, change)?))
}

/// A new group with this machine alone in it, and its changes in order. Several machines together
/// can have more settings than one can sign. Those that don't fit are left out.
fn found(me: &Me, about: Value, settings: Vec<(String, Value)>) -> Result<(Log, Vec<Arc<Entry>>)> {
    let first = sign_next(me, &Log::default(), &machine_item(&me.id), &about)?;
    let mut log = Log::of(first.print.clone());
    let mut entries = Vec::new();
    take(&mut log, &mut entries, first)?;
    take_along(me, &mut log, &mut entries, settings)?;
    Ok((log, entries))
}

/// Signs these settings, as far as there is room.
fn take_along(
    me: &Me,
    log: &mut Log,
    entries: &mut Vec<Arc<Entry>>,
    settings: Vec<(String, Value)>,
) -> Result<()> {
    let mut left_out = 0;
    for (item, content) in settings {
        // It was signed once, but with fewer numbers of other machines around it.
        let Ok(next) = sign_next(me, log, &item, &content) else {
            left_out += 1;
            continue;
        };
        match log.keep_own(&next) {
            Ok(()) => entries.push(next),
            Err(Refused::Full) => left_out += 1,
            Err(refused) => return Err(anyhow!("an own change was refused: {refused:?}")),
        }
    }
    log.settle();
    if left_out > 0 {
        note(format_args!(
            "{left_out} shared settings had no room in the new group"
        ));
    }
    Ok(())
}

/// Takes one that was just signed here.
fn take(log: &mut Log, entries: &mut Vec<Arc<Entry>>, entry: Arc<Entry>) -> Result<()> {
    let taken = log.take_own(&entry);
    taken.map_err(|refused| anyhow!("an own change was refused: {refused:?}"))?;
    entries.push(entry);
    Ok(())
}

/// `client`: it only controls other computers.
fn about(name: &str, addresses: &[String], client: bool) -> Value {
    let mut about = json!({ "name": name, "addresses": addresses });
    if client {
        about["client"] = true.into();
    }
    about
}

/// Checks what a user or another machine says about a machine.
/// One shared setting as it counts now.
pub struct SharedItem {
    pub name: String,
    pub content: Value,
    pub by: String,
    pub at: i64,
}

pub fn check_card(name: &str, addresses: &[String]) -> Result<String, String> {
    let name = clean_name(name).map_err(|problem| problem.replace("phone", "computer"))?;
    if addresses.len() > link::MAX_ADDRESSES {
        return Err(format!(
            "a computer can have at most {} addresses",
            link::MAX_ADDRESSES
        ));
    }
    match addresses.iter().all(|one| parse_address(one).is_some()) {
        true => Ok(name),
        false => Err("an address looks like http://mac-mini:4000".to_owned()),
    }
}

/// The name of this computer, without its network.
fn own_name() -> String {
    let system = rustix::system::uname();
    let name = system.nodename().to_string_lossy().into_owned();
    let name = name.split('.').next().unwrap_or_default();
    clean_name(name).unwrap_or_else(|_| "This computer".to_owned())
}

// ---- The machines and the settings ----

impl Shared {
    pub fn new(
        data: &Path,
        store: Arc<Store>,
        door: Option<u16>,
        client: bool,
        tasks: TaskTracker,
        stop: CancellationToken,
    ) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            store,
            key_file: data.join(KEY_FILE),
            door,
            client,
            state: Mutex::default(),
            changes: watch::Sender::new(0),
            wake: Notify::new(),
            unsaved: Notify::new(),
            challenges: Challenges::new()?,
            passes: Passes::default(),
            links: LinkEnds::new(stop.clone()),
            tasks,
            stop,
        }))
    }

    /// Changes when the app should ask again.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Whether this is another machine of the group.
    pub async fn has(&self, machine: &str) -> Result<bool> {
        let state = self.state().await?;
        Ok(machine != state.me.id && state.is_member(machine))
    }

    /// The names of this machine and of the others. This one comes first.
    pub async fn machines(&self) -> Result<Vec<Named>> {
        let state = self.state().await?;
        let all = std::iter::once(&state.me.id).chain(state.others());
        let all = all.map(|id| Named {
            id: id.clone(),
            name: state.card(id).0,
            last_seen: state.peers.get(id).and_then(|peer| peer.last_seen),
            client: link::is_client(&state.log, id),
        });
        Ok(all.collect())
    }

    /// The id of this machine.
    pub async fn id(&self) -> Result<String> {
        Ok(self.me().await?.id)
    }

    /// The shared settings whose name begins so. Any machine of the group can have written them.
    pub async fn items_of(&self, begins: &str) -> Result<Vec<SharedItem>> {
        let state = self.state().await?;
        let all = state
            .log
            .items()
            .filter(|(name, _)| name.starts_with(begins));
        let all = all.filter_map(|(name, item)| {
            let content: Value = serde_json::from_str(item.content().get()).ok()?;
            (!content.is_null()).then(|| SharedItem {
                name: name.clone(),
                content,
                by: item.won.change.machine.clone(),
                at: item.won.change.at,
            })
        });
        Ok(all.collect())
    }

    /// Changes a setting that another part of ADE has checked.
    pub async fn put(&self, item: &str, content: Value) -> Result<(), Failure> {
        let mut state = self.state().await?;
        self.change(&mut state, item, &content).await
    }

    /// Makes the app ask again.
    pub fn changed(&self) {
        self.changes.send_modify(|count| *count += 1);
    }

    async fn state(&self) -> Result<MappedMutexGuard<'_, State>> {
        let mut state = self.state.lock().await;
        if state.as_ref().is_none_or(|state| state.lost) {
            let mut read = self.load().await?;
            // The database does not know of a no that is still to be saved.
            for (id, old) in state.iter().flat_map(State::unsaved) {
                if let Some(peer) = read.peers.get_mut(id) {
                    peer.unsaved = true;
                    peer.control &= old.control;
                    peer.allowed = peer.allowed.and(&old.allowed);
                }
            }
            *state = Some(read);
        }
        Ok(MutexGuard::map(state, |state| {
            state.as_mut().expect("it was just read")
        }))
    }

    async fn me(&self) -> Result<Me> {
        Ok(self.state().await?.me.clone())
    }

    /// Takes changes that were checked, and saves those that are new. They are on disk before anyone
    /// hears of them. Otherwise a number could be used a second time after a crash.
    async fn add(&self, state: &mut State, entries: Vec<Arc<Entry>>) -> Result<Batch> {
        let before = state.log.clone();
        let batch = state.log.take_all(entries);
        if batch.new.is_empty() {
            return Ok(batch);
        }
        if let Some(name) = state.is_out() {
            // With the settings as they were. A removal can say that none of its own count.
            state.log = before;
            self.start_again(state, Some(name)).await?;
            return Ok(batch);
        }
        // Together with the changes, or a crash in between would leave access that was taken away.
        let less = state.take_back(&batch.new);
        // Before the disk, so that a full one cannot keep someone in. That is also true for what is
        // read from it after an error.
        state.keep_noes(&less);
        self.unsaved.notify_one();
        self.passes.end(|machine| !state.can_come_in(machine));
        self.links.review(|from| state.link(from));
        let peers: Vec<_> = less
            .iter()
            .map(|id| Row::of(id, &state.peers[id]))
            .collect();
        let (new, dropped) = (batch.new.clone(), batch.dropped.clone());
        state.lost = true;
        self.write(move |conn| {
            let tx = conn.unchecked_transaction()?;
            insert(&tx, &new)?;
            for old in dropped {
                tx.prepare_cached("DELETE FROM shared_changes WHERE print = ?1")?
                    .execute([&old.print])?;
            }
            for peer in peers {
                peer.save(&tx)?;
            }
            Ok(tx.commit()?)
        })
        .await?;
        state.lost = false;
        for id in &less {
            state.peers.entry(id.clone()).or_default().unsaved = false;
        }
        self.changed();
        self.wake.notify_one();
        Ok(batch)
    }

    /// This machine is alone again, with a new key and the settings that it had.
    async fn start_again(&self, state: &mut State, removed_by: Option<String>) -> Result<()> {
        let (name, addresses) = link::card(&state.log, &state.me.id);
        let settings = state.settings();
        if removed_by.is_some() {
            // When that can't be saved, this computer is still in the group, but the others know better.
            for peer in state.peers.values_mut() {
                (peer.control, peer.unsaved) = (false, true);
            }
            self.unsaved.notify_one();
        }
        self.passes.end(|_| true);
        self.links.review(|_| Right::default());
        state.lost = true;
        *state = self
            .begin(about(&name, &addresses, self.client), settings, removed_by)
            .await?;
        self.changed();
        Ok(())
    }

    /// Changes one setting. The problems are for the user.
    /// Says when the version is from that counts now, so that the app knows an older one.
    pub async fn set(&self, item: &str, content: Value) -> Result<Option<i64>, Failure> {
        let mut state = self.state().await?;
        if let Some(machine) = item.strip_prefix(MACHINE) {
            self.set_card(&mut state, machine, content).await?;
            return Ok(None);
        }
        let (content, yes) = state.check_item(item, content).map_err(bad)?;
        self.change(&mut state, item, &content).await?;
        if let Some((from, right)) = yes {
            let peer = state.peers.entry(from.clone()).or_default();
            peer.allowed = right;
            self.save_peer(&from, peer).await?;
            self.changed();
        }
        Ok(state.log.item(item).map(|now| now.won.change.at))
    }

    /// Any machine can give another one a name. Where it is, only the machine itself says to all.
    /// Another address for it counts on this computer alone.
    async fn set_card(&self, state: &mut State, id: &str, content: Value) -> Result<(), Failure> {
        #[derive(Deserialize)]
        struct Card {
            name: String,
            addresses: Vec<String>,
        }
        let card = serde_json::from_value(content);
        let card: Card = card.map_err(|_| bad("Give a name and the addresses"))?;
        let name = check_card(&card.name, &card.addresses).map_err(bad)?;
        if !state.is_member(id) {
            return Err(bad(GONE));
        }
        let (_, shared) = link::card(&state.log, id);
        if id == state.me.id {
            let content = about(&name, &card.addresses, self.client);
            return self.change(state, &machine_item(id), &content).await;
        }
        let content = about(&name, &shared, link::is_client(&state.log, id));
        self.change(state, &machine_item(id), &content).await?;
        let here = (card.addresses != shared).then_some(card.addresses);
        let peer = state.peers.entry(id.to_owned()).or_default();
        if peer.addresses != here {
            peer.addresses = here;
            peer.not_before = None;
            self.save_peer(id, peer).await?;
            self.changed();
            self.wake.notify_one();
        }
        Ok(())
    }

    /// Tells the others whether this computer runs agents, when they think something else.
    async fn say_role(&self) -> Result<()> {
        let mut state = self.state().await?;
        let id = state.me.id.clone();
        if link::is_client(&state.log, &id) == self.client {
            return Ok(());
        }
        let (name, addresses) = link::card(&state.log, &id);
        let card = about(&name, &addresses, self.client);
        let said = self.change(&mut state, &machine_item(&id), &card).await;
        said.map_err(|Failure(_, problem)| anyhow!(problem))
    }

    async fn change(&self, state: &mut State, item: &str, content: &Value) -> Result<(), Failure> {
        let same = state.log.item(item).is_some_and(|old| {
            // A clash is settled by saying the same again.
            let old_content: Option<Value> = serde_json::from_str(old.content().get()).ok();
            old_content.as_ref() == Some(content) && old.others.is_empty()
        });
        if same {
            Ok(())
        } else {
            self.sign_and_add(state, item, content).await
        }
    }

    async fn sign_and_add(
        &self,
        state: &mut State,
        item: &str,
        content: &Value,
    ) -> Result<(), Failure> {
        if state.is_split() {
            return Err(bad(SPLIT));
        }
        let entry = state
            .sign(item, content)
            .map_err(|error| bad(error.to_string()))?;
        if let Err(refused) = state.log.clone().take_own(&entry) {
            return Err(too_many(&refused));
        }
        self.add(state, vec![entry]).await?;
        Ok(())
    }

    /// Takes a machine out of the group, for good.
    pub async fn remove(&self, machine: &str) -> Result<(), Failure> {
        let mut state = self.state().await?;
        if machine == state.me.id {
            drop(state);
            return self.leave().await;
        }
        if !state.is_member(machine) {
            // Somebody else removed it, whom this computer doesn't believe. Now it is out of the
            // backups, too.
            if !state.for_backup().iter().any(|one| *one == machine) {
                return Err(bad(GONE));
            }
            let item = machine_item(machine);
            return self.sign_and_add(&mut state, &item, &removal()).await;
        }
        self.take_out(&mut state, machine).await
    }

    /// Removes another machine, and nobody else with it.
    async fn take_out(&self, state: &mut State, machine: &str) -> Result<(), Failure> {
        if state.is_split() {
            return Err(bad(SPLIT));
        }
        let (mut log, mut entries) = (state.log.clone(), Vec::new());
        // What only this one added would be in danger with it: it can still sign another history,
        // in which it never added them.
        let others = state
            .log
            .only_added_by(machine, &state.me.id)
            .into_iter()
            .map(|other| {
                let (name, addresses) = link::card(&state.log, &other);
                let client = link::is_client(&state.log, &other);
                let mut add = about(&name, &addresses, client);
                add["again"] = true.into();
                (machine_item(&other), add)
            });
        for (item, content) in others.chain([(machine_item(machine), removal())]) {
            let next = sign_next(&state.me, &log, &item, &content)
                .map_err(|error| bad(error.to_string()))?;
            log.take_own(&next).map_err(|refused| too_many(&refused))?;
            entries.push(next);
        }
        // Someone who came in through a history that doesn't count would leave with it. It can't
        // add itself, but another machine can.
        if state
            .log
            .members()
            .any(|one| one != machine && !log.is_member(one))
        {
            return Err(bad(CAME_WITH_IT));
        }
        self.add(state, entries).await?;
        Ok(())
    }

    /// Leaves the group, and tells the others if they answer.
    pub async fn leave(&self) -> Result<(), Failure> {
        let mut state = self.state().await?;
        let others = state.others().map(|id| (id.clone(), state.card(id).1));
        let others: Vec<_> = others.collect();
        if others.is_empty() && state.is_member(&state.me.id) {
            return Ok(());
        }
        let (me, mut log) = (state.me.clone(), state.log.clone());
        // It doesn't fit after a split history or too many changes. Then the others have to remove
        // this machine.
        let entry = state.sign(&machine_item(&me.id), &removal());
        let can_tell = entry.is_ok_and(|entry| log.take_own(&entry).is_ok());
        // First on the disk. Otherwise the old key could come back after others heard this.
        self.start_again(&mut state, None).await?;
        for (other, addresses) in others.into_iter().filter(|_| can_tell) {
            let (me, mut log, stop) = (me.clone(), log.clone(), self.stop.clone());
            self.tasks.spawn(async move {
                tokio::select! {
                    _ = link::copy(&me, &mut log, &other, &addresses) => {}
                    () = stop.cancelled() => {}
                }
            });
        }
        Ok(())
    }

    /// What the app shows, as JSON.
    /// `at_home`: for the app on this computer, which also hears how `ssh` reaches the others.
    /// `projects` are the names by the ids, as they are here.
    pub async fn describe(
        &self,
        at_home: bool,
        projects: &BTreeMap<String, String>,
    ) -> Result<String> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Described<'a> {
            me: &'a str,
            machines: Vec<Value>,
            items: Vec<Shown<'a>>,
            variables: Vec<Value>,
            removed: Vec<Value>,
            waiting: Vec<Value>,
            removed_by: Option<&'a str>,
            door: Option<u16>,
        }
        #[derive(Serialize)]
        struct Shown<'a> {
            item: &'a str,
            #[serde(flatten)]
            version: Version<'a>,
            others: Vec<Version<'a>>,
        }
        #[derive(Serialize)]
        struct Version<'a> {
            content: &'a RawValue,
            by: &'a str,
            at: i64,
        }
        impl<'a> Version<'a> {
            fn of(entry: &'a Entry) -> Self {
                Self {
                    content: &entry.change.content,
                    by: &entry.change.machine,
                    at: entry.change.at,
                }
            }
        }
        let state = self.state().await?;
        let came_through = state.came_through();
        let machine = |id: &String| {
            let through = came_through.iter().filter(|(_, all)| all.contains(id));
            let through: Vec<_> = through.map(|(by, _)| by).collect();
            let (name, addresses) = state.card(id);
            let peer = state.peers.get(id);
            let own = *id == state.me.id;
            let split = state.log.is_split(id).then_some(match own {
                true => SPLIT,
                false => "Its data folder is a copy, or an old one came back. It has to leave the group, and join again",
            });
            json!({
                "id": id,
                "name": name,
                "addresses": addresses,
                "client": link::is_client(&state.log, id),
                "lastSeen": peer.and_then(|peer| peer.last_seen),
                "lastChange": state.log.entries(id).last().map(|entry| entry.change.at),
                "control": peer.is_some_and(|peer| peer.control),
                "host": peer.filter(|_| at_home).and_then(|peer| peer.host.as_deref()),
                "recipient": state.recipient(id),
                "missing": peer
                    .and_then(|peer| peer.last.as_ref())
                    .map(|last| state.log.count_missing(last)),
                "behind": peer
                    .and_then(|peer| peer.last.as_ref())
                    .map(|last| behind(&state.log, last, id)),
                "through": through,
                "problem": split.or(peer.and_then(|peer| peer.problem)),
            })
        };
        let machines: Vec<_> = std::iter::once(&state.me.id)
            .chain(state.others())
            .map(machine)
            .collect();
        let items = state.log.items().filter(|(name, _)| state.is_shown(name));
        let items: Vec<_> = items.collect();
        let items = items.iter().map(|(name, item)| Shown {
            item: name,
            version: Version::of(&item.won),
            others: item.others.iter().map(|one| Version::of(one)).collect(),
        });
        let items = items.collect();
        let waiting: Vec<_> = state
            .others()
            .filter_map(|from| {
                let right = state.right(from);
                let now = state.link(from);
                let item = state.log.item(&state.access_of(from))?;
                let by = &item.won.change.machine;
                let waits = state.can_come_in(from) && !now.covers(&right);
                waits.then(|| {
                    let (right, now) = (right.named(projects), now.named(projects));
                    let Right { level, .. } = right;
                    let projects = json!(right)["projects"].take();
                    json!({ "from": from, "level": level, "projects": projects, "now": now, "by": by })
                })
            })
            .collect();
        let (variables, removed) = state.variables();
        Ok(serde_json::to_string(&Described {
            me: &state.me.id,
            machines,
            items,
            variables,
            removed,
            waiting,
            removed_by: state.removed_by.as_deref(),
            door: self.door,
        })?)
    }
}

/// How many items the app hears of that another machine hasn't got.
const MOST_BEHIND: usize = 100;
/// What opens that machine up comes first. Otherwise another one could push it out with settings that
/// it made up.
fn behind<'a>(log: &'a Log, last: &Numbers, machine: &str) -> Vec<&'a str> {
    let own = format!("{ACCESS}{machine}/");
    let mut missing: Vec<_> = log.missing_items(last).into_iter().collect();
    missing.sort_by_key(|item| !item.starts_with(&own));
    missing.truncate(MOST_BEHIND);
    missing
}

const GONE: &str = "This computer is not in the group any more";
const CAME_WITH_IT: &str = "This computer came into the group through a copy of that one. Remove it \
                            on another computer, or leave the group here";
const SPLIT: &str = "The data folder of this computer is a copy, or an old one came back. Leave the \
                     group, and join again";

impl State {
    /// Checks what the user of this machine wants to change. Gives the content to save, and the
    /// access to this machine that it says yes to.
    fn check_item(
        &self,
        item: &str,
        content: Value,
    ) -> Result<(Value, Option<(String, Right)>), String> {
        let gone = || GONE.to_owned();
        if let Some(both) = item.strip_prefix(ACCESS) {
            let (target, from) = both.split_once('/').ok_or_else(gone)?;
            if target == from || !self.is_member(target) || !self.is_member(from) {
                return Err(gone());
            }
            let right = Right::checked(&content.to_string())?;
            let yes = (target == self.me.id).then(|| (from.to_owned(), right.clone()));
            return Ok((json!(right), yes));
        }
        match item.strip_prefix(SETTING) {
            Some(name) if !name.is_empty() => {
                rules::check(item, &content)?;
                Ok((content, None))
            }
            _ => Err("ADE does not know this kind of setting".to_owned()),
        }
    }
}

// ---- Joining ----

impl Shared {
    /// One line of text for another machine, and how long it can be used, in milliseconds.
    pub async fn invite(&self) -> Result<(String, i64), Failure> {
        let conflict = |problem: &str| Failure(StatusCode::CONFLICT, problem.to_owned());
        if self.door.is_none() {
            return Err(conflict("This computer has no door for other computers"));
        }
        let mut state = self.state().await?;
        if state.is_split() {
            return Err(conflict(SPLIT));
        }
        let (_, addresses) = state.card(&state.me.id);
        if addresses.is_empty() {
            return Err(conflict(
                "First add the address at which others reach this computer",
            ));
        }
        let secret = crate::random_hex::<32>()?;
        let ticket = Ticket {
            machine: state.me.id.clone(),
            addresses,
            secret: secret.clone(),
        };
        let ticket = Zeroizing::new(serde_json::to_string(&ticket).map_err(anyhow::Error::from)?);
        state.invitation = Some(Invitation {
            secret: Zeroizing::new(secret),
            until: Instant::now() + INVITATION_TIME,
        });
        let until = now_ms() + INVITATION_TIME.as_millis() as i64;
        let text = BASE64_URL_SAFE_NO_PAD.encode(ticket.as_bytes());
        Ok((format!("{INVITATION}{text}"), until))
    }

    /// Adds a machine that has the invitation.
    async fn let_in(
        &self,
        me: &Me,
        from: &str,
        body: &str,
        proof: &[u8; 32],
        request: &Join,
    ) -> Result<Reply, Failure> {
        let wrong = || {
            let message = "This invitation is wrong, too old, or was used. Make a new one";
            Failure(StatusCode::FORBIDDEN, message.to_owned())
        };
        let mut state = self.state().await?;
        let invitation = state.invitation.as_ref().ok_or_else(wrong)?;
        let right = proof_of(&invitation.secret, body)
            .verify_slice(proof)
            .is_ok();
        if !right || Instant::now() > invitation.until || state.me.id != me.id {
            return Err(wrong());
        }
        self.is_for(me, &request.to, &request.challenge)?;
        let name = check_card(&request.name, &request.addresses).map_err(bad)?;
        let card = about(&name, &request.addresses, request.client);
        self.add_machine(&mut state, from, &card).await?;
        state.invitation = None;
        state.seen(from);
        Ok(state.reply(&Offer::default(), &BTreeSet::new(), Batch::default()))
    }

    async fn add_machine(&self, state: &mut State, id: &str, card: &Value) -> Result<(), Failure> {
        if state.log.knows(id) && !state.is_member(id) {
            return Err(bad("This key was removed from the group"));
        }
        if !state.log.knows(id) && state.log.count() >= MAX_INVITED {
            return Err(bad(
                "The group is full. Computers that were removed count, too",
            ));
        }
        self.change(state, &machine_item(id), card).await
    }

    /// Joins the group of an invitation, with the settings of this machine that it doesn't have.
    /// `control`: the app of the other machine may use this server.
    pub async fn join(
        &self,
        invitation: &Secret,
        name: &str,
        control: bool,
    ) -> Result<(), Failure> {
        let unreadable = || bad("This is not an invitation of ADE");
        let ticket = invitation.reveal().trim().strip_prefix(INVITATION);
        let ticket = ticket.filter(|ticket| ticket.len() <= 8 * 1024);
        let ticket = BASE64_URL_SAFE_NO_PAD.decode(ticket.ok_or_else(unreadable)?);
        let ticket = Zeroizing::new(ticket.map_err(|_| unreadable())?);
        let ticket: Ticket = serde_json::from_slice(&ticket).map_err(|_| unreadable())?;
        let secret = Zeroizing::new(ticket.secret);
        let (me, group, addresses) = {
            let state = self.state().await?;
            state.may_join()?;
            let (_, addresses) = state.card(&state.me.id);
            (state.me.clone(), state.log.group.clone(), addresses)
        };
        let name = check_card(name, &addresses).map_err(bad)?;
        if ticket.machine == me.id {
            return Err(bad("This invitation is from this computer"));
        }
        let card = (name, addresses);
        let own = about(&card.0, &card.1, self.client);
        let card = link::Card {
            name: card.0,
            addresses: card.1,
            client: self.client,
        };
        let joined = link::join(&me, &ticket.machine, &ticket.addresses, card, &secret).await;
        let (log, entries) = joined.map_err(|problem| {
            bad(match problem {
                Problem::Refused => {
                    "The other computer refused the invitation. It works once, and for 10 minutes. \
                     Make a new one"
                }
                Problem::Silent => "The other computer does not answer",
                _ => "The other computer did not answer as it should",
            })
        })?;
        let mut state = self.state().await?;
        // Something else can have changed while the other one answered.
        state.may_join()?;
        if state.log.group != group {
            return Err(bad("This computer changed in the meantime. Try again"));
        }
        self.settle_in(&mut state, log, entries, &own, &ticket.machine, control)
            .await
    }

    /// Takes this group, which has this machine in it already. `from` is the one that added it.
    async fn settle_in(
        &self,
        state: &mut State,
        mut log: Log,
        mut entries: Vec<Arc<Entry>>,
        own: &Value,
        from: &str,
        control: bool,
    ) -> Result<(), Failure> {
        let me = state.me.clone();
        // From now on, only this machine says where it is.
        let own = sign_next(&me, &log, &machine_item(&me.id), own)?;
        log.take_own(&own).map_err(|refused| too_many(&refused))?;
        entries.push(own);
        let mut settings = state.settings();
        settings.retain(|(item, _)| log.item(item).is_none());
        take_along(&me, &mut log, &mut entries, settings)?;
        state.lost = true;
        let peers = BTreeMap::new();
        *state = self.replace(me, log, entries, None, peers).await?;
        let peer = state.seen(from);
        peer.control = control;
        self.save_peer(from, peer).await?;
        self.changed();
        self.wake.notify_one();
        Ok(())
    }
}

impl State {
    fn may_join(&self) -> Result<(), Failure> {
        match self.others().next() {
            None => Ok(()),
            Some(_) => Err(bad(
                "This computer shares its settings already. Leave that group first",
            )),
        }
    }

    fn seen(&mut self, machine: &str) -> &mut Peer {
        let peer = self.peers.entry(machine.to_owned()).or_default();
        peer.last_seen = Some(now_ms());
        peer
    }

    fn reply(&self, offer: &Offer, full: &BTreeSet<String>, batch: Batch) -> Reply {
        let (changes, more) = self.log.missing(offer, full, ROOM);
        Reply {
            group: self.log.group.clone(),
            offer: self.log.offer(&batch.known),
            full: batch.full,
            changes,
            more,
            ..Reply::default()
        }
    }
}

// ---- Copying ----

impl Shared {
    /// Copies with every other machine now, after each change, and every 30 seconds.
    pub async fn run(self: Arc<Self>) {
        if let Err(error) = self.say_role().await {
            note(format_args!(
                "cannot tell the others what this computer does: {error:#}"
            ));
        }
        self.tasks.spawn(Arc::clone(&self).save_noes());
        loop {
            match self.to_copy().await {
                Ok(ids) => {
                    for id in ids {
                        let shared = Arc::clone(&self);
                        let stop = self.stop.clone();
                        self.tasks.spawn(async move {
                            tokio::select! {
                                () = shared.copy_with(&id) => {}
                                () = stop.cancelled() => {}
                            }
                        });
                    }
                }
                Err(error) => note(format_args!("cannot read the shared settings: {error:#}")),
            }
            tokio::select! {
                () = self.stop.cancelled() => return,
                () = self.wake.notified() => {}
                () = tokio::time::sleep(PAUSE) => {}
            }
        }
    }

    /// The machines that can be reached and that nobody copies with at the moment. Each one has its
    /// own task, so a slow one never holds up the others.
    async fn to_copy(&self) -> Result<Vec<String>> {
        let mut state = self.state().await?;
        let others: Vec<_> = state.others().cloned().collect();
        let mut free = Vec::new();
        for id in others {
            if state.card(&id).1.is_empty() {
                continue;
            }
            let peer = state.peers.entry(id.clone()).or_default();
            if peer.not_before.is_some_and(|until| until > Instant::now()) {
                continue;
            }
            peer.again = peer.busy;
            if !peer.busy {
                peer.busy = true;
                free.push(id);
            }
        }
        Ok(free)
    }

    async fn copy_with(&self, id: &str) {
        loop {
            let again = async {
                let (me, mut log, addresses) = {
                    let mut state = self.state().await?;
                    state.peers.entry(id.to_owned()).or_default().again = false;
                    (state.me.clone(), state.log.clone(), state.card(id).1)
                };
                let copied = link::copy(&me, &mut log, id, &addresses).await;
                self.copied(&me, &log.group, id, &addresses, copied).await
            };
            match again.await {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    note(format_args!("cannot copy shared settings: {error:#}"));
                    if let Ok(mut state) = self.state().await {
                        state.peers.entry(id.to_owned()).or_default().busy = false;
                    }
                    return;
                }
            }
        }
    }

    /// Keeps what came out of copying. True when there is something new since it began.
    async fn copied(
        &self,
        me: &Me,
        group: &str,
        id: &str,
        asked: &[String],
        copied: Copied,
    ) -> Result<bool> {
        let mut state = self.state().await?;
        // It left that group in the meantime.
        if state.me.id != me.id || state.log.group != group {
            return Ok(false);
        }
        if let Err(Problem::Removed(name)) = &copied.end {
            let name = clean_name(name).unwrap_or_else(|_| state.card(id).0);
            self.start_again(&mut state, Some(name)).await?;
            return Ok(false);
        }
        self.add(&mut state, copied.new).await?;
        if state.me.id != me.id {
            return Ok(false);
        }
        let last = copied.offer.map(|there| there.last());
        let end = copied.end.err();
        let has_moved = state.card(id).1 != asked;
        let peer = state.peers.entry(id.to_owned()).or_default();
        // It would be the same the next time, and each try can wake the other one.
        let is_stuck = matches!(end, Some(Problem::Stuck | Problem::Wrong)) && !has_moved;
        peer.wait = match is_stuck {
            true => (peer.wait * 2).clamp(STUCK, MOST_STUCK),
            false => Duration::ZERO,
        };
        peer.not_before = is_stuck.then(|| Instant::now() + peer.wait);
        let problem = end.map(|problem| problem.words());
        let news = peer.problem != problem || (last.is_some() && peer.last != last);
        peer.problem = problem;
        if last.is_some() {
            peer.last = last;
            peer.last_seen = Some(now_ms());
        }
        self.save_seen(id, peer).await?;
        // News doesn't make it better. It goes there after the wait.
        let again = std::mem::take(&mut peer.again) && !is_stuck;
        peer.busy = again;
        if news {
            self.changed();
        }
        Ok(again)
    }

    /// Whether this machine is in the group. None when it never was.
    async fn is_in(&self, machine: &str) -> Result<Option<bool>> {
        let state = self.state().await?;
        let knows = state.log.knows(machine);
        Ok(knows.then(|| state.is_member(machine)))
    }

    /// Takes the changes of a machine that signed its request, and gives it what it doesn't have.
    async fn give_and_take(
        &self,
        me: &Me,
        from: &str,
        request: &Sync,
        changes: Vec<Arc<Entry>>,
    ) -> Result<Result<Reply, Stranger>> {
        let mut state = self.state().await?;
        if state.me.id != me.id || state.log.group != request.group {
            return Ok(Err(Stranger));
        }
        let mut changes = changes;
        if !state.is_member(from) {
            let by = state.log.accused_by(from, &changes);
            if let Some(by) = by.filter(|by| *by != me.id)
                && let Err(Failure(_, problem)) = self.take_out(&mut state, &by).await
            {
                note(format_args!(
                    "a removed machine has removed the one that removed it. That one stays: {problem}"
                ));
            }
            changes.clear();
        }
        let batch = self.add(&mut state, changes).await?;
        if state.me.id != me.id {
            return Ok(Err(Stranger));
        }
        if !state.is_member(from) {
            // One that nobody removed was added by someone who could not do that any more.
            let by = state.log.removed_by(from).unwrap_or(&state.me.id);
            let name = state.card(by).0;
            return Ok(Ok(Reply {
                removed_by: Some(name),
                ..Reply::default()
            }));
        }
        let last = Some(request.offer.last());
        let reply = state.reply(&request.offer, &request.full, batch);
        let peer = state.seen(from);
        // It is there again.
        if peer.problem == Some(Problem::Silent.words()) {
            self.wake.notify_one();
        }
        let news = peer.last != last;
        peer.last = last;
        self.save_seen(from, peer).await?;
        if news {
            self.changed();
        }
        Ok(Ok(reply))
    }
}

// ---- The disk ----

pub const SCHEMA: &str = "
-- The shared settings: this machine and its group, all changes by the SHA-256 of their text, and what
-- only this machine knows about the others.
CREATE TABLE IF NOT EXISTS shared_group (
    one        INTEGER PRIMARY KEY CHECK (one = 1),
    machine    TEXT NOT NULL,
    id         TEXT NOT NULL,
    removed_by TEXT
);
CREATE TABLE IF NOT EXISTS shared_changes (
    print     TEXT PRIMARY KEY,
    body      TEXT NOT NULL,
    signature TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS shared_machines (
    id        TEXT PRIMARY KEY,
    allowed   TEXT NOT NULL,
    addresses TEXT,
    last_seen INTEGER
);
";

/// What the database has.
struct Saved {
    machine: String,
    group: String,
    removed_by: Option<String>,
    changes: Vec<Arc<Entry>>,
    peers: BTreeMap<String, Peer>,
}

fn read_saved(conn: &Connection) -> Result<Option<Saved>> {
    let group = conn.query_row(
        "SELECT machine, id, removed_by FROM shared_group",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    );
    let Some((machine, group, removed_by)) = group.optional()? else {
        return Ok(None);
    };
    let mut statement = conn.prepare("SELECT body, signature FROM shared_changes")?;
    let changes = statement.query_map([], |row| {
        Ok(Signed {
            body: row.get(0)?,
            signature: row.get(1)?,
        })
    })?;
    let changes = changes.map(|signed| Ok(Arc::new(Entry::saved(signed?)?)));
    let changes = changes.collect::<Result<_>>()?;
    let mut statement = conn
        .prepare("SELECT id, allowed, last_seen, addresses, control, host FROM shared_machines")?;
    let peers = statement.query_map([], |row| {
        let allowed: String = row.get(1)?;
        let last_seen = row.get(2)?;
        let addresses: Option<String> = row.get(3)?;
        let peer = Peer {
            allowed: Right::checked(&allowed).unwrap_or_default(),
            addresses: addresses.and_then(|text| serde_json::from_str(&text).ok()),
            last_seen,
            saved_seen: last_seen,
            control: row.get(4)?,
            host: row.get(5)?,
            ..Peer::default()
        };
        Ok((row.get(0)?, peer))
    })?;
    let peers = peers.collect::<rusqlite::Result<_>>()?;
    Ok(Some(Saved {
        machine,
        group,
        removed_by,
        changes,
        peers,
    }))
}

fn insert(conn: &Connection, entries: &[Arc<Entry>]) -> Result<()> {
    let sql = "INSERT OR IGNORE INTO shared_changes (print, body, signature) VALUES (?1, ?2, ?3)";
    for entry in entries {
        let Signed { body, signature } = &entry.signed;
        conn.prepare_cached(sql)?
            .execute([&entry.print, body, signature])?;
    }
    Ok(())
}

/// What the database keeps about another machine.
struct Row {
    id: String,
    allowed: String,
    control: bool,
    host: Option<String>,
    addresses: Option<String>,
    last_seen: Option<i64>,
}

impl Row {
    fn of(id: &str, peer: &Peer) -> Self {
        let addresses = peer.addresses.as_ref();
        Self {
            id: id.to_owned(),
            allowed: json!(peer.allowed).to_string(),
            control: peer.control,
            host: peer.host.clone(),
            addresses: addresses.map(|addresses| json!(addresses).to_string()),
            last_seen: peer.last_seen,
        }
    }

    fn save(&self, conn: &Connection) -> Result<()> {
        let sql = "SELECT allowed FROM shared_machines WHERE id = ?1";
        let before = conn.query_row(sql, [&self.id], |row| row.get::<_, String>(0));
        let before = before.optional()?;
        let read = |text: &str| Right::checked(text).unwrap_or_default();
        if before.is_some_and(|before| !read(&self.allowed).covers(&read(&before))) {
            // What the user allowed for one rule doesn't count for the next one.
            conn.execute("DELETE FROM link_commands WHERE machine = ?1", [&self.id])?;
        }
        conn.execute(
            "INSERT OR REPLACE INTO shared_machines (id, allowed, addresses, last_seen, control, host)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                self.id,
                self.allowed,
                self.addresses,
                self.last_seen,
                self.control,
                self.host
            ],
        )?;
        Ok(())
    }
}

impl Shared {
    async fn write(
        &self,
        work: impl FnOnce(&Connection) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        self.store
            .write(work)?
            .await
            .map_err(|error| anyhow!(error))?
    }

    async fn load(&self) -> Result<State> {
        let file = self.key_file.clone();
        let read = self
            .store
            .read(move |conn| Ok((read_key(&file)?, read_saved(conn)?)));
        let (key, saved) = read.await?;
        let Some(saved) = saved else {
            let about = about(&own_name(), &[], self.client);
            return self.begin(about, Vec::new(), None).await;
        };
        let mut log = Log::of(saved.group);
        let count = saved.changes.len();
        let taken = log.take_all(saved.changes).new.len();
        if taken < count {
            note(format_args!(
                "{} of {count} shared changes in the database do not fit",
                count - taken
            ));
        }
        let mut state = State {
            log,
            me: Me {
                id: saved.machine,
                // Only for the next lines, when there is none.
                key: Arc::new(key.unwrap_or_else(|| SigningKey::from_bytes(&[0; 32]))),
            },
            peers: saved.peers,
            invitation: None,
            removed_by: saved.removed_by,
            lost: false,
        };
        // The key never leaves its machine. Without it, or with another one, this is a copy of a
        // database, and nobody may go on with the numbers of the old key.
        if id_of(&state.me.key) != state.me.id {
            note(format_args!(
                "the key of this machine does not fit its settings, so it starts a group of its own"
            ));
            self.start_again(&mut state, None).await?;
        } else if let Some(name) = state.is_out() {
            self.start_again(&mut state, Some(name)).await?;
        }
        for id in state.take_back(&[]) {
            let peer = state.peers.entry(id.clone()).or_default();
            self.save_peer(&id, peer).await?;
        }
        Ok(state)
    }

    /// A new key, and a group with only this machine in it.
    async fn begin(
        &self,
        about: Value,
        settings: Vec<(String, Value)>,
        removed_by: Option<String>,
    ) -> Result<State> {
        let mut bytes = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *bytes).map_err(|error| anyhow!("no random numbers: {error}"))?;
        let key = SigningKey::from_bytes(&bytes);
        let me = Me {
            id: id_of(&key),
            key: Arc::new(key),
        };
        let (log, entries) = found(&me, about, settings)?;
        // Before the database. After a crash between the two, they don't fit, and it starts again.
        let file = self.key_file.clone();
        tokio::task::spawn_blocking(move || write_key(&file, &bytes)).await??;
        self.replace(me, log, entries, removed_by, BTreeMap::new())
            .await
    }

    /// Puts another group in the place of everything that was there.
    async fn replace(
        &self,
        me: Me,
        log: Log,
        entries: Vec<Arc<Entry>>,
        removed_by: Option<String>,
        peers: BTreeMap<String, Peer>,
    ) -> Result<State> {
        let (machine, group, by) = (me.id.clone(), log.group.clone(), removed_by.clone());
        let write = move |conn: &Connection| {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(
                "DELETE FROM shared_changes; DELETE FROM shared_machines;
                 DELETE FROM link_commands; DELETE FROM link_uses",
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO shared_group (one, machine, id, removed_by)
                 VALUES (1, ?1, ?2, ?3)",
                params![machine, group, by],
            )?;
            insert(&tx, &entries)?;
            Ok(tx.commit()?)
        };
        self.write(write).await?;
        Ok(State {
            me,
            log,
            peers,
            invitation: None,
            removed_by,
            lost: false,
        })
    }

    async fn save_peer(&self, id: &str, peer: &mut Peer) -> Result<()> {
        let row = Row::of(id, peer);
        self.write(move |conn| row.save(conn)).await?;
        peer.saved_seen = peer.last_seen;
        peer.unsaved = false;
        Ok(())
    }

    /// Not each time, because machines see each other twice a minute.
    async fn save_seen(&self, id: &str, peer: &mut Peer) -> Result<()> {
        match (peer.last_seen, peer.saved_seen) {
            (Some(now), Some(saved)) if now - saved < SEEN_PAUSE => Ok(()),
            (None, _) => Ok(()),
            _ => self.save_peer(id, peer).await,
        }
    }
}

pub fn read_key(file: &Path) -> Result<Option<SigningKey>> {
    let text = match std::fs::read(file) {
        Ok(text) => Zeroizing::new(text),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("cannot read the key of this machine"),
    };
    let bytes = std::str::from_utf8(&text)
        .ok()
        .and_then(|text| unhex(text.trim()));
    let bytes = Zeroizing::new(bytes.context("the key of this machine is damaged")?);
    Ok(Some(SigningKey::from_bytes(&bytes)))
}

/// A new file each time, so that nobody has it open with other rights. On the disk before its name
/// is there.
pub fn write_key(file: &Path, key: &[u8; 32]) -> Result<()> {
    let new = file.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut options = std::fs::OpenOptions::new();
    let mut open = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&new)?;
    open.write_all(Zeroizing::new(hex(key)).as_bytes())?;
    open.sync_all()?;
    std::fs::rename(&new, file)?;
    let folder = file.parent().context("the key has no folder")?;
    Ok(std::fs::File::open(folder)?.sync_all()?)
}
