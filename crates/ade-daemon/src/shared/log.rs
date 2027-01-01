//! All changes of a group, and the state that follows from them. Nothing here reads a clock, a disk
//! or the network: machines with the same changes have the same state.
//!
//! What is kept and what it means are two things. A change is kept when it is signed by a machine
//! that someone added, and follows the change before it. Only then `settle` finds out what counts.
//! If it were refused for what other machines did, the order in which changes come would decide.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::boxes::Told;
use super::change::{Change, Entry, MAX_CHANGES, MAX_MACHINES, Signed};
use crate::unhex;

/// All changes of one machine, and of all machines together.
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ALL_BYTES: usize = 64 * 1024 * 1024;
pub const MACHINE: &str = "machine/";
pub const ACCESS: &str = "access/";

/// What one machine may do on another one. More access is a larger one.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    None,
    Ask,
    Allow,
}

/// Anything that is not understood gives no access.
pub fn level_of(content: &RawValue) -> Level {
    #[derive(Deserialize)]
    struct Access {
        level: Level,
    }
    let access = serde_json::from_str::<Access>(content.get());
    access.map_or(Level::None, |access| access.level)
}

pub fn is_removal(content: &RawValue) -> bool {
    #[derive(Deserialize)]
    struct Removal {
        removed: bool,
    }
    let removal = serde_json::from_str::<Removal>(content.get());
    removal.is_ok_and(|removal| removal.removed)
}

/// Whether this adds a machine that was there already, so that it stays when the one goes that
/// brought it in.
fn is_again(content: &RawValue) -> bool {
    #[derive(Deserialize)]
    struct Add {
        #[serde(default)]
        again: bool,
    }
    serde_json::from_str::<Add>(content.get()).is_ok_and(|add| add.again)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Taken {
    New,
    Known,
}

/// Why a change was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    OtherGroup,
    /// Something before it is missing.
    Gap,
    /// It doesn't follow the change before it.
    Broken,
    /// Nobody added this machine.
    Stranger,
    /// The history of this machine was split before this number.
    Split,
    Full,
}

/// The changes of one machine, without a gap.
#[derive(Clone, Default)]
struct Chain {
    entries: Vec<Arc<Entry>>,
    bytes: usize,
    /// Two changes with one number, which is the next one after `entries`. They are the proof.
    split: Option<[Arc<Entry>; 2]>,
}

impl Chain {
    fn len(&self) -> u64 {
        self.entries.len() as u64
    }

    /// The number from which on its settings don't count.
    fn split_at(&self) -> Option<u64> {
        self.split.as_ref().map(|_| self.len() + 1)
    }
}

/// One setting, and the versions that lost a clash.
#[derive(Clone, Debug)]
pub struct Item {
    pub won: Arc<Entry>,
    pub others: Vec<Arc<Entry>>,
}

impl Item {
    pub fn content(&self) -> &RawValue {
        &self.won.change.content
    }
}

/// Some numbers of each machine with the prints of those changes, the last one first. Most are near
/// the end, so that two histories can soon be told apart.
pub type Have = BTreeMap<String, Vec<(u64, String)>>;
/// For each machine, one of its changes.
pub type Numbers = BTreeMap<String, u64>;

/// What a log has, so that another one can find out what it is missing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Offer {
    pub have: Have,
    /// From which number on a machine with a split history doesn't count.
    pub splits: Numbers,
    /// For each machine, who added it, and with which change.
    pub added: BTreeMap<String, BTreeMap<String, (u64, String)>>,
    /// For each machine that was removed: how much of it still counts, and the print of the change
    /// that says so.
    pub removed: BTreeMap<String, (u64, String)>,
}

#[derive(Clone, Default)]
pub struct Log {
    /// The id of the group: the print of its first change.
    pub group: String,
    /// Every machine that was ever added. One comes after the one that added it, the first machine
    /// of the group comes first.
    order: Vec<String>,
    chains: BTreeMap<String, Chain>,
    /// Who was added, by whom. Of each pair, the first change, see `first`. These two are kept
    /// for themselves, so that a split history doesn't bring a machine back or lose one.
    adds: BTreeMap<(String, String), Arc<Entry>>,
    /// One removal of each machine: the one that leaves least of it.
    removals: BTreeMap<String, Arc<Entry>>,
    /// Up to which number the settings of each machine count. 0 for one that nobody added who
    /// could.
    counts: Numbers,
    /// For each item, the last change of each machine that counts.
    last: BTreeMap<String, BTreeMap<String, Arc<Entry>>>,
    /// What came since the last look, and what that made worthless.
    touched: Vec<Arc<Entry>>,
    dropped: Vec<Arc<Entry>>,
}

/// What `take_all` did.
#[derive(Default)]
pub struct Batch {
    pub new: Vec<Arc<Entry>>,
    /// The last numbers of what was known already.
    pub known: Numbers,
    /// Machines of which it takes nothing more.
    pub full: BTreeSet<String>,
    /// What the database does not need any more.
    pub dropped: Vec<Arc<Entry>>,
}

/// How much of its target a removal leaves. The print decides between two that leave the same.
fn leaves(removal: &Entry, target: &str) -> (u64, String) {
    let change = &removal.change;
    let until = if change.machine == target {
        change.number
    } else {
        change.seen.get(target).copied().unwrap_or(0)
    };
    (until, removal.print.clone())
}

/// Which of two changes came first. The print decides between two with one number.
fn first(add: &Entry) -> (u64, String) {
    (add.change.number, add.print.clone())
}

impl Offer {
    /// The last number of each machine.
    pub fn last(&self) -> Numbers {
        let last = self.have.iter();
        let last = last.filter_map(|(id, numbers)| Some((id.clone(), numbers.first()?.0)));
        last.collect()
    }
}

impl Log {
    /// The changes of a group that is known by its id only. They come one by one.
    pub fn of(group: String) -> Self {
        Self {
            group,
            ..Self::default()
        }
    }

    /// Whether it is in the group now.
    pub fn is_member(&self, machine: &str) -> bool {
        !self.removals.contains_key(machine) && self.counts.get(machine).is_some_and(|&to| to > 0)
    }

    pub fn members(&self) -> impl Iterator<Item = &String> {
        self.order.iter().filter(|machine| self.is_member(machine))
    }

    /// Everyone who is in the group, or was.
    pub fn ever(&self) -> impl Iterator<Item = &String> {
        self.order.iter()
    }

    /// Whether it is in the group, or was.
    pub fn knows(&self, machine: &str) -> bool {
        self.chains.contains_key(machine)
    }

    /// How many machines the group ever had.
    pub fn count(&self) -> usize {
        self.order.len()
    }

    pub fn removed_by(&self, machine: &str) -> Option<&str> {
        let removal = self.removals.get(machine)?;
        Some(&removal.change.machine)
    }

    /// The machines that this one removed, in its own words.
    pub fn removals_by(&self, machine: &str) -> Vec<Signed> {
        let all = self.removals.values();
        let own = all.filter(|one| one.change.machine == machine);
        own.map(|one| one.signed.clone()).collect()
    }

    /// The member that removed this machine, when one of these changes says that it was the other way
    /// round. A removed machine can say nothing else. Otherwise a stolen computer that was removed
    /// in one place could remove that place in another one, and nobody there would hear of it.
    ///
    /// The change itself is worth nothing here. Its machine could leave out of `seen` whatever it
    /// likes, and so throw out everybody that the other one added.
    pub fn accused_by(&self, machine: &str, changes: &[Arc<Entry>]) -> Option<String> {
        let by = self.removed_by(machine)?;
        let item = machine_item(by);
        let says = changes.iter().map(|one| &one.change).any(|change| {
            change.machine == machine
                && change.group == self.group
                && change.item == item
                && is_removal(&change.content)
        });
        (says && by != machine && self.is_member(by)).then(|| by.to_owned())
    }

    pub fn entries(&self, machine: &str) -> &[Arc<Entry>] {
        let chain = self.chains.get(machine);
        chain.map_or(&[], |chain| chain.entries.as_slice())
    }

    pub fn is_split(&self, machine: &str) -> bool {
        let chain = self.chains.get(machine);
        chain.is_some_and(|chain| chain.split.is_some())
    }

    /// Members that nobody stands for without this one, also not through each other. `me` is the one
    /// that wants to remove it.
    pub fn only_added_by(&self, machine: &str, me: &str) -> Vec<String> {
        let mut there = BTreeSet::new();
        // Nobody can add the first machine.
        let mut open = vec![self.order[0].as_str(), me];
        while let Some(one) = open.pop() {
            if one == machine || !self.is_member(one) || !there.insert(one) {
                continue;
            }
            let added = self.adds.keys().filter(|(_, by)| by == one);
            open.extend(added.map(|(target, _)| target.as_str()));
        }
        let members = self.members().filter(|one| *one != machine);
        members
            .filter(|one| !there.contains(one.as_str()))
            .cloned()
            .collect()
    }

    /// For each machine that the group ever had: everyone who would never have come into it without
    /// that one, as seen from `me`. It makes no difference who was removed since then.
    pub fn came_through(
        &self,
        me: &str,
        believed: impl Fn(&str) -> bool,
    ) -> BTreeMap<String, BTreeSet<String>> {
        let mut added = BTreeMap::<_, Vec<_>>::new();
        for ((target, by), add) in &self.adds {
            // It only kept one that had come in through somebody else. It says so itself: what
            // others signed about that machine can be made up later.
            if believed(by) && is_again(&add.change.content) {
                continue;
            }
            added.entry(by.as_str()).or_default().push(target.as_str());
        }
        let through = |machine: &String| {
            let mut there = BTreeSet::new();
            // Nobody can add the first machine.
            let mut open = vec![self.order[0].as_str(), me];
            while let Some(one) = open.pop() {
                if one != machine && there.insert(one) {
                    open.extend(added.get(one).into_iter().flatten());
                }
            }
            let others = self.order.iter().filter(|one| *one != machine);
            let others = others.filter(|one| !there.contains(one.as_str()));
            (machine.clone(), others.cloned().collect())
        };
        let all = self.order.iter().filter(|machine| *machine != me);
        all.map(through).collect()
    }

