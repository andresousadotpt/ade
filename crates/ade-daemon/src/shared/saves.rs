//! What the shared settings have for backups: who has a kit, and what each server sealed for those.
//! `docs/backup.md` is the contract. Nothing here can open a box.
//!
//! Every member can say something about everyone. So only what a server said itself, or someone whom
//! this computer believes, decides what is in a backup, and what is called missing.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::boxes::{VARIABLE, id_and_machine, is_gone, read_box, write_box};
use super::change::{Entry, print_of};
use super::log::{is_removal, machine_item};
use super::{MACHINE, SETTING, SPLIT, Shared, State, bad, link, note, sign_next};
use crate::http::Failure;
use crate::setups::SETUP;

pub(super) const KIT: &str = "kit/";
pub(super) const SAVED: &str = "saved/";
/// A server seals for so many, the newest ones.
const MAX_KITS: usize = 4;
/// How much the boxes of all other servers can take, in Base64.
const ROOM: usize = 8 * 1024 * 1024;
/// How much all settings can take in the file. Real ones are far smaller.
const SETTINGS_ROOM: usize = 4 * 1024 * 1024;
/// A computer can make only so many changes, and it needs most of them for later.
const MAX_SETTINGS: usize = 1_000;

/// The start of the SHA-256 of a public key.
pub fn short_print(recipient: &str) -> String {
    print_of(recipient)[..16].to_owned()
}

/// What a server said about one of its variables. Without kits there is no box, and the variable is
/// there.
#[derive(Serialize, Deserialize)]
struct Content {
    sealed: String,
    kits: Vec<String>,
    rev: i64,
}

fn content_of(said: &Entry) -> Option<Content> {
    serde_json::from_str(said.change.content.get()).ok()
}

/// For which change of a variable there is a box, and for which kits.
#[derive(PartialEq, Eq)]
pub struct Said {
    pub rev: i64,
    pub kits: Vec<String>,
}

/// What this server should seal, and what it has said about that.
pub struct Wanted {
    pub group: String,
    /// The public keys of the kits.
    pub kits: Vec<String>,
    /// Whether any computer has a kit, also one that gets nothing from here.
    pub asked: bool,
    pub said: BTreeMap<String, Said>,
}

pub enum Sealing {
    Sealed {
        rev: i64,
        bytes: Vec<u8>,
    },
    /// The variable is there, and nobody gets it.
    Closed {
        rev: i64,
    },
    Gone,
}

/// A variable and what to say about it.
pub type Save = (String, Sealing);

/// A server of the group, as it is in a backup.
#[derive(Serialize)]
pub struct Other {
    pub id: String,
    pub name: String,
    pub addresses: Vec<String>,
}

#[derive(Serialize)]
pub struct ForKit {
    /// Its id. Every member can change a name.
    pub server: String,
    pub sealed: String,
}

#[derive(Serialize)]
pub struct Missing {
    pub machine: String,
    pub count: usize,
}

/// A server that is not in the group any more, and still in the backup.
#[derive(Serialize)]
pub struct Former {
    pub machine: String,
    pub name: String,
}

/// The content is the JSON that somebody signed, as text. So nobody on its way reads it or writes it
/// again, which doesn't work with everything that a member can sign.
#[derive(Serialize, Deserialize)]
pub struct Setting {
    pub item: String,
    pub content: String,
}

/// What a backup has of the shared settings.
pub struct Parts {
    pub me: String,
    pub group: String,
    pub name: String,
    pub settings: Vec<Setting>,
    /// How many settings had no room.
    pub left_out: usize,
    pub servers: Vec<Other>,
    pub boxes: Vec<ForKit>,
    /// Somebody removed this computer from its group. So the others are not in the backup.
    pub removed: bool,
    pub missing: Vec<Missing>,
    pub former: Vec<Former>,
}

/// What a machine said last about each of its own things.
type Own<'a> = BTreeMap<&'a str, &'a Arc<Entry>>;

/// Everyone whose variables belong into a backup. What those said that are not in the group is
/// read from everything that they ever signed, because the one that removed a machine says how much
/// of it still counts.
pub(super) struct Words<'a> {
    state: &'a State,
    machines: Vec<&'a String>,
    former: BTreeMap<&'a str, Own<'a>>,
}

/// The settings that were put back, those that were there, those that ADE doesn't take, and what
/// was done together with them.
pub struct Back<T> {
    pub saved: usize,
    pub kept: usize,
    pub refused: usize,
    pub also: T,
}

