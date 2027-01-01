//! What this computer shows about the variables of all machines, and whom it believes about that.
//! `docs/server-variables.md` is the contract.
//!
//! Every member can sign a box for every machine. On the machine itself only some of them count, and
//! here it is the same: what the machine says about itself, what the user said on this computer, and
//! what machines said whose app may use this one.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};

use super::State;
use super::boxes::{VARIABLE, content_of, is_gone, parts};
use super::change::Entry;
use super::link::is_client;
use super::log::{is_removal, machine_item};
use crate::store::now_ms;

/// All changes of variables that are still here, by their item, in the order of each machine.
type Said<'a> = BTreeMap<&'a str, Vec<&'a Arc<Entry>>>;

/// A machine that is gone.
struct Removed<'a> {
    at: i64,
    by: &'a Arc<Entry>,
}

impl State {
    /// Everything that the app needs to show who has what, without a name: the boxes, and the machines
    /// that are gone and had some.
    pub(super) fn variables(&self) -> (Vec<Value>, Vec<Value>) {
        let mut said = Said::new();
        for entry in self.log.all() {
            if entry.change.item.starts_with(VARIABLE) {
                said.entry(&entry.change.item).or_default().push(entry);
            }
        }
        let mut boxes = Vec::new();
        let mut lost = BTreeMap::new();
        // To find one, it looks at the whole history.
        let mut removals = BTreeMap::new();
        for (item, entries) in &said {
            let Some((id, machine)) = parts(item).filter(|(_, machine)| self.log.knows(machine))
            else {
                continue;
            };
            let removed = removals
                .entry(machine)
                .or_insert_with(|| self.removed(machine));
            let (won, claimed) = if let Some(removed) = removed {
                let Some(last) = self.known_to(entries, machine, removed) else {
                    continue;
                };
                lost.insert(machine, removed.at);
                (Arc::clone(last), false)
            } else {
                let believed = |by: &str| by == machine || self.believes(by);
                let Some(won) = self.log.item_from(item, believed).map(|item| item.won) else {
                    continue;
                };
                let won = match is_gone(&won) {
                    false => Some(won),
                    true if won.change.machine == machine => None,
                    true => self.maybe_kept(entries, machine),
                };
                let Some(won) = won else {
                    continue;
                };
                (won, self.is_claimed(&said, id, machine))
            };
            let at = won.change.at.min(now_ms());
            // Who has a value can say that it is a new one. Only this computer is believed there.
            let since = match self.believes(&won.change.machine) {
                true => content_of(&won).and_then(|content| content.since),
                false => Some(0),
            };
            boxes.push(json!({
                "id": id,
                "machine": machine,
                "at": at,
                "since": since.map(|since| since.min(at)),
                "claimed": claimed,
            }));
        }
        let lost = lost
            .iter()
            .map(|(id, at)| json!({ "id": id, "name": self.card(id).0, "at": at }));
        (boxes, lost.collect())
    }

    /// The box that a client still has for all that is known here. It lets nobody in at first, so
    /// a `null` from here can change nothing there. It says it itself when it lost one.
    fn maybe_kept(&self, entries: &[&Arc<Entry>], machine: &str) -> Option<Arc<Entry>> {
        if machine == self.me.id || !is_client(&self.log, machine) {
            return None;
        }
        let counts = |by: &str| by == machine || self.believes(by);
        let own = |null: &&&Arc<Entry>| is_gone(null) && null.change.machine == machine;
        let is_lost = |one: &Arc<Entry>| entries.iter().filter(own).any(|n| self.log.knew(n, one));
        let boxes = entries.iter().filter(|entry| !is_gone(entry));
        let boxes = boxes.filter(|entry| counts(&entry.change.machine) && !is_lost(entry));
        boxes
            .max_by_key(|entry| entry.change.at)
            .map(|last| Arc::clone(last))
    }

    /// Whether what this machine says about others counts here.
    pub(super) fn believes(&self, machine: &str) -> bool {
        machine == self.me.id || self.may_control(machine)
    }

    /// Who removed it, and when. Anyone can sign a second removal, with another time.
    fn removed(&self, machine: &str) -> Option<Removed<'_>> {
        let counts = self.log.removal_of(machine)?;
        let item = machine_item(machine);
        let removals = self.log.all().filter(|entry| entry.change.item == item);
        let removals = removals.filter(|entry| is_removal(&entry.change.content));
        let removals = removals.chain([counts]);
        let by = removals.max_by_key(|entry| {
            let change = &entry.change;
            (self.believes(&change.machine), change.at)
        })?;
        let at = by.change.at.min(now_ms());
        Some(Removed { at, by })
    }

    /// The last box of a machine that is gone. What anyone says about it after the removal changes
    /// nothing, and neither does its own `null` before that. Only the user hides one. What was taken
    /// away from a client before that counts when the client said that it lost it.
    fn known_to<'a>(
        &self,
        entries: &[&'a Arc<Entry>],
        machine: &str,
        removed: &Removed<'_>,
    ) -> Option<&'a Arc<Entry>> {
        let client = is_client(&self.log, machine);
        let nulls = || entries.iter().filter(|entry| is_gone(entry));
        let is_done = |null: &Arc<Entry>| {
            let mut own = nulls().filter(|own| own.change.machine == machine);
            !client || self.log.knew(null, removed.by) || own.any(|own| self.log.knew(own, null))
        };
        let hidden = |one: &Arc<Entry>| {
            let mut nulls = nulls().filter(|entry| self.believes(&entry.change.machine));
            nulls.any(|null| !self.log.knew(one, null) && is_done(null))
        };
        let boxes = entries.iter().filter(|entry| !is_gone(entry));
        let known = boxes.filter(|entry| self.log.knew(removed.by, entry) && !hidden(entry));
        known.copied().max_by_key(|entry| entry.change.at)
    }

    /// Whether a machine only says itself that it has a variable. Everyone knows the ids, so a hacked
    /// one could say one of them and wait for the next value.
    fn is_claimed(&self, said: &Said<'_>, id: &str, machine: &str) -> bool {
        if machine == self.me.id {
            return false;
        }
        let item = format!("{VARIABLE}{id}/{machine}");
        let believed = || {
            let all = self.log.said(&item);
            all.filter(|(by, _)| *by != machine && self.believes(by))
                .map(|(_, entry)| entry)
        };
        let (gone, given): (Vec<_>, Vec<_>) = believed().partition(|entry| is_gone(entry));
        if !(gone.is_empty() && given.is_empty()) {
            // Whoever gave it has to know of every time that it was taken away.
            let counts = |one: &Arc<Entry>| gone.iter().all(|null| self.log.knew(one, null));
            return !given.into_iter().any(counts);
        }
        // The one that made a variable said it before anybody else did.
        let begins = format!("{VARIABLE}{id}/");
        let all = said.range(begins.as_str()..);
        let all = all.take_while(|(item, _)| item.starts_with(&begins));
        let mut first: BTreeMap<&str, &Arc<Entry>> = BTreeMap::new();
        for entry in all.flat_map(|(_, entries)| entries) {
            let known = first.entry(&entry.change.machine).or_insert(entry);
            if entry.change.number < known.change.number {
                *known = entry;
            }
        }
        let own = first.remove(machine);
        !own.is_none_or(|own| first.values().all(|entry| self.log.knew(entry, own)))
    }
}