    /// `known` are numbers that the other one has given already, when that brought nothing new.
    pub fn offer(&self, known: &Numbers) -> Offer {
        let some = |(machine, chain): (&String, &Chain)| {
            let last = chain.len();
            let steps = std::iter::successors(Some(1), |step| Some(step * 2));
            let back = steps.map_while(|step| last.checked_sub(step));
            let mut numbers: Vec<_> = [last, 1]
                .into_iter()
                .chain(known.get(machine).copied())
                .chain(back)
                .filter(|&number| (1..=last).contains(&number))
                .collect();
            numbers.sort_unstable_by(|a, b| b.cmp(a));
            numbers.dedup();
            let print = |number| {
                let entry: &Entry = &chain.entries[number as usize - 1];
                (number, entry.print.clone())
            };
            let numbers: Vec<_> = numbers.into_iter().map(print).collect();
            (!numbers.is_empty()).then(|| (machine.clone(), numbers))
        };
        let splits = self.chains.iter();
        let mut added = BTreeMap::<_, BTreeMap<_, _>>::new();
        for ((target, by), add) in &self.adds {
            let by = (by.clone(), first(add));
            added.entry(target.clone()).or_default().extend([by]);
        }
        let removed = self.removals.iter();
        Offer {
            have: self.chains.iter().filter_map(some).collect(),
            splits: splits
                .filter_map(|(id, chain)| Some((id.clone(), chain.split_at()?)))
                .collect(),
            added,
            removed: removed
                .map(|(target, one)| (target.clone(), leaves(one, target)))
                .collect(),
        }
    }

    /// The numbers that a new change of this machine names.
    pub fn seen_by(&self, machine: &str) -> Numbers {
        let others = self.chains.iter().filter(|(id, _)| *id != machine);
        let mut seen: Numbers = others
            .map(|(id, chain)| (id.clone(), chain.len()))
            .collect();
        // A split takes changes away, but nobody can forget what it has seen.
        if let Some(last) = self.entries(machine).last() {
            for (id, &number) in &last.change.seen {
                let now = seen.entry(id.clone()).or_default();
                *now = (*now).max(number);
            }
        }
        seen.retain(|_, number| *number > 0);
        seen
    }

    /// Takes one change that is not here yet, when it fits.
    #[cfg(test)]
    pub fn take(&mut self, entry: Arc<Entry>) -> Result<Taken, Refused> {
        let (is_news, taken) = self.keep(&entry);
        self.settle();
        if is_news { Ok(Taken::New) } else { taken }
    }

    /// Takes one that was just signed by this machine, or nothing of it.
    pub fn take_own(&mut self, entry: &Arc<Entry>) -> Result<(), Refused> {
        self.keep_own(entry)?;
        self.settle();
        Ok(())
    }

    /// The same for the first of many. `settle` has to come after the last one.
    pub fn keep_own(&mut self, entry: &Arc<Entry>) -> Result<(), Refused> {
        self.may_keep(entry)?;
        let change = &entry.change;
        if self.is_split(&change.machine) {
            return Err(Refused::Split);
        }
        if change.number != self.chains[&change.machine].len() + 1 {
            return Err(Refused::Gap);
        }
        if self.other_history(entry).is_some() {
            return Err(Refused::Split);
        }
        self.may_follow(entry)?;
        self.has_room(entry)?;
        self.keep(entry).1.map(|_| ())
    }

    /// Takes what it can, in whatever order it came.
    pub fn take_all(&mut self, entries: Vec<Arc<Entry>>) -> Batch {
        let mut batch = Batch::default();
        let targets = entries
            .iter()
            .filter_map(|one| one.change.item.strip_prefix(MACHINE));
        let targets: Vec<_> = targets.map(str::to_owned).collect();
        let mut left = entries;
        // So that each one comes after the one before it, and a mixed list takes few rounds.
        left.sort_by_key(|entry| entry.change.number);
        let mut told = BTreeSet::new();
        let mut moved = true;
        while moved && !left.is_empty() {
            moved = false;
            for entry in std::mem::take(&mut left) {
                let (is_news, taken) = self.keep(&entry);
                let waits = matches!(taken, Err(Refused::Gap | Refused::Stranger))
                    || self.removes_unknown(&entry.change);
                moved |= is_news || !waits || taken == Ok(Taken::New);
                match taken {
                    Ok(Taken::Known) if !is_news && !told.contains(&entry.print) => {
                        let change = &entry.change;
                        let last = batch.known.entry(change.machine.clone()).or_default();
                        *last = (*last).max(change.number);
                    }
                    Err(Refused::Full) => {
                        batch.full.insert(entry.change.machine.clone());
                    }
                    _ => {}
                }
                // What it says about a machine counts at once. It can still wait for its place.
                if (is_news || taken == Ok(Taken::New)) && told.insert(entry.print.clone()) {
                    batch.new.push(Arc::clone(&entry));
                }
                if waits {
                    left.push(entry);
                }
            }
        }
        if self.order.len() >= MAX_MACHINES {
            let unknown = targets.into_iter().filter(|target| !self.knows(target));
            batch.full.extend(unknown);
        }
        self.settle();
        let dropped = std::mem::take(&mut self.dropped);
        batch.dropped = dropped.into_iter().filter(|one| !self.holds(one)).collect();
        batch
    }

    /// Whether this change is still good for something.
    pub fn holds(&self, entry: &Entry) -> bool {
        let change = &entry.change;
        let same = |one: &Arc<Entry>| one.print == entry.print;
        let Some(chain) = self.chains.get(&change.machine) else {
            return false;
        };
        chain
            .entries
            .get(change.number as usize - 1)
            .is_some_and(same)
            || chain.split.iter().flatten().any(same)
            || self.adds.values().any(same)
            || self.removals.values().any(same)
    }

    /// Keeps a change, without finding out what follows from it.
    /// Also says whether there was news in it about a machine.
    fn keep(&mut self, entry: &Arc<Entry>) -> (bool, Result<Taken, Refused>) {
        if let Err(refused) = self.may_keep(entry) {
            return (false, Err(refused));
        }
        (self.learn(entry), self.append(entry))
    }

    fn may_keep(&mut self, entry: &Entry) -> Result<(), Refused> {
        let change = &entry.change;
        let is_start = entry.print == self.group;
        let fits = if is_start {
            let item = change.item.strip_prefix(MACHINE);
            change.group.is_empty() && change.number == 1 && item == Some(&change.machine)
        } else {
            change.group == self.group
        };
        if !fits {
            return Err(Refused::OtherGroup);
        }
        if is_start && self.order.is_empty() {
            self.order.push(change.machine.clone());
            self.chains.insert(change.machine.clone(), Chain::default());
        }
        if !self.chains.contains_key(&change.machine) {
            return Err(Refused::Stranger);
        }
        // Another first change of the first machine would take away the group itself.
        if change.number == 1 && !is_start && change.machine == self.order[0] {
            return Err(Refused::Broken);
        }
        Ok(())
    }

    /// A removal of someone that may still be added.
    fn removes_unknown(&self, change: &Change) -> bool {
        let target = change.item.strip_prefix(MACHINE);
        target.is_some_and(|target| !self.knows(target)) && is_removal(&change.content)
    }

    /// Keeps who was added and removed. True when this is new.
    fn learn(&mut self, entry: &Arc<Entry>) -> bool {
        let change = &entry.change;
        let Some(target) = change.item.strip_prefix(MACHINE) else {
            return false;
        };
        let (by, target) = (change.machine.clone(), target.to_owned());
        let old = if is_removal(&change.content) {
            let old = self.removals.get(&target);
            let less = old.is_none_or(|old| leaves(entry, &target) < leaves(old, &target));
            if !self.knows(&target) || !less {
                return false;
            }
            self.removals.insert(target, Arc::clone(entry))
        } else {
            // What a machine says about itself adds nobody.
            if by == target || target == self.order[0] || unhex::<32>(&target).is_none() {
                return false;
            }
            if !self.knows(&target) {
                if self.order.len() >= MAX_MACHINES {
                    return false;
                }
                self.order.push(target.clone());
                self.chains.insert(target.clone(), Chain::default());
                // Someone can have removed it before this came. After a restart, that comes second.
                let item = &change.item;
                let chains = self.chains.values();
                let all = chains.flat_map(|chain| {
                    let proof = chain.split.iter().flatten();
                    chain.entries.iter().chain(proof)
                });
                let about_it = all.filter(|one| one.change.item == *item).cloned();
                for one in about_it.collect::<Vec<_>>() {
                    self.learn(&one);
                }
            }
            let key = (target, by);
            let old = self.adds.get(&key);
            if old.is_some_and(|old| first(old) <= first(entry)) {
                return false;
            }
            self.adds.insert(key, Arc::clone(entry))
        };
        self.dropped.extend(old);
        true
    }