/// Gives each of them what it needs, or its part of what is left. What a small one doesn't need goes
/// to the others.
fn shares(needs: &[usize], room: usize) -> Vec<usize> {
    let mut order: Vec<_> = (0..needs.len()).collect();
    order.sort_by_key(|&one| needs[one]);
    let (mut shares, mut left) = (vec![0; needs.len()], room);
    for (done, one) in order.into_iter().enumerate() {
        shares[one] = needs[one].min(left / (needs.len() - done));
        left -= shares[one];
    }
    shares
}

/// Who came into the group only through whom. A hacked machine can make up as many others as it
/// likes, and then all of them together are one branch.
#[derive(Default)]
struct Branches {
    /// The machines right under this one. Under "" are those that came in without another one.
    under: BTreeMap<String, Vec<String>>,
}

impl Branches {
    /// `through`: who came in only through each machine.
    fn of(through: &BTreeMap<String, BTreeSet<String>>) -> Self {
        let mut under = BTreeMap::<_, Vec<_>>::new();
        for machine in through.keys() {
            let above = through.iter().filter(|(_, all)| all.contains(machine));
            let nearest = above.min_by_key(|(one, all)| (all.len(), *one));
            let nearest = nearest.map_or_else(String::new, |(one, _)| one.clone());
            under.entry(nearest).or_default().push(machine.clone());
        }
        Self { under }
    }

    fn below(&self, machine: &str) -> &[String] {
        self.under.get(machine).map_or(&[], Vec::as_slice)
    }

    fn need(&self, machine: &str, needs: &BTreeMap<String, usize>) -> usize {
        let own = needs.get(machine).copied().unwrap_or(0);
        let below = self.below(machine).iter();
        own + below.map(|one| self.need(one, needs)).sum::<usize>()
    }

    /// How much of the room each machine gets. One has the same share as each branch under it.
    fn split(&self, needs: &BTreeMap<String, usize>, room: usize) -> BTreeMap<String, usize> {
        let (mut all, mut open) = (BTreeMap::new(), vec![(String::new(), room)]);
        while let Some((machine, room)) = open.pop() {
            let below = self.below(&machine);
            let own = needs.get(&machine).copied().unwrap_or(0);
            let parts: Vec<_> = std::iter::once(own)
                .chain(below.iter().map(|one| self.need(one, needs)))
                .collect();
            let parts = shares(&parts, room);
            open.extend(below.iter().cloned().zip(parts[1..].iter().copied()));
            all.insert(machine, parts[0]);
        }
        all
    }
}

impl State {
    /// The box that this server made for itself under this name.
    fn save_of(&self, item: &str, machine: &str) -> Option<Content> {
        content_of(self.log.said_by(item, machine)?)
    }

    fn kit_of(&self, machine: &str) -> Option<(String, i64)> {
        #[derive(Deserialize)]
        struct Kit {
            recipient: String,
        }
        let said = self.log.said_by(&format!("{KIT}{machine}"), machine)?;
        let kit: Kit = serde_json::from_str(said.change.content.get()).ok()?;
        crate::variables::is_recipient(&kit.recipient).then_some((kit.recipient, said.change.at))
    }

    /// Those whose variables belong into a backup: everyone who was ever in the group, unless it
    /// left, or this computer or someone whom it believes removed it. Otherwise any member could
    /// empty the backups.
    pub(super) fn for_backup(&self) -> Vec<&String> {
        let mut out = BTreeSet::new();
        for entry in self.log.all() {
            let change = &entry.change;
            let target = change.item.strip_prefix(MACHINE).unwrap_or_default();
            if !target.is_empty()
                && is_removal(&change.content)
                && (change.machine == target || self.believes(&change.machine))
            {
                out.insert(target);
            }
        }
        // Nobody removed those that one of them brought in, but without it they never were here.
        let through = self.came_through();
        let brought = through.iter().filter(|(by, _)| out.contains(by.as_str()));
        let brought: BTreeSet<_> = brought.flat_map(|(_, all)| all).collect();
        let others = self.log.ever().filter(|one| **one != self.me.id);
        let counts = |one: &&String| {
            self.is_member(one)
                || (!out.contains(one.as_str())
                    && (self.log.removed_by(one).is_some() || !brought.contains(one)))
        };
        others.filter(counts).collect()
    }

    /// For each machine: those who would never have come in without it, as this computer sees it.
    pub(super) fn came_through(&self) -> BTreeMap<String, BTreeSet<String>> {
        self.log
            .came_through(&self.me.id, |machine| self.believes(machine))
    }
}