    /// Puts a change after the last one of its machine.
    fn append(&mut self, entry: &Arc<Entry>) -> Result<Taken, Refused> {
        let change = &entry.change;
        let (machine, number) = (&change.machine, change.number);
        let chain = &self.chains[machine];
        if let Some(known) = chain.entries.get(number as usize - 1) {
            if known.print == entry.print {
                return Ok(Taken::Known);
            }
            let proof = [Arc::clone(known), Arc::clone(entry)];
            self.may_follow(entry)?;
            return Ok(self.split(machine, number, proof));
        }
        if let Some(proof) = &chain.split {
            let known = proof.iter().any(|one| one.print == entry.print);
            return if known {
                Ok(Taken::Known)
            } else {
                Err(Refused::Split)
            };
        }
        if number > chain.len() + 1 {
            return Err(Refused::Gap);
        }
        self.may_follow(entry)?;
        if let Some(other) = self.other_history(entry) {
            let proof = [other, Arc::clone(entry)];
            return Ok(self.split(machine, number, proof));
        }
        self.has_room(entry)?;
        let chain = self.chains.get_mut(machine).expect("it was just there");
        chain.entries.push(Arc::clone(entry));
        chain.bytes += entry.size();
        self.touched.push(Arc::clone(entry));
        Ok(Taken::New)
    }

    /// Whether it fits to the change with the number before it, which has to be here. One that
    /// doesn't is no proof of anything. Otherwise one machine could have a proof that another one
    /// refuses.
    fn may_follow(&self, entry: &Entry) -> Result<(), Refused> {
        let change = &entry.change;
        let entries = self.entries(&change.machine);
        let before = (change.number as usize - 1).checked_sub(1);
        let fits = match before.map(|at| &entries[at]) {
            Some(last) => {
                let grows = |(id, number): (&String, &u64)| change.seen.get(id) >= Some(number);
                change.previous == last.print && last.change.seen.iter().all(grows)
            }
            None => change.previous.is_empty(),
        };
        if fits { Ok(()) } else { Err(Refused::Broken) }
    }

    /// Another change with this number that fits here, too. It was kept for what it says about a
    /// machine.
    fn other_history(&self, entry: &Entry) -> Option<Arc<Entry>> {
        let (change, mut kept) = (
            &entry.change,
            self.adds.values().chain(self.removals.values()),
        );
        let other = kept.find(|one| {
            one.change.machine == change.machine
                && one.change.number == change.number
                && one.print != entry.print
                && self.may_follow(one).is_ok()
        });
        other.cloned()
    }

    fn has_room(&self, entry: &Entry) -> Result<(), Refused> {
        let chain = &self.chains[&entry.change.machine];
        let all: usize = self.chains.values().map(|chain| chain.bytes).sum();
        let size = entry.size();
        let is_full = chain.len() >= MAX_CHANGES
            || chain.bytes + size > MAX_BYTES
            || all + size > MAX_ALL_BYTES;
        if is_full { Err(Refused::Full) } else { Ok(()) }
    }

    fn split(&mut self, machine: &str, number: u64, proof: [Arc<Entry>; 2]) -> Taken {
        let chain = self.chains.get_mut(machine).expect("it was just there");
        let gone = chain.entries.split_off(number as usize - 1);
        chain.bytes -= gone.iter().map(|entry| entry.size()).sum::<usize>();
        let old = chain.split.replace(proof);
        self.dropped.extend(gone);
        self.dropped.extend(old.into_iter().flatten());
        Taken::New
    }

    /// Finds out what counts.
    pub fn settle(&mut self) {
        let touched = std::mem::take(&mut self.touched);
        let counts = self.find_counts();
        let before = std::mem::replace(&mut self.counts, counts);
        for (machine, &to) in &self.counts {
            let chain = &self.chains[machine];
            let old = before.get(machine).copied().unwrap_or(0);
            // Less than before, or more that was here already.
            let is_other = old != to && !(old == u64::MAX && to >= chain.len());
            let is_shorter = self
                .dropped
                .iter()
                .any(|one| one.change.machine == *machine);
            if !is_other && !is_shorter {
                continue;
            }
            for entries in self.last.values_mut() {
                entries.remove(machine);
            }
            for entry in chain
                .entries
                .iter()
                .take_while(|one| one.change.number <= to)
            {
                note_last(&mut self.last, entry);
            }
        }
        for entry in &touched {
            let change = &entry.change;
            let is_there = self
                .entries(&change.machine)
                .get(change.number as usize - 1)
                .is_some_and(|there| there.print == entry.print);
            if is_there && change.number <= self.counts[&change.machine] {
                note_last(&mut self.last, entry);
            }
        }
        self.last.retain(|_, entries| !entries.is_empty());
    }

    /// A walk from the first machine to those that it added, and so on.
    ///
    /// A removal counts for good, whoever made it, also when that one was removed itself. If
    /// something could end a removal, a removed machine could come back. Settings and added
    /// machines count up to the number that the removal names.
    fn find_counts(&self) -> Numbers {
        let mut counts: Numbers = self.order.iter().map(|id| (id.clone(), 0)).collect();
        let mut by: BTreeMap<&str, Vec<(&str, u64)>> = BTreeMap::new();
        for ((target, adder), add) in &self.adds {
            by.entry(adder)
                .or_default()
                .push((target, add.change.number));
        }
        let mut open: Vec<&str> = self.order.first().map(String::as_str).into_iter().collect();
        let mut done = BTreeSet::new();
        while let Some(machine) = open.pop() {
            if !done.insert(machine) {
                continue;
            }
            let removal = self.removals.get(machine);
            let until = removal.map_or(u64::MAX, |removal| leaves(removal, machine).0);
            counts.insert(machine.to_owned(), until);
            // One that is still there could add them again. Of one that was removed, nothing counts
            // that only another history has.
            let split = self.chains[machine]
                .split_at()
                .filter(|_| removal.is_some());
            let added = by.get(machine).into_iter().flatten();
            let counting = added.filter(|(_, number)| {
                *number <= until && split.is_none_or(|split| *number < split)
            });
            open.extend(counting.map(|(target, _)| *target));
        }
        counts
    }

    /// What was last said about a machine: its name, and the addresses. Only the machine itself
    /// says where it is, and until then, the one that added it. Otherwise one hacked machine could
    /// put itself in the place of all others.
    pub fn about(&self, machine: &str) -> (Option<Arc<Entry>>, Option<Arc<Entry>>) {
        let all = self.last.get(&machine_item(machine));
        let named = all.and_then(|all| self.item_of(all.values()));
        let own = all.and_then(|all| all.get(machine)).cloned();
        let adds = self
            .adds
            .iter()
            .filter(|((target, _), _)| target == machine);
        let adds = adds.map(|(_, add)| Arc::clone(add));
        let add = adds.min_by_key(|add| first(add));
        (
            named.map(|item| item.won).or_else(|| add.clone()),
            own.or(add),
        )
    }

    /// How many changes someone doesn't have whose last numbers are these.
    pub fn count_missing(&self, last: &Numbers) -> u64 {
        let missing = self.chains.iter().map(|(machine, chain)| {
            let last = last.get(machine).copied().unwrap_or(0);
            chain.len().saturating_sub(last)
        });
        missing.sum()
    }

    /// When it was removed, by the clock of the one that did it.
    pub fn removal_of(&self, machine: &str) -> Option<&Arc<Entry>> {
        self.removals.get(machine)
    }

    /// The names of the items that begin like this.
    pub fn names(&self, begins: &str) -> impl Iterator<Item = &String> {
        let from = self.last.range(begins.to_owned()..);
        from.map(|(name, _)| name)
            .take_while(move |name| name.starts_with(begins))
    }

    /// Every change that counts, in the order of each machine.
    pub fn all(&self) -> impl Iterator<Item = &Arc<Entry>> {
        self.chains.values().flat_map(|chain| &chain.entries)
    }

    /// What each machine said last about an item.
    pub fn said(&self, name: &str) -> impl Iterator<Item = (&String, &Arc<Entry>)> {
        self.last.get(name).into_iter().flatten()
    }

    /// What this machine said last about an item.
    pub fn said_by(&self, name: &str, machine: &str) -> Option<&Arc<Entry>> {
        self.last.get(name)?.get(machine)
    }

    /// The same as `item`, as if only these machines had said something.
    pub fn item_from(&self, name: &str, may: impl Fn(&str) -> bool) -> Option<Item> {
        let all = self.last.get(name)?.iter();
        self.item_of(all.filter(|(machine, _)| may(machine)).map(|(_, one)| one))
    }

    /// Whether this change comes after the one that was taken last, which can be one of a machine
    /// that is not asked any more.
    pub fn replaces(&self, new: &Entry, last: &Told) -> bool {
        if new.print == last.print {
            return false;
        }
        let place = last.number.saturating_sub(1) as usize;
        let old = self.entries(&last.machine).get(place);
        let Some(old) = old.filter(|old| old.print == last.print) else {
            return new.change.at > last.at;
        };
        match (self.knew(new, old), self.knew(old, new)) {
            (true, false) => true,
            (false, true) => false,
            _ => rank(new) > rank(old),
        }
    }

    pub fn item(&self, name: &str) -> Option<Item> {
        self.item_of(self.last.get(name)?.values())
    }

    /// What these changes of one item come to. There is at most one of each machine.
    pub fn item_of<'a>(&self, all: impl Iterator<Item = &'a Arc<Entry>>) -> Option<Item> {
        let all: Vec<_> = all.collect();
        let after = |later: &Entry, entry: &Entry| {
            // Two that say to have known each other can't both be right. Who was removed is not
            // believed, and otherwise it means nothing.
            let is_trusted = |one: &Entry| self.is_member(&one.change.machine);
            self.knew(later, entry)
                && (!self.knew(entry, later) || (is_trusted(later) && !is_trusted(entry)))
        };
        let ends = all
            .iter()
            .filter(|one| !all.iter().any(|other| after(other, one)));
        let mut ends: Vec<_> = ends.map(|one| Arc::clone(one)).collect();
        if ends.is_empty() {
            // Only when someone lies.
            ends = all.into_iter().cloned().collect();
        }
        ends.sort_by_cached_key(|entry| Reverse(rank(entry)));
        let mut ends = ends.into_iter();
        let won = ends.next()?;
        let content = won.change.content.get();
        let others = ends.filter(|one| one.change.content.get() != content);
        Some(Item {
            others: others.collect(),
            won: Arc::clone(&won),
        })
    }

    /// Whether the machine of the first change knew the second one when it made it. Nobody can have
    /// seen a change that there isn't yet. Otherwise a hacked machine could say so, and nobody could
    /// change that item any more. Only a split takes changes away that others have seen.
    pub fn knew(&self, later: &Entry, entry: &Entry) -> bool {
        let machine = &entry.change.machine;
        let is_true = || {
            let seen = later.change.seen.get(machine).copied().unwrap_or(0);
            self.is_split(machine) || seen <= self.entries(machine).len() as u64
        };
        later.knew(entry) && (later.change.machine == *machine || is_true())
    }

    /// Every setting, as it follows from the changes that count.
    pub fn items(&self) -> impl Iterator<Item = (&String, Item)> {
        let items = self.last.iter();
        items.filter_map(|(name, all)| Some((name, self.item_of(all.values())?)))
    }

    /// What another machine doesn't have yet, in an order in which it can take it. At most so many
    /// bytes, and whether there is more. Nothing about the machines in `full`.
    pub fn missing(
        &self,
        other: &Offer,
        full: &BTreeSet<String>,
        room: usize,
    ) -> (Vec<Signed>, bool) {
        let place = |id: &String| self.order.iter().position(|one| one == id);
        let mut wanted: Vec<&Signed> = Vec::new();
        // First who is there. Nothing of a machine can be taken before it was added.
        let adds = self.adds.iter().filter(|((target, by), add)| {
            let there = other.added.get(target).and_then(|there| there.get(by));
            let is_new = there.is_none_or(|there| *there > first(add));
            is_new && !full.contains(target) && !full.contains(by)
        });
        let mut adds: Vec<_> = adds.collect();
        adds.sort_by_key(|((target, by), _)| (place(by), place(target)));
        // The first change of the group comes before those, when nothing is there at all.
        if other.have.is_empty() && other.added.is_empty() {
            let first = self
                .order
                .first()
                .and_then(|first| self.entries(first).first());
            wanted.extend(first.map(|first| &first.signed));
        }
        wanted.extend(adds.into_iter().map(|(_, add)| &add.signed));
        // Then who was removed, so that nobody is believed longer than necessary.
        let removals = self.removals.iter().filter(|(target, removal)| {
            let there = other.removed.get(*target);
            let is_new = there.is_none_or(|there| *there > leaves(removal, target));
            is_new && !full.contains(*target) && !full.contains(&removal.change.machine)
        });
        wanted.extend(removals.map(|(_, removal)| &removal.signed));
        for machine in self.order.iter().filter(|id| !full.contains(*id)) {
            let chain = &self.chains[machine];
            let points = other.have.get(machine).map_or(&[][..], Vec::as_slice);
            let number = points.first().map_or(0, |(number, _)| *number);
            let split = other.splits.get(machine).copied();
            let own = |number: u64| {
                chain
                    .entries
                    .get(usize::try_from(number).ok()?.checked_sub(1)?)
            };
            let fits = |(number, print): &&(u64, String)| {
                own(*number).is_some_and(|own| own.print == *print)
            };
            let parted = points
                .iter()
                .any(|(number, print)| own(*number).is_some_and(|own| own.print != *print));
            // With two histories, what follows the last common change shows where they part.
            let start = if parted || number <= chain.len() {
                points
                    .iter()
                    .find(fits)
                    .map_or(0, |(number, _)| *number as usize)
            } else {
                chain.entries.len()
            };
            // What the other one knows to be worthless is not wanted, unless it is about to find
            // out that the histories part earlier.
            let end = split
                .filter(|_| !parted)
                .map_or(usize::MAX, |split| (split as usize).saturating_sub(1));
            let end = end.min(chain.entries.len());
            wanted.extend(
                chain.entries[start.min(end)..end]
                    .iter()
                    .map(|one| &one.signed),
            );
            // The proof comes right after what is before it.
            if let Some(proof) = &chain.split
                && (parted || split.is_none_or(|split| split > chain.len() + 1))
            {
                wanted.extend(proof.iter().map(|one| &one.signed));
            }
        }
        let mut used = 0;
        let mut given = Vec::new();
        for signed in wanted {
            used += signed.size();
            if used > room && !given.is_empty() {
                return (given, true);
            }
            given.push(signed.clone());
        }
        (given, false)
    }
}

fn note_last(last: &mut BTreeMap<String, BTreeMap<String, Arc<Entry>>>, entry: &Arc<Entry>) {
    let change = &entry.change;
    // Removals are kept for themselves, and a name stays readable after one.
    if change.item.starts_with(MACHINE) && is_removal(&change.content) {
        return;
    }
    let item = last.entry(change.item.clone()).or_default();
    item.insert(change.machine.clone(), Arc::clone(entry));
}

/// Who wins a clash: the larger one. Nobody can know the other changes from one alone, so that
/// every machine finds the same.
fn rank(entry: &Entry) -> (u8, i64, String) {
    let change = &entry.change;
    let strict = if change.item.starts_with(ACCESS) {
        2 - level_of(&change.content) as u8
    } else {
        0
    };
    (strict, change.at, change.machine.clone())
}

pub fn machine_item(machine: &str) -> String {
    format!("{MACHINE}{machine}")
}