impl<'a> Words<'a> {
    fn of(state: &'a State) -> Self {
        let machines = state.for_backup();
        let gone = machines.iter().filter(|one| !state.is_member(one));
        let gone = gone.map(|one| {
            let entries = state.log.entries(one).iter();
            let own = entries.map(|entry| (entry.change.item.as_str(), entry));
            (one.as_str(), own.collect())
        });
        Self {
            state,
            former: gone.collect(),
            machines,
        }
    }

    /// What this machine said itself.
    fn own(&self, item: &str, machine: &str) -> Option<&'a Arc<Entry>> {
        match self.former.get(machine) {
            Some(own) => own.get(item).copied(),
            None => self.state.log.said_by(item, machine),
        }
    }

    /// What it said itself, or someone whom this computer believes. The later one is right.
    fn told(&self, item: &str, machine: &str) -> Option<Arc<Entry>> {
        let log = &self.state.log;
        let others = log.said(item);
        let others = others.filter(|(by, _)| *by != machine && self.state.believes(by));
        let all = others.map(|(_, entry)| entry);
        let told = log.item_of(all.chain(self.own(item, machine)));
        told.map(|told| told.won)
    }

    /// The variables that somebody said something about, of each machine.
    fn named(&self) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
        let mut all = BTreeMap::<_, BTreeSet<_>>::new();
        for begins in [VARIABLE, SAVED] {
            let names = self.state.log.names(begins).map(String::as_str);
            let own = self.former.values().flat_map(|own| own.keys().copied());
            let both = names.chain(own);
            let both = both.filter_map(|name| id_and_machine(name.strip_prefix(begins)?));
            for (id, machine) in both {
                all.entry(machine).or_default().insert(id);
            }
        }
        all
    }

    /// Everything that this server has for the kit. What is not there, or too old, is counted.
    ///
    /// It says something itself about each variable that it has, when somebody has a kit. Before
    /// that, whoever this computer believes can know of one. The later of the two is right.
    fn boxes_of(&self, machine: &str, ids: &BTreeSet<&str>, print: &str) -> (Vec<String>, usize) {
        let (mut boxes, mut missing) = (Vec::new(), 0);
        for id in ids {
            let own = self.own(&format!("{SAVED}{id}/{machine}"), machine);
            let told = self.told(&format!("{VARIABLE}{id}/{machine}"), machine);
            let knew = |own: &Entry, told: &Entry| self.state.log.knew(own, told);
            let (is_there, is_new) = match (own, &told) {
                (None, None) => continue,
                (None, Some(told)) => (!is_gone(told), false),
                (Some(own), None) => (!is_gone(own), true),
                (Some(own), Some(told)) if knew(own, told) => (!is_gone(own), true),
                (Some(_), Some(told)) => (!is_gone(told), false),
            };
            if !is_there {
                continue;
            }
            let save = own.and_then(|own| content_of(own));
            let save = save.filter(|save| save.kits.iter().any(|one| one == print));
            let save = save.filter(|save| read_box(&save.sealed).is_some());
            // The one before is better than none.
            missing += usize::from(save.is_none() || !is_new);
            boxes.extend(save.map(|save| save.sealed));
        }
        (boxes, missing)
    }

    /// The boxes of all others, and what is missing of each.
    fn all_boxes(&self, print: &str) -> (Vec<ForKit>, Vec<Missing>) {
        let (named, none) = (self.named(), BTreeSet::new());
        let of = |one: &String| self.boxes_of(one, named.get(one.as_str()).unwrap_or(&none), print);
        let found: Vec<_> = self.machines.iter().map(|one| (*one, of(one))).collect();
        let size = |boxes: &[String]| boxes.iter().map(String::len).sum::<usize>();
        let needs = found
            .iter()
            .map(|(one, (boxes, _))| ((*one).clone(), size(boxes)))
            .collect();
        // Also those that are gone. Otherwise one could make up others, and then leave.
        let rooms = Branches::of(&self.state.came_through()).split(&needs, ROOM);
        let (mut all, mut missing) = (Vec::new(), Vec::new());
        for (machine, (boxes, mut count)) in found {
            let mut left = rooms.get(machine).copied().unwrap_or(0);
            for sealed in boxes {
                if sealed.len() > left {
                    count += 1;
                    continue;
                }
                left -= sealed.len();
                all.push(ForKit {
                    server: machine.clone(),
                    sealed,
                });
            }
            if count > 0 {
                missing.push(Missing {
                    machine: machine.clone(),
                    count,
                });
            }
        }
        (all, missing)
    }

    /// The name and the addresses of a server, as it says itself or someone whom this computer
    /// believes. Otherwise a hacked one could take the name of another one.
    fn card_of(&self, machine: &str) -> (String, Vec<String>) {
        let (name, addresses) = self.state.card(machine);
        let own = self.told(&machine_item(machine), machine);
        (
            own.and_then(|own| link::name_in(&own)).unwrap_or(name),
            addresses,
        )
    }
}

impl State {
    /// The settings that this ADE knows, and how many have no room. Those that came from someone
    /// whom this computer believes come first, and then the small ones. They are put back in this
    /// order, too.
    fn settings_for_backup(&self) -> (Vec<Setting>, usize) {
        let all = self.log.items().filter_map(|(name, item)| {
            let content = item.content();
            let setting = Setting {
                item: name.clone(),
                content: content.get().to_owned(),
            };
            let size = written(&setting.item) + written(&setting.content);
            let is_known = self.believes(&item.won.change.machine);
            (is_setting(name) && content.get() != "null").then_some((!is_known, size, setting))
        });
        let mut all: Vec<_> = all.collect();
        all.sort_by(|a, b| (a.0, a.1, &a.2.item).cmp(&(b.0, b.1, &b.2.item)));
        let (count, mut settings, mut left) = (all.len(), Vec::new(), SETTINGS_ROOM);
        for (_, size, setting) in all {
            if size <= left && settings.len() < MAX_SETTINGS {
                left -= size;
                settings.push(setting);
            }
        }
        let left_out = count - settings.len();
        (settings, left_out)
    }

    /// Signs what fits. One that doesn't stops no other one.
    fn sign_some(&self, settings: &[Setting]) -> Result<Vec<Arc<Entry>>, Failure> {
        if self.is_split() {
            return Err(bad(SPLIT));
        }
        let (mut log, mut entries) = (self.log.clone(), Vec::new());
        for Setting { item, content } in settings.iter().take(MAX_SETTINGS) {
            let content = RawValue::from_string(content.clone());
            let signed = content.ok();
            let signed = signed.and_then(|content| sign_next(&self.me, &log, item, &content).ok());
            let signed = signed.filter(|entry| log.keep_own(entry).is_ok());
            entries.extend(signed);
        }
        if entries.len() < settings.len() {
            let count = settings.len() - entries.len();
            note(format_args!("{count} settings of a backup don't fit"));
        }
        Ok(entries)
    }
}

/// How long a text is in the file: it is in JSON, which is a text in JSON itself.
fn written(text: &str) -> usize {
    let long = |byte: u8| match byte {
        b'"' | b'\\' => 4,
        0..0x20 => 7,
        _ => 1,
    };
    text.bytes().map(long).sum()
}

fn is_setting(item: &str) -> bool {
    let kinds = [SETTING, SETUP];
    let mut names = kinds.iter().filter_map(|kind| item.strip_prefix(kind));
    names.any(|name| !name.is_empty())
}

impl Shared {
    /// What this server should seal for the kits of others. Nothing while it is alone.
    pub async fn wanted_saves(&self) -> Result<Option<Wanted>> {
        let state = self.state().await?;
        let me = &state.me.id;
        if state.others().next().is_none() {
            return Ok(None);
        }
        // Their apps can use this server, so they can get the values anyway.
        let trusted = state.others().filter(|machine| state.may_control(machine));
        let mut kits: Vec<_> = trusted.filter_map(|one| state.kit_of(one)).collect();
        let asked = state.others().any(|one| state.kit_of(one).is_some());
        kits.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
        kits.truncate(MAX_KITS);
        let said = state.log.names(SAVED).filter_map(|name| {
            let (id, machine) = id_and_machine(name.strip_prefix(SAVED)?)?;
            if machine != me {
                return None;
            }
            let Content { rev, kits, .. } = state.save_of(name, me)?;
            Some((id.to_owned(), Said { rev, kits }))
        });
        Ok(Some(Wanted {
            group: state.log.group.clone(),
            kits: kits.into_iter().map(|(recipient, _)| recipient).collect(),
            asked,
            said: said.collect(),
        }))
    }

    /// Says these boxes, or that they are gone. Nothing happens in another group.
    pub async fn say_saves(
        &self,
        group: &str,
        kits: &[String],
        saves: Vec<Save>,
    ) -> Result<(), Failure> {
        let mut state = self.state().await?;
        if state.log.group != group {
            return Ok(());
        }
        let me = state.me.id.clone();
        let kits: Vec<_> = kits.iter().map(|kit| short_print(kit)).collect();
        let items = saves.into_iter().map(|(id, save)| {
            let content = match save {
                Sealing::Sealed { rev, bytes } => {
                    json!({ "sealed": write_box(&bytes), "kits": kits, "rev": rev })
                }
                Sealing::Closed { rev } => json!({ "sealed": "", "kits": [], "rev": rev }),
                Sealing::Gone => Value::Null,
            };
            (format!("{SAVED}{id}/{me}"), content)
        });
        let entries = state.sign_all(items.collect())?;
        self.add(&mut state, entries).await?;
        Ok(())
    }