pub fn removal() -> Value {
    json!({ "removed": true })
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::SigningKey;
    use serde_json::value::to_raw_value;

    use super::super::change::id_of;
    use super::*;

    /// A machine in memory, with its own copy.
    #[derive(Clone)]
    struct Machine {
        key: SigningKey,
        id: String,
        log: Log,
        clock: i64,
    }

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn raw(content: &Value) -> Box<RawValue> {
        to_raw_value(content).unwrap()
    }

    fn named(name: &str) -> Value {
        json!({ "name": name, "addresses": [] })
    }

    impl Machine {
        /// The first one of a group.
        fn first(seed: u8) -> Self {
            let key = key(seed);
            let id = id_of(&key);
            let first = Change {
                group: String::new(),
                machine: id.clone(),
                number: 1,
                previous: String::new(),
                seen: BTreeMap::new(),
                at: 1,
                item: machine_item(&id),
                content: raw(&named("first")),
            };
            let entry = Entry::sign(&key, first).unwrap();
            let mut log = Log::of(entry.print.clone());
            assert_eq!(log.take(Arc::new(entry)), Ok(Taken::New));
            Self {
                key,
                id,
                log,
                clock: 1,
            }
        }

        fn add(&mut self, seed: u8) -> Self {
            self.set(&machine_item(&id_of(&key(seed))), named("another"));
            self.with(seed)
        }

        /// One more machine, with what this one has.
        fn with(&self, seed: u8) -> Self {
            let key = key(seed);
            let (id, log) = (id_of(&key), self.log.clone());
            Self {
                key,
                id,
                log,
                clock: 1,
            }
        }

        fn next(&self, item: &str, content: Value) -> Entry {
            self.forge(item, content, |_| {})
        }

        /// The next change, with something else in it.
        fn forge(&self, item: &str, content: Value, change: impl Fn(&mut Change)) -> Entry {
            let entries = self.log.entries(&self.id);
            let mut next = Change {
                group: self.log.group.clone(),
                machine: self.id.clone(),
                number: entries.len() as u64 + 1,
                previous: entries
                    .last()
                    .map_or(String::new(), |last| last.print.clone()),
                seen: self.log.seen_by(&self.id),
                at: self.clock,
                item: item.to_owned(),
                content: raw(&content),
            };
            change(&mut next);
            Entry::sign(&self.key, next).unwrap()
        }

        fn set(&mut self, item: &str, content: Value) -> Entry {
            self.clock += 1;
            let entry = self.next(item, content);
            assert_eq!(self.log.take(Arc::new(entry.clone())), Ok(Taken::New));
            entry
        }

        /// Takes what the other one has, in pieces of this size.
        fn copy_from(&mut self, other: &Self, room: usize) {
            let mut known = Numbers::new();
            let mut full = BTreeSet::new();
            loop {
                let (given, more) = other.log.missing(&self.log.offer(&known), &full, room);
                let given = given
                    .into_iter()
                    .map(|signed| Arc::new(Entry::read(signed).unwrap()));
                let batch = self.log.take_all(given.collect());
                let moved =
                    !batch.new.is_empty() || batch.known != known || !batch.full.is_subset(&full);
                if !more {
                    return;
                }
                assert!(
                    moved,
                    "a piece that brings nothing would come again for ever"
                );
                known = batch.known;
                full.extend(batch.full);
            }
        }

        fn meet(&mut self, other: &mut Self) {
            self.copy_from(other, 1_000_000);
            other.copy_from(self, 1_000_000);
        }

        fn content(&self, item: &str) -> Value {
            let item = self.log.item(item);
            item.map_or(Value::Null, |item| parsed(&item.won))
        }

        fn level(&self, item: &str) -> Level {
            self.log
                .item(item)
                .map_or(Level::None, |item| level_of(item.content()))
        }

        /// It doesn't work after a split history.
        fn remove(&mut self, other: &Self) {
            let entry = self.next(&machine_item(&other.id), removal());
            let _ = self.log.take(Arc::new(entry));
        }

        /// What the database has: everything that is still good for something, in any order.
        fn saved(&self) -> Vec<Arc<Entry>> {
            let log = &self.log;
            let mut saved = BTreeMap::new();
            let chains = log.chains.values();
            let all = chains
                .flat_map(|chain| chain.entries.iter().chain(chain.split.iter().flatten()))
                .chain(log.adds.values())
                .chain(log.removals.values());
            for entry in all {
                saved.insert(entry.print.clone(), Arc::clone(entry));
            }
            saved.into_values().collect()
        }

        fn sees(&self, other: &Self) -> bool {
            self.log.is_member(&other.id)
        }
    }

    fn parsed(entry: &Entry) -> Value {
        serde_json::from_str(entry.change.content.get()).unwrap()
    }

    /// Everything that the app shows and that decides something.
    fn state(log: &Log) -> Value {
        let mut members: Vec<_> = log.members().collect();
        members.sort();
        let prints = |item: Item| {
            let others = item.others.iter().map(|one| one.print.clone());
            (item.won.print.clone(), others.collect::<Vec<_>>())
        };
        let items: BTreeMap<_, _> = log
            .items()
            .map(|(name, item)| (name, prints(item)))
            .collect();
        json!({ "offer": log.offer(&Numbers::new()), "members": members, "items": items })
    }

    fn same(machines: &[&Machine]) {
        for other in &machines[1..] {
            assert_eq!(state(&machines[0].log), state(&other.log));
        }
    }

    /// Everybody copies with everybody, and then all have the same.
    fn settle_all(machines: &mut [Machine]) {
        for _ in 0..6 {
            for at in 0..machines.len() {
                for other in 0..machines.len() {
                    let given = machines[other].clone();
                    machines[at].copy_from(&given, 1_000_000);
                }
            }
        }
        same(&machines.iter().collect::<Vec<_>>());
    }

    #[test]
    fn a_change_should_replace_what_it_knew_and_clash_with_what_it_did_not_know() {
        let mut a = Machine::first(1);
        let mut b = a.add(2);
        a.set("setting/theme", json!("dark"));
        a.meet(&mut b);
        // The clock of this one is far behind, but it knew the other change.
        b.set("setting/theme", json!("light"));
        a.meet(&mut b);
        assert_eq!(a.content("setting/theme"), json!("light"));

        a.clock = 100;
        a.set("setting/theme", json!("blue"));
        b.clock = 200;
        b.set("setting/theme", json!("red"));
        a.meet(&mut b);
        same(&[&a, &b]);
        let item = a.log.item("setting/theme").unwrap();
        assert_eq!(
            (parsed(&item.won), &item.won.change.machine),
            (json!("red"), &b.id)
        );
        let others: Vec<_> = item.others.iter().map(|one| parsed(one)).collect();
        assert_eq!(others, [json!("blue")]);
        // The next change settles it.
        a.set("setting/theme", json!("blue"));
        a.meet(&mut b);
        assert_eq!(b.content("setting/theme"), json!("blue"));
        assert!(b.log.item("setting/theme").unwrap().others.is_empty());
    }

    #[test]
    fn less_access_should_win_a_clash() {
        let mut a = Machine::first(1);
        let mut b = a.add(2);
        let item = format!("access/{}/{}", a.id, b.id);
        a.set(&item, json!({ "level": "ask" }));
        b.clock = 500;
        b.set(&item, json!({ "level": "allow" }));
        a.meet(&mut b);
        assert_eq!(b.level(&item), Level::Ask);
        a.set(&item, json!({ "level": "allow" }));
        b.set(&item, Value::Null);
        a.meet(&mut b);
        assert_eq!(a.level(&item), Level::None);
        same(&[&a, &b]);
        assert_eq!(
            level_of(&raw(&json!({ "level": "everything" }))),
            Level::None
        );
    }

    #[test]
    fn settings_of_a_removed_machine_should_count_up_to_its_removal() {
        let mut a = Machine::first(1);
        let mut b = a.add(2);
        let mut c = a.add(3);
        c.set("setting/theme", json!("dark"));
        a.meet(&mut c);
        b.copy_from(&a, 1_000_000);
        a.remove(&c);
        // It doesn't know yet, and another machine takes its changes.
        c.set("setting/theme", json!("red"));
        let d = c.add(4);
        b.copy_from(&c, 1_000_000);
        assert!(b.sees(&c) && b.sees(&d));
        a.meet(&mut b);
        same(&[&a, &b]);
        assert_eq!(a.content("setting/theme"), json!("dark"));
        assert!(a.sees(&b) && !a.sees(&c) && !a.sees(&d));
        assert_eq!(a.log.removed_by(&c.id), Some(a.id.as_str()));
        // A removed key can't come back.
        b.set(&machine_item(&c.id), named("again"));
        assert!(!b.sees(&c));
        // Someone leaves. What it did before still counts.
        b.set("setting/theme", json!("light"));
        let leaves = b.clone();
        b.remove(&leaves);
        a.copy_from(&b, 1_000_000);
        assert!(!a.sees(&b));
        assert_eq!(a.content("setting/theme"), json!("light"));
    }

    #[test]
    fn nothing_should_bring_a_removed_machine_back() {
        // A machine of which nobody knew that it was hacked removes the others. It can do that. But
        // it stays out itself, whatever it signs later.
        let mut stolen = Machine::first(1);
        let mut b = stolen.add(2);
        let mut c = stolen.add(3);
        b.copy_from(&stolen, 1_000_000);
        b.remove(&stolen);
        b.set("setting/after", json!("made after the removal"));
        // This one was off, and only hears the thief.
        stolen.remove(&b);
        c.copy_from(&stolen, 1_000_000);
        b.meet(&mut c);
        same(&[&b, &c]);
        assert!(!b.sees(&stolen) && !b.sees(&b));

        // S removes K. Then an old folder of S comes back, or another one removes S and says that
        // it knew little of it.
        for restored in [true, false] {
            let mut a = Machine::first(1);
            let mut s = a.add(2);
            let mut h = a.add(3);
            let k = a.add(4);
            s.copy_from(&a, 1_000_000);
            s.set("setting/s", json!(1));
            h.copy_from(&s, 1_000_000);
            let mut old = s.clone();
            s.remove(&k);
            a.copy_from(&s, 1_000_000);
            assert!(!a.sees(&k));
            if restored {
                old.set("setting/s", json!(2));
                a.copy_from(&old, 1_000_000);
                assert!(a.log.is_split(&s.id));
            } else {
                h.remove(&s);
                a.copy_from(&h, 1_000_000);
                assert!(!a.sees(&s));
            }
            assert!(!a.sees(&k));
            settle_all(&mut [a, h, s, old]);
        }
    }

    #[test]
    fn another_first_change_of_the_group_should_change_nothing() {
        let mut first = Machine::first(1);
        let mut a = first.add(2);
        a.set("setting/theme", json!("dark"));
        let before = state(&a.log);
        for item in ["setting/x".to_owned(), machine_item(&first.id)] {
            let other = first.forge(&item, named("other"), |change| {
                change.number = 1;
                change.previous.clear();
                change.seen.clear();
            });
            assert!(a.log.take(Arc::new(other)).is_err());
            assert_eq!(state(&a.log), before);
        }
        a.set("setting/theme", json!("light"));
    }

    #[test]
    fn a_split_history_should_be_found_where_it_begins() {
        // Each side first sees two different later splits of the same number.
        let mut a = Machine::first(1);
        let mut h = a.add(2);
        let mut c = a.add(3);
        h.set("setting/base", json!(0));
        let sides = ["one", "two"].map(|theme| {
            let mut one = h.clone();
            one.set("setting/theme", json!(theme));
            let mut other = one.clone();
            one.set("setting/z", json!(format!("{theme} 1")));
            other.set("setting/z", json!(format!("{theme} 2")));
            [one, other]
        });
        for (machine, side) in [&mut a, &mut c].into_iter().zip(&sides) {
            for one in side {
                machine.copy_from(one, 1_000_000);
            }
            assert!(machine.log.is_split(&h.id));
        }
        let mut machines = [a, c];
        settle_all(&mut machines);
        assert_eq!(machines[0].content("setting/theme"), Value::Null);
        assert_eq!(machines[0].content("setting/base"), json!(0));
    }

    /// Only honest programs: an old folder comes back, from before it invited someone.
    #[test]
    fn an_old_folder_should_not_part_the_others() {
        let mut a = Machine::first(1);
        let mut b = a.add(2);
        let mut c = a.add(3);
        b.set("setting/b", json!(1));
        c.copy_from(&b, 1_000_000);
        let mut old = b.clone();
        let mut x = b.add(4);
        x.set("setting/x", json!("made by x"));
        a.copy_from(&x, 1_000_000);
        a.set("setting/a", json!("after x"));
        old.clock = 50;
        old.set("setting/b", json!(2));
        c.copy_from(&old, 1_000_000);

        let mut machines = [a, old, c, x];
        settle_all(&mut machines);
        machines[0].set("setting/later", json!(1));
        settle_all(&mut machines);
        let [a, old, c, x] = machines;
        for one in [&a, &c] {
            assert!(one.sees(&x) && one.log.is_split(&old.id));
            assert_eq!(one.content("setting/a"), json!("after x"));
            assert_eq!(one.content("setting/x"), json!("made by x"));
            assert_eq!(one.content("setting/later"), json!(1));
        }
        // To remove it, another machine first has to stand for the one that it invited.
        assert_eq!(a.log.only_added_by(&old.id, &a.id), [x.id]);
    }

    #[test]
    fn more_machines_than_a_group_can_have_should_not_part_the_others() {
        let mut a = Machine::first(1);
        let mut h = a.add(2);
        let mut c = a.add(3);
        let fakes: Vec<_> = (10..100).map(|seed| h.add(seed)).collect();
        a.copy_from(&h, 1_000_000);
        c.copy_from(&h, 1_000_000);
        assert_eq!(a.log.count(), MAX_MACHINES);
        let firsts = fakes.iter().enumerate().map(|(i, fake)| {
            let fake = h.with(fake.key.to_bytes()[0]);
            Arc::new(fake.next("setting/f", json!(i)))
        });
        let firsts: Vec<_> = firsts.collect();
        a.log.take_all(firsts.clone());
        c.log.take_all(firsts.into_iter().rev().collect());
        a.set("setting/a", json!("from a"));
        c.set("setting/c", json!("from c"));
        let mut machines = [a, c];
        settle_all(&mut machines);
        assert_eq!(machines[0].content("setting/c"), json!("from c"));
        assert_eq!(machines[1].content("setting/a"), json!("from a"));
    }

    #[test]
    fn a_proof_should_not_come_after_something_that_needs_it() {
        for swap in [false, true] {
            let mut a = Machine::first(1);
            let mut h = a.add(2);
            let mut c = a.add(3);
            h.set("setting/0", json!(0));
            let (mut long, mut short) = (h.clone(), h.clone());
            for i in 0..5 {
                long.set("setting/h", json!(i));
            }
            short.set("setting/h", json!("other"));
            a.copy_from(if swap { &short } else { &long }, 1_000_000);
            // An honest machine with more than one piece to say.
            for i in 0..30 {
                let item = format!("setting/large-{i}");
                a.set(&item, json!("x".repeat(60_000)));
            }
            a.copy_from(if swap { &long } else { &short }, 1_000_000);
            c.copy_from(&short, 1_000_000);
            let mut machines = [a, c];
            settle_all(&mut machines);
            assert!(machines[1].content("setting/large-29").is_string());
        }
    }

    #[test]
    fn only_a_machine_itself_should_say_where_it_is() {
        let at = |port: u16| {
            let address = format!("http://127.0.0.1:{port}");
            json!({ "name": "homelab", "addresses": [address] })
        };
        let port = |machine: &Machine, other: &Machine| {
            let placed = machine.log.about(&other.id).1;
            placed.map_or(String::new(), |one| parsed(&one)["addresses"].to_string())
        };
        let mut a = Machine::first(1);
        let mut h = a.add(2);
        a.set(&machine_item(&id_of(&key(3))), at(3000));
        let mut v = a.with(3);
        // Until it says something itself, the one that added it does.
        assert!(port(&h, &v).is_empty() && port(&a, &v).contains("3000"));
        v.set(&machine_item(&v.id.clone()), at(3001));
        h.copy_from(&v, 1_000_000);
        let card = h.forge(&machine_item(&v.id), at(6666), |change| {
            change.at = i64::MAX
        });
        a.copy_from(&v, 1_000_000);
        v.log.take(Arc::new(card.clone())).unwrap();
        a.log.take(Arc::new(card)).unwrap();
        assert!(port(&v, &v).contains("3001") && port(&a, &v).contains("3001"));
        // A name from the far future can be changed back.
        v.set(&machine_item(&v.id.clone()), named("my name"));
        let name = v.log.about(&v.id).0.unwrap();
        assert_eq!(parsed(&name)["name"], "my name");
    }

    /// One machine of the group can't keep the others busy.
    #[test]
    fn many_changes_about_machines_should_be_taken_fast() {
        for is_removal in [false, true] {
            let mut a = Machine::first(1);
            let h = a.add(2);
            let mut previous = String::new();
            let entries = (0..1000).map(|i| {
                let item = format!("machine/{i:064}");
                let content = if is_removal { removal() } else { named("x") };
                let entry = h.forge(&item, content, |change| {
                    change.number = i + 1;
                    change.previous.clone_from(&previous);
                });
                previous = entry.print.clone();
                Arc::new(entry)
            });
            let entries: Vec<_> = entries.collect();
            let start = std::time::Instant::now();
            a.log.take_all(entries);
            let time = start.elapsed();
            assert!(time.as_millis() < 1000, "1000 changes took {time:?}");
        }
    }

    #[test]
    fn wrong_changes_should_be_refused() {
        let mut a = Machine::first(1);
        let b = a.add(2);
        let mut log = a.log.clone();
        let good = a.next("setting/theme", json!("dark"));

        let mut wrong = good.signed.clone();
        wrong.body = wrong.body.replace("dark", "dork");
        assert!(Entry::read(wrong).is_err());
        // Signed by another machine in its name.
        assert!(
            Entry::read(super::super::change::sign(
                &b.key,
                "ade-change-1\n",
                good.signed.body.clone()
            ))
            .is_err()
        );
        // A signature for another purpose.
        assert!(
            Entry::read(super::super::change::sign(
                &a.key,
                "ade-request-1\n",
                good.signed.body.clone()
            ))
            .is_err()
        );

        let with = |change: &dyn Fn(&mut Change)| {
            let mut wrong = good.change.clone();
            change(&mut wrong);
            Entry::sign(&a.key, wrong).unwrap()
        };
        let mut take = |entry| log.take(Arc::new(entry));
        assert_eq!(
            take(with(&|c| c.group = "0".repeat(64))),
            Err(Refused::OtherGroup)
        );
        assert_eq!(
            take(with(&|c| c.group = String::new())),
            Err(Refused::OtherGroup)
        );
        assert_eq!(take(with(&|c| c.number += 1)), Err(Refused::Gap));
        assert_eq!(
            take(with(&|c| c.previous = "0".repeat(64))),
            Err(Refused::Broken)
        );
        let stranger = Machine {
            log: a.log.clone(),
            ..Machine::first(9)
        };
        let first = stranger.next("setting/theme", json!("red"));
        assert_eq!(take(first), Err(Refused::Stranger));
        assert_eq!(
            take((*Machine::first(9).log.entries(&stranger.id)[0]).clone()),
            Err(Refused::OtherGroup)
        );
        assert_eq!(take(good.clone()), Ok(Taken::New));
        assert_eq!(take(good.clone()), Ok(Taken::Known));
        for item in ["", "a b", "a\nb", &"a".repeat(201)] {
            let mut wrong = good.change.clone();
            wrong.item = item.to_owned();
            assert!(Entry::sign(&a.key, wrong).is_err(), "{item:?}");
        }
        let mut large = good.change.clone();
        large.content = raw(&json!("a".repeat(64 * 1024)));
        assert!(Entry::sign(&a.key, large).is_err());
        let mut large = good.change.clone();
        large.item = machine_item(&b.id);
        large.content = raw(&named(&"a".repeat(4 * 1024)));
        assert!(Entry::sign(&a.key, large).is_err());
    }

    #[test]
    fn a_split_history_should_end_in_the_same_state_everywhere() {
        let mut a = Machine::first(1);
        let mut b = a.add(2);
        let mut c = a.add(3);
        b.set("setting/one", json!(1));
        let mut copy = b.clone();
        b.set("setting/one", json!(2));
        b.set("setting/one", json!(3));
        copy.set("setting/one", json!(20));
        a.copy_from(&b, 1_000_000);
        c.copy_from(&copy, 1_000_000);
        assert_eq!(
            (a.content("setting/one"), c.content("setting/one")),
            (json!(3), json!(20))
        );
        a.meet(&mut c);
        a.meet(&mut c);
        same(&[&a, &c]);
        let splits = a.log.offer(&Numbers::new()).splits;
        assert_eq!(splits, BTreeMap::from([(b.id.clone(), 2)]));
        assert_eq!(a.content("setting/one"), json!(1));
        // It hears about it, and what it does now doesn't count.
        b.meet(&mut a);
        same(&[&a, &b]);
    }

    /// Numbers that are the same in every run.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, count: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) as usize) % count
        }
    }

    #[test]
    fn machines_should_agree_after_changes_in_any_order() {
        for seed in 0..60 {
            let mut dice = Dice(seed);
            let mut first = Machine::first(1);
            let mut second = first.add(2);
            let third = first.add(3);
            let fourth = second.add(4);
            let mut machines = [first, second, third, fourth];
            for step in 0..120 {
                let at = dice.roll(4);
                match dice.roll(12) {
                    0..=5 => {
                        let other = dice.roll(4);
                        if other != at {
                            let given = machines[other].clone();
                            // Small pieces, so that the order counts.
                            machines[at].copy_from(&given, 2_000);
                        }
                    }
                    6 if step > 60 && dice.roll(4) == 0 => {
                        let other = machines[dice.roll(4)].clone();
                        machines[at].remove(&other);
                    }
                    7 => {
                        // An old copy of the folder comes back.
                        if seed % 4 == 0 && dice.roll(20) == 0 {
                            let given = machines[dice.roll(4)].clone();
                            machines[at].log = Log { ..given.log };
                        }
                    }
                    8 => {
                        let level = ["none", "ask", "allow"][dice.roll(3)];
                        let (to, from) = (&machines[dice.roll(2)].id, &machines[2].id);
                        let item = format!("access/{to}/{from}");
                        machines[at].clock = dice.roll(50) as i64;
                        let entry = machines[at].next(&item, json!({ "level": level }));
                        let _ = machines[at].log.take(Arc::new(entry));
                    }
                    _ => {
                        let item = format!("setting/{}", dice.roll(3));
                        machines[at].clock = dice.roll(50) as i64;
                        let entry = machines[at].next(&item, json!(step));
                        let _ = machines[at].log.take(Arc::new(entry));
                    }
                }
            }
            for _ in 0..4 {
                for at in 0..4 {
                    for other in 0..4 {
                        let given = machines[other].clone();
                        machines[at].copy_from(&given, 50_000);
                    }
                }
            }
            let all: Vec<_> = machines.iter().collect();
            same(&all);
        }
    }

    /// Three honest machines, and one that is hacked: it has several histories, says to have known
    /// what it likes, and removes others.
    #[test]
    fn honest_machines_should_agree_whatever_another_one_signs() {
        for seed in 0..400 {
            let mut dice = Dice(seed * 7919 + 1);
            let mut a = Machine::first(1);
            let h = a.add(2);
            let c = a.add(3);
            let d = a.add(4);
            let mut honest = [a, c, d];
            let mut hacked = vec![h];
            for step in 0..80 {
                let at = dice.roll(3);
                let bad = dice.roll(hacked.len());
                let item = format!("setting/{}", dice.roll(3));
                let taken = match dice.roll(11) {
                    0..=2 => {
                        let given = honest[dice.roll(3)].clone();
                        honest[at].copy_from(&given, 3_000);
                        continue;
                    }
                    3 => {
                        honest[at].copy_from(&hacked[bad].clone(), 3_000);
                        continue;
                    }
                    4 => {
                        hacked[bad].copy_from(&honest[at].clone(), 3_000);
                        continue;
                    }
                    5 if hacked.len() < 4 => {
                        hacked.push(hacked[bad].clone());
                        continue;
                    }
                    6 if dice.roll(6) == 0 => {
                        let other = &honest[dice.roll(3)].id;
                        let id = [&hacked[0].id, other][dice.roll(2)].clone();
                        let entry = honest[at].next(&machine_item(&id), removal());
                        honest[at].log.take(Arc::new(entry))
                    }
                    7 if dice.roll(4) == 0 => {
                        let other = machine_item(&honest[at].id);
                        let content = [removal(), named("owned")][dice.roll(2)].clone();
                        let more = dice.roll(100) as u64;
                        let id = honest[dice.roll(3)].id.clone();
                        let entry = hacked[bad].forge(&other, content, |change| {
                            *change.seen.entry(id.clone()).or_default() += more;
                        });
                        hacked[bad].log.take(Arc::new(entry))
                    }
                    8 => {
                        let time = dice.roll(99) as i64;
                        let entry =
                            hacked[bad].forge(&item, json!(step), |change| change.at = time);
                        hacked[bad].log.take(Arc::new(entry))
                    }
                    _ => {
                        honest[at].clock = dice.roll(50) as i64;
                        let entry = honest[at].next(&item, json!(step));
                        honest[at].log.take(Arc::new(entry))
                    }
                };
                drop(taken);
            }
            settle_all(&mut honest);
            // And what each one saved brings back the same, in any order.
            let saved = honest[0].saved();
            let mut log = Log::of(honest[0].log.group.clone());
            log.take_all(saved);
            assert_eq!(state(&log), state(&honest[0].log), "seed {seed}");
        }
    }

    #[test]
    fn a_long_history_should_be_read_fast() {
        let mut a = Machine::first(1);
        let b = a.add(2);
        for i in 0..500 {
            a.set(&format!("setting/{}", i % 100), json!(i));
        }
        let mut b = b;
        let start = std::time::Instant::now();
        b.copy_from(&a, 1_000_000);
        same(&[&a, &b]);
        println!("500 changes: {:?}", start.elapsed());
    }

    fn card_of(log: &Log, id: &str) -> [Option<String>; 2] {
        let (name, place) = log.about(id);
        [name, place].map(|one| one.map(|one| one.print.clone()))
    }

    /// A setting that nobody can change any more, also after the hacked machine was removed.
    #[test]
    fn a_setting_should_be_changeable_after_a_lie() {
        let mut a = Machine::first(1);
        let mut h = a.add(2);
        let mut b = a.add(3);
        b.set("setting/b", json!(0));
        a.meet(&mut b);
        h.copy_from(&a, 1_000_000);
        let ids = [a.id.clone(), b.id.clone()];
        let pinned = h.forge("setting/theme", json!("pinned"), |change| {
            change.at = i64::MAX;
            for id in &ids {
                change.seen.insert(id.clone(), MAX_CHANGES);
            }
        });
        a.log.take(Arc::new(pinned)).unwrap();
        a.meet(&mut b);
        a.clock = 1_000_000;
        a.set("setting/theme", json!("mine"));
        assert_eq!(a.content("setting/theme"), json!("mine"));
        a.remove(&h);
        assert!(!a.sees(&h));
        a.set("setting/theme", json!("mine again"));
        b.copy_from(&a, 1_000_000);
        b.clock = 2_000_000;
        b.set("setting/theme", json!("mine, too"));
        assert_eq!(b.content("setting/theme"), json!("mine, too"));
    }

    /// Someone that nobody removed and that isn't in the group says anything it likes.
    #[test]
    fn a_removed_machine_should_only_accuse_the_one_that_removed_it() {
        let mut a = Machine::first(1);
        let mut h = a.add(2);
        let at_removal = h.clone();
        let fake = h.add(9);
        a.copy_from(&h, 1_000_000);
        let mut c = a.clone();
        let mut b = at_removal;
        (b.key, b.id) = (key(1), id_of(&key(1)));
        b.remove(&h);
        c.copy_from(&b, 1_000_000);
        assert!(!c.sees(&fake) && c.log.knows(&fake.id));
        let content = json!({ "removed": true, "x": "y".repeat(60_000) });
        let entry = fake.next("setting/x", content);
        assert_eq!(c.log.accused_by(&fake.id, &[Arc::new(entry)]), None);
        // H was removed by the first one, and may say that it was the other way round.
        let says = |machine: &Machine, target: &Machine| {
            vec![Arc::new(machine.next(&machine_item(&target.id), removal()))]
        };
        let accused =
            |one: &Machine, target: &Machine| c.log.accused_by(&one.id, &says(one, target));
        assert_eq!(accused(&h, &a), Some(a.id.clone()));
        assert_eq!(accused(&fake, &a), None);
        assert_eq!(accused(&h, &fake), None);
        assert_eq!(c.log.accused_by(&h.id, &says(&a, &h)), None);
    }

    /// Adds are kept outside of the chains, and count for no limit.
    #[test]
    fn who_was_added_should_stay_in_the_limit() {
        let mut a = Machine::first(1);
        let mut h = a.add(2);
        let mut fakes: Vec<_> = (10..45).map(|seed| h.add(seed)).collect();
        a.copy_from(&h, 1_000_000);
        let ids: Vec<_> = fakes.iter().map(|fake| fake.id.clone()).collect();
        for fake in &mut fakes {
            let adds = ids
                .iter()
                .filter(|id| **id != fake.id)
                .enumerate()
                .map(|(i, id)| {
                    let change = Change {
                        group: a.log.group.clone(),
                        machine: fake.id.clone(),
                        number: 1_000 + i as u64,
                        previous: String::new(),
                        seen: BTreeMap::new(),
                        at: 1,
                        item: machine_item(id),
                        content: raw(&named("x")),
                    };
                    let mut body = serde_json::to_string(&change).unwrap();
                    let large = body.clone() + &" ".repeat(10 * 1024);
                    let sign = |body| super::super::change::sign(&fake.key, "ade-change-1\n", body);
                    assert!(Entry::read(sign(large)).is_err());
                    body.push_str(&" ".repeat(9_000));
                    Arc::new(Entry::read(sign(body)).unwrap())
                });
            let adds: Vec<_> = adds.collect();
            a.log.take_all(adds);
        }
        let chains: usize = a.log.chains.values().map(|chain| chain.bytes).sum();
        let all: usize = a.saved().iter().map(|one| one.size()).sum();
        assert!(
            all - chains < 64 * 64 * 10 * 1024,
            "{chains} bytes counted, {all} kept"
        );
    }

    /// Two adds with one number, and each side keeps the one that it saw first.
    #[test]
    fn two_adds_with_one_number_should_end_the_same() {
        let mut a = Machine::first(1);
        let h = a.add(2);
        let mut c = a.add(3);
        let x = machine_item(&id_of(&key(9)));
        let [one, other] = ["one", "two"].map(|name| Arc::new(h.next(&x, named(name))));
        for (machine, order) in [(&mut a, [&one, &other]), (&mut c, [&other, &one])] {
            for entry in order {
                let _ = machine.log.take(Arc::clone(entry));
            }
        }
        let mut both = [a, c];
        settle_all(&mut both);
        let id = id_of(&key(9));
        assert_eq!(card_of(&both[0].log, &id), card_of(&both[1].log, &id));
    }

    /// Everything that a hacked machine with made-up friends can think of, and the three honest ones
    /// still have to agree, also after a restart.
    #[test]
    fn a_hacked_machine_with_made_up_friends_should_not_part_the_others() {
        let (mut parted, mut stuck, mut restart, mut cards) = (0, 0, 0, 0);
        let mut first = None;
        let runs = std::env::var("RUNS").map_or(300, |runs| runs.parse().unwrap());
        for seed in 0..runs {
            let mut dice = Dice(seed * 104_729 + 5);
            let mut a = Machine::first(1);
            let h = a.add(2);
            let c = a.add(3);
            let d = a.add(4);
            let mut honest = [a, c, d];
            let mut bad = vec![h.clone()];
            let ids: Vec<String> = [1, 2, 3, 4, 20, 21, 22]
                .map(|seed| id_of(&key(seed)))
                .into();
            for seed in [20, 21, 22] {
                bad.push(h.with(seed));
            }
            for step in 0..70 {
                let at = dice.roll(3);
                match dice.roll(8) {
                    0 | 1 => {
                        let given = honest[dice.roll(3)].clone();
                        honest[at].copy_from(&given, 3_000);
                    }
                    2 => {
                        honest[at].clock = dice.roll(50) as i64;
                        let item = format!("setting/{}", dice.roll(3));
                        let entry = honest[at].next(&item, json!(step));
                        let _ = honest[at].log.take(Arc::new(entry));
                    }
                    3 if dice.roll(8) == 0 => {
                        let id = ids[dice.roll(7)].clone();
                        for other in honest[at].log.only_added_by(&id, &honest[at].id) {
                            let entry = honest[at].next(&machine_item(&other), named("kept"));
                            let _ = honest[at].log.take(Arc::new(entry));
                        }
                        let entry = honest[at].next(&machine_item(&id), removal());
                        let _ = honest[at].log.take(Arc::new(entry));
                    }
                    _ => {
                        let from = dice.roll(4);
                        let known = honest[dice.roll(3)].log.clone();
                        bad[from].log = known;
                        let item = match dice.roll(3) {
                            0 => format!("setting/{}", dice.roll(3)),
                            _ => machine_item(&ids[dice.roll(7)]),
                        };
                        let content = match dice.roll(3) {
                            0 => removal(),
                            _ => named(&format!("bad {step}")),
                        };
                        let number = dice.roll(5) as u64;
                        let is_broken = dice.roll(3) == 0;
                        let time = dice.roll(99) as i64;
                        let lies: Vec<_> = (0..3)
                            .map(|_| (dice.roll(7), dice.roll(9) as u64))
                            .collect();
                        let own = bad[from].id.clone();
                        let is_next = dice.roll(2) == 0;
                        let entry = bad[from].forge(&item, content, |change| {
                            change.at = time;
                            if !is_next {
                                change.number = number + 1;
                                if change.number == 1 {
                                    change.previous.clear();
                                }
                            }
                            if is_broken {
                                change.previous = "0".repeat(64);
                            }
                            for (id, number) in &lies {
                                if ids[*id] != own {
                                    change.seen.insert(ids[*id].clone(), *number);
                                }
                            }
                        });
                        honest[at].log.take_all(vec![Arc::new(entry)]);
                    }
                }
            }
            for _ in 0..6 {
                for at in 0..3 {
                    for other in 0..3 {
                        let given = honest[other].clone();
                        honest[at].copy_from(&given, 1_000_000);
                    }
                }
            }
            let states = honest.each_ref().map(|one| state(&one.log));
            if states[0] != states[1] || states[0] != states[2] {
                parted += 1;
                first.get_or_insert(seed);
            } else if ids.iter().any(|id| {
                let all = honest.each_ref().map(|one| card_of(&one.log, id));
                all[0] != all[1] || all[0] != all[2]
            }) {
                cards += 1;
            }
            let full = BTreeSet::new();
            let offer = honest[1].log.offer(&Numbers::new());
            stuck += usize::from(!honest[0].log.missing(&offer, &full, 1_000_000).0.is_empty());
            let mut log = Log::of(honest[0].log.group.clone());
            log.take_all(honest[0].saved());
            restart += usize::from(state(&log) != states[0]);
        }
        assert_eq!((parted, stuck, restart, cards), (0, 0, 0, 0), "{first:?}");
    }

    /// What `take_out` in mod.rs does, without its refusal.
    fn take_out(one: &mut Machine, other: &Machine) {
        for id in one.log.only_added_by(&other.id, &one.id) {
            let entry = one.next(&machine_item(&id), named("kept"));
            one.log.take(Arc::new(entry)).unwrap();
        }
        let entry = one.next(&machine_item(&other.id), removal());
        one.log.take(Arc::new(entry)).unwrap();
    }

    /// H invited X, X invited F, and F gave X another name. So two vouch for X, but only through H.
    /// After H was removed, its key signs another history, in which it never invited X.
    #[test]
    fn a_removed_machine_should_not_take_others_with_it() {
        for renamed in [false, true] {
            let mut a = Machine::first(1);
            let mut h = a.add(2);
            let mut c = a.add(3);
            h.copy_from(&a, 1_000_000);
            c.copy_from(&a, 1_000_000);
            let old = h.clone();
            let mut x = h.add(4);
            let mut f = x.add(5);
            if renamed {
                f.set(&machine_item(&x.id), named("the old laptop"));
            }
            a.copy_from(&f, 1_000_000);
            assert!(a.sees(&x) && a.sees(&f));
            take_out(&mut a, &h);
            assert!(a.sees(&x) && a.sees(&f) && !a.sees(&h));
            // C was off, and hears the thief first.
            let mut thief = old;
            thief.set("setting/x", json!("another history"));
            c.copy_from(&thief, 1_000_000);
            a.meet(&mut c);
            same(&[&a, &c]);
            assert!(a.sees(&x) && a.sees(&f), "renamed: {renamed}");
        }
    }

    /// Like `one_hacked_machine…` above, with more: real second histories, made-up machines that vouch for each
    /// other, small pieces, and a restart of an honest machine at any time. What each one counts
    /// has to be the same as what it would find from its database.
    #[test]
    fn histories_and_restarts_should_not_part_the_others() {
        let runs: u64 = std::env::var("RUNS").map_or(300, |runs| runs.parse().unwrap());
        let from: u64 = std::env::var("FROM").map_or(0, |from| from.parse().unwrap());
        let (mut parted, mut restarts, mut stuck) = (Vec::new(), Vec::new(), Vec::new());
        for seed in from..from + runs {
            let mut dice = Dice(seed * 15_485_863 + 11);
            let mut a = Machine::first(1);
            let h = a.add(2);
            let c = a.add(3);
            let d = a.add(4);
            let mut honest = [a, c, d];
            let keys = [1, 2, 3, 4, 20, 21, 22];
            let ids: Vec<String> = keys.map(|seed| id_of(&key(seed))).into();
            // Each has a copy of its own, so that its histories go on.
            let mut bad = vec![h.clone()];
            for seed in [20, 21, 22] {
                bad.push(h.with(seed));
            }
            for step in 0..90 {
                let at = dice.roll(3);
                match dice.roll(12) {
                    0..=2 => {
                        let given = honest[dice.roll(3)].clone();
                        honest[at].copy_from(&given, [4_000, 8_000, 1_000_000][dice.roll(3)]);
                    }
                    3 => {
                        honest[at].clock = dice.roll(50) as i64;
                        let entry =
                            honest[at].next(&format!("setting/{}", dice.roll(3)), json!(step));
                        let _ = honest[at].log.take_own(&Arc::new(entry));
                    }
                    4 if dice.roll(6) == 0 => {
                        let id = ids[dice.roll(7)].clone();
                        for other in honest[at].log.only_added_by(&id, &honest[at].id) {
                            let entry = honest[at].next(&machine_item(&other), named("kept"));
                            let _ = honest[at].log.take_own(&Arc::new(entry));
                        }
                        let entry = honest[at].next(&machine_item(&id), removal());
                        let _ = honest[at].log.take_own(&Arc::new(entry));
                    }
                    5 => {
                        let mut log = Log::of(honest[at].log.group.clone());
                        log.take_all(honest[at].saved());
                        let (before, after) = (state(&honest[at].log), state(&log));
                        // A change that was kept for what it says about a machine can find its place
                        // in the chain now, when the one before it came later. Nothing else differs.
                        let old = &honest[at].log.chains;
                        let longer = log.chains.iter().any(|(id, one)| one.len() > old[id].len());
                        let parts = ["members", "items"];
                        if parts.iter().any(|part| before[part] != after[part]) && !longer {
                            restarts.push((seed, step));
                        }
                        honest[at].log = log;
                    }
                    6 if bad.len() < 9 => {
                        let other = bad[dice.roll(bad.len())].clone();
                        bad.push(other);
                    }
                    7 => {
                        let from = dice.roll(bad.len());
                        bad[from].copy_from(&honest[at].clone(), 1_000_000);
                    }
                    8 | 9 => {
                        let from = dice.roll(bad.len());
                        honest[at].copy_from(&bad[from].clone(), 4_000);
                    }
                    _ => {
                        let from = dice.roll(bad.len());
                        let item = match dice.roll(3) {
                            0 => format!("setting/{}", dice.roll(3)),
                            _ => machine_item(&ids[dice.roll(7)]),
                        };
                        let content = match dice.roll(3) {
                            0 => removal(),
                            _ => named(&format!("bad {step}")),
                        };
                        let time = dice.roll(99) as i64;
                        let lie = (dice.roll(7), dice.roll(9) as u64);
                        let own = bad[from].id.clone();
                        let skips = dice.roll(4) == 0;
                        let entry = bad[from].forge(&item, content, |change| {
                            change.at = time;
                            if skips {
                                change.number += 1;
                            }
                            if ids[lie.0] != own {
                                let seen = change.seen.entry(ids[lie.0].clone()).or_default();
                                *seen = (*seen).max(lie.1);
                            }
                        });
                        let entry = Arc::new(entry);
                        let _ = bad[from].log.take(Arc::clone(&entry));
                        if dice.roll(2) == 0 {
                            honest[at].log.take_all(vec![entry]);
                        }
                    }
                }
            }
            for _ in 0..6 {
                for at in 0..3 {
                    for other in 0..3 {
                        let given = honest[other].clone();
                        honest[at].copy_from(&given, 1_000_000);
                    }
                }
            }
            let states = honest.each_ref().map(|one| state(&one.log));
            if states[0] != states[1] || states[0] != states[2] {
                parted.push(seed);
            }
            let offer = honest[1].log.offer(&Numbers::new());
            if !honest[0]
                .log
                .missing(&offer, &BTreeSet::new(), 1_000_000)
                .0
                .is_empty()
            {
                stuck.push(seed);
            }
        }
        assert!(
            parted.is_empty() && stuck.is_empty() && restarts.is_empty(),
            "parted {parted:?}, stuck {stuck:?}, restarts {restarts:?}"
        );
    }
}