    /// Tells the others which kit this computer has, so that they seal for it.
    pub async fn say_kit(&self, recipient: Option<&str>) -> Result<(), Failure> {
        let mut state = self.state().await?;
        let me = state.me.id.clone();
        let said = state.kit_of(&me).map(|(recipient, _)| recipient);
        if state.others().next().is_none() || said.as_deref() == recipient {
            return Ok(());
        }
        let content = recipient.map_or(Value::Null, |one| json!({ "recipient": one }));
        let entries = state.sign_all(vec![(format!("{KIT}{me}"), content)])?;
        self.add(&mut state, entries).await?;
        Ok(())
    }

    /// What goes into a backup for the kit with this print.
    pub async fn backup_parts(&self, print: &str) -> Result<Parts> {
        let state = self.state().await?;
        let words = Words::of(&state);
        let (boxes, missing) = words.all_boxes(print);
        let (settings, left_out) = state.settings_for_backup();
        let (mut servers, mut former) = (Vec::new(), Vec::new());
        for machine in &words.machines {
            let (name, addresses) = words.card_of(machine);
            if !state.is_member(machine) {
                former.push(Former {
                    machine: (*machine).clone(),
                    name: name.clone(),
                });
            }
            servers.push(Other {
                id: (*machine).clone(),
                name,
                addresses,
            });
        }
        Ok(Parts {
            me: state.me.id.clone(),
            group: state.log.group.clone(),
            name: state.card(&state.me.id).0,
            settings,
            left_out,
            servers,
            former,
            boxes,
            removed: state.removed_by.is_some(),
            missing,
        })
    }

    /// Puts settings of a backup back that the group doesn't have, after `also`. When that fails,
    /// nothing is saved.
    pub async fn restore<T>(
        &self,
        settings: Vec<Setting>,
        also: impl Future<Output = Result<T, Failure>>,
    ) -> Result<Back<T>, Failure> {
        let mut state = self.state().await?;
        let all = settings.len();
        let mut new = settings;
        // A newer ADE can have made the backup.
        new.retain(|one| is_setting(&one.item));
        let known = new.len();
        new.retain(|one| {
            let item = state.log.item(&one.item);
            item.is_none_or(|item| item.content().get() == "null")
        });
        let kept = known - new.len();
        let entries = state.sign_some(&new)?;
        let saved = entries.len();
        let also = also.await?;
        self.add(&mut state, entries).await?;
        Ok(Back {
            saved,
            kept,
            refused: all - kept - saved,
            also,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_should_get_what_others_do_not_need() {
        assert_eq!(shares(&[5, 1, 9], 12), [5, 1, 6]);
        assert_eq!(shares(&[9, 9, 0], 10), [5, 5, 0]);
        assert_eq!(shares(&[], 10), [0; 0]);
    }

    /// `hacked` made up 60 others, and some of those made up more.
    #[test]
    fn a_machine_should_share_its_room_with_those_that_it_made_up() {
        let all = |names: &[&str]| names.iter().map(|&one| one.to_owned()).collect();
        let fakes: Vec<_> = (0..60).map(|n| format!("fake-{n}")).collect();
        let mut through = BTreeMap::from([
            ("hetzner-1".to_owned(), all(&[])),
            ("mac-mini".to_owned(), all(&[])),
            ("hacked".to_owned(), fakes.iter().cloned().collect()),
        ]);
        through.extend(fakes.iter().map(|one| (one.clone(), all(&[]))));
        through.insert("fake-0".to_owned(), fakes[30..].iter().cloned().collect());
        let needs = through.keys().map(|one| (one.clone(), 1_000)).collect();
        let parts = Branches::of(&through).split(&needs, 3_000);
        assert_eq!(parts["hetzner-1"], 1_000);
        assert_eq!(parts["mac-mini"], 1_000);
        assert!(parts["hacked"] > 0);
        assert!(parts.values().sum::<usize>() <= 3_000);

        // Everyone came in through an honest one. It still has a share of its own.
        let (mut under, others) = (through.clone(), through.keys().cloned().collect());
        under.insert("homelab".to_owned(), others);
        let needs = under.keys().map(|one| (one.clone(), 1_000)).collect();
        let parts = Branches::of(&under).split(&needs, 4_000);
        for honest in ["homelab", "hetzner-1", "mac-mini"] {
            assert_eq!(parts[honest], 1_000, "{honest}");
        }
    }
}
