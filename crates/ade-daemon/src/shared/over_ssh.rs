//! Joining without an invitation. `docs/install.md` is the contract.
//!
//! `ssh` carries what two machines have to know of each other, so neither of them has to reach the
//! other one, and both trust the connection already. The new machine does its part on its data
//! folder, before its service runs.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::change::{Signed, id_of, sign, verify};
use super::link;
use super::log::{Log, Offer};
use super::{KEY_FILE, Shared, about, bad, check_card};
use crate::http::Failure;
use crate::store::Store;

const CARD: &str = "ade-card-1\n";
const PROOF: &str = "ade-proof-1\n";

/// What a machine says before it joins.
#[derive(Debug, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    name: String,
    group: String,
    /// Nobody else is in its group.
    alone: bool,
    /// The text that it was asked with.
    question: String,
}

impl Card {
    /// None when the machine with this id didn't sign it for this question.
    pub fn read(text: &str, question: &str) -> Option<Self> {
        let signed: Signed = serde_json::from_str(text).ok()?;
        let card: Self = serde_json::from_str(&signed.body).ok()?;
        let is_true = card.question == question && verify(&card.id, CARD, &signed).is_ok();
        is_true.then_some(card)
    }
}

/// What a machine says to show who it is.
#[derive(Serialize, Deserialize)]
struct Proof {
    id: String,
    /// The text that it was asked with.
    question: String,
}

/// Shows which machine has this data folder. None before its first start.
pub fn prove(data: &Path, question: String) -> Result<Option<Signed>> {
    let Some(key) = super::read_key(&data.join(KEY_FILE))? else {
        return Ok(None);
    };
    let proof = Proof {
        id: id_of(&key),
        question,
    };
    Ok(Some(sign(&key, PROOF, serde_json::to_string(&proof)?)))
}

/// The id of the machine that signed this. None when it isn't for this question.
pub fn proven(text: &str, question: &str) -> Option<String> {
    let signed: Signed = serde_json::from_str(text).ok()?;
    let proof: Proof = serde_json::from_str(&signed.body).ok()?;
    let is_true = proof.question == question && verify(&proof.id, PROOF, &signed).is_ok();
    is_true.then_some(proof.id)
}

/// What it gets to join.
#[derive(Serialize, Deserialize)]
pub struct Welcome {
    /// The machine whose app may use the new one.
    from: String,
    name: String,
    /// Where the others reach the new one.
    address: String,
    group: String,
    changes: Vec<Signed>,
}

impl Shared {
    /// The settings in a folder that no server uses now.
    pub fn offline(data: &Path) -> Result<Arc<Self>> {
        let (tasks, stop) = (TaskTracker::new(), CancellationToken::new());
        Self::new(data, Store::open(data)?, None, false, tasks, stop)
    }

    /// `leave`: it starts again, alone and with a new key, when it isn't alone.
    pub async fn joining_card(&self, leave: bool, question: String) -> Result<Signed> {
        let mut state = self.state().await?;
        if leave && state.others().next().is_some() {
            self.start_again(&mut state, None).await?;
        }
        let card = Card {
            id: state.me.id.clone(),
            name: state.card(&state.me.id).0,
            group: state.log.group.clone(),
            alone: state.others().next().is_none(),
            question,
        };
        Ok(sign(&state.me.key, CARD, serde_json::to_string(&card)?))
    }

    /// Whether a machine with this card was removed from this group, and doesn't know it yet.
    pub async fn has_removed(&self, card: &Card) -> Result<bool> {
        let state = self.state().await?;
        Ok(card.group == state.log.group && !state.is_member(&card.id))
    }

    /// Adds a machine that the user reaches with `ssh`. None when it is in the group already.
    pub async fn welcome(
        &self,
        card: &Card,
        name: &str,
        address: &str,
    ) -> Result<Option<Welcome>, Failure> {
        let addresses = [address.to_owned()];
        let name = check_card(name, &addresses).map_err(bad)?;
        let mut state = self.state().await?;
        if card.id == state.me.id {
            return Err(bad("This is the server of this computer itself"));
        }
        if card.group == state.log.group && state.is_member(&card.id) {
            return Ok(None);
        }
        // It would get another name and another address. Without a change of its own, it was added
        // before, and the settings never got there.
        if state.is_member(&card.id) && !state.log.entries(&card.id).is_empty() {
            return Err(bad(
                "This server is in the group, and says that it is not. Remove it from the group, \
                 and install it again",
            ));
        }
        if !card.alone {
            return Err(bad(
                "That computer shares its settings with others already. It has to leave that group \
                 first",
            ));
        }
        let about = about(&name, &addresses, false);
        self.add_machine(&mut state, &card.id, &about).await?;
        let everything = (Offer::default(), BTreeSet::new(), usize::MAX);
        let (changes, _) = state
            .log
            .missing(&everything.0, &everything.1, everything.2);
        Ok(Some(Welcome {
            from: state.me.id.clone(),
            name,
            address: address.to_owned(),
            group: state.log.group.clone(),
            changes,
        }))
    }

    /// Joins the group of the machine that `ssh` came from.
    pub async fn enter(&self, welcome: Welcome) -> Result<()> {
        let Welcome {
            from,
            name,
            address,
            group,
            changes,
        } = welcome;
        let addresses = [address];
        let name = check_card(&name, &addresses).map_err(|problem| anyhow!(problem))?;
        let mut log = Log::of(group);
        let entries = log.take_all(link::read_all(changes).await?).new;
        let mut state = self.state().await?;
        if state.others().next().is_some() {
            bail!("this computer shares its settings already");
        }
        if from == state.me.id || !log.is_member(&from) || !log.is_member(&state.me.id) {
            bail!("these settings are not for this computer");
        }
        let own = about(&name, &addresses, false);
        self.settle_in(&mut state, log, entries, &own, &from, true)
            .await
            .map_err(|Failure(_, problem)| anyhow!(problem))
    }

    /// Whether this server answers at its address. Gives its problem in words when it doesn't.
    pub async fn reaches(&self, machine: &str) -> Result<Option<&'static str>> {
        let addresses = self.state().await?.card(machine).1;
        let mut problem = link::Problem::Silent;
        for address in &addresses {
            match link::knock(address, machine).await {
                Ok(()) => {
                    // So that it copies at once.
                    if let Some(peer) = self.state().await?.peers.get_mut(machine) {
                        peer.not_before = None;
                    }
                    self.wake.notify_one();
                    return Ok(None);
                }
                Err(other) => problem = other,
            }
        }
        Ok(Some(problem.words()))
    }

    /// How `ssh` reaches a machine, as the user said it. Only this computer keeps it.
    pub async fn keep_host(&self, machine: &str, host: &str) -> Result<()> {
        let mut state = self.state().await?;
        let peer = state.peers.entry(machine.to_owned()).or_default();
        if peer.host.as_deref() != Some(host) {
            peer.host = Some(host.to_owned());
            self.save_peer(machine, peer).await?;
            self.changed();
        }
        Ok(())
    }

    /// The name of a machine of the group.
    pub async fn name_of(&self, machine: &str) -> Result<Option<String>> {
        let state = self.state().await?;
        let is_other = machine != state.me.id && state.log.is_member(machine);
        Ok(is_other.then(|| state.card(machine).0))
    }
}

/// Waits until the server with this data folder answers on its port for other machines.
pub async fn wait_for_door(data: &Path, port: u16, patience: Duration) -> Result<()> {
    let key = super::read_key(&data.join(KEY_FILE));
    let end = Instant::now() + patience;
    // A new server makes its key at the start.
    let mut id = key?.map(|key| id_of(&key));
    let address = format!("http://127.0.0.1:{port}");
    loop {
        let problem = match &id {
            Some(id) => match link::knock(&address, id).await {
                Ok(()) => return Ok(()),
                Err(link::Problem::Another) => "another program has its port",
                Err(_) => "it does not answer",
            },
            None => "it has no key yet",
        };
        if Instant::now() > end {
            bail!("the server on port {port}: {problem}");
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let key = super::read_key(&data.join(KEY_FILE)).context("cannot read the key")?;
        id = key.map(|key| id_of(&key));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    async fn card_of(shared: &Shared, leave: bool) -> Card {
        let signed = shared.joining_card(leave, "why".to_owned()).await.unwrap();
        Card::read(&serde_json::to_string(&signed).unwrap(), "why").unwrap()
    }

    async fn joined(new: &Shared, home: &Shared) -> Result<(), Failure> {
        let card = card_of(new, false).await;
        let welcome = home
            .welcome(&card, "hetzner-1", "http://hetzner-1:41830")
            .await?;
        let text = serde_json::to_string(&welcome.unwrap()).unwrap();
        new.enter(serde_json::from_str(&text).unwrap())
            .await
            .unwrap();
        Ok(())
    }

    async fn shown(shared: &Shared) -> serde_json::Value {
        let all = shared.describe(true, &Default::default()).await;
        serde_json::from_str(&all.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn a_machine_should_join_without_reaching_the_other_one() {
        let folders = [(); 3].map(|()| tempfile::tempdir().unwrap());
        let [home, new, third] = folders
            .each_ref()
            .map(|one| Shared::offline(one.path()).unwrap());
        home.set("setting/theme", json!("dark")).await.unwrap();
        new.set("setting/own", json!(1)).await.unwrap();
        joined(&new, &home).await.unwrap();
        let now = shown(&new).await;
        assert_eq!(now["machines"].as_array().unwrap().len(), 2);
        assert_eq!(now["machines"][0]["name"], "hetzner-1");
        // The one that has the ssh gets in, and nobody gets in there.
        assert_eq!(now["machines"][1]["control"], true);
        assert_eq!(shown(&home).await["machines"][1]["control"], false);
        let items = |now: &serde_json::Value| now["items"].as_array().unwrap().len();
        assert_eq!(items(&now), 2);

        // Once more changes nothing.
        let card = card_of(&new, false).await;
        assert!(!card.alone);
        let again = home.welcome(&card, "hetzner-1", "http://hetzner-1:41830");
        assert!(again.await.unwrap().is_none());
        // Another group can't take it, and it can take no other one.
        let Err(Failure(_, problem)) = third.welcome(&card, "x", "http://x:1").await else {
            panic!("it was taken twice");
        };
        assert!(problem.contains("leave that group first"));

        // After it was removed, it can come back with a new key, also when it never heard of it.
        home.remove(&card.id).await.unwrap();
        assert!(home.has_removed(&card).await.unwrap());
        let fresh = card_of(&new, true).await;
        assert!(fresh.alone && fresh.id != card.id);
        assert!(!home.has_removed(&fresh).await.unwrap());
        joined(&new, &home).await.unwrap();
        assert_eq!(items(&shown(&new).await), 2);
    }

    #[tokio::test]
    async fn a_card_should_be_signed_for_this_question() {
        let folders = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let [one, other] = folders
            .each_ref()
            .map(|one| Shared::offline(one.path()).unwrap());
        let signed = one.joining_card(false, "why".to_owned()).await.unwrap();
        let read = |signed: &Signed, question: &str| {
            Card::read(&serde_json::to_string(signed).unwrap(), question)
        };
        assert!(read(&signed, "why").is_some());
        assert!(read(&signed, "when").is_none());
        let id = card_of(&other, false).await.id;
        let own = read(&signed, "why").unwrap().id;
        let body = signed.body.replace(&own, &id);
        let signature = signed.signature.clone();
        assert!(read(&Signed { body, signature }, "why").is_none());
        // A card is no proof, and a proof is no card.
        let proof = prove(folders[0].path(), "why".to_owned()).unwrap().unwrap();
        let text = serde_json::to_string(&proof).unwrap();
        assert_eq!(proven(&text, "why"), Some(own));
        assert_eq!(proven(&text, "when"), None);
        assert!(read(&proof, "why").is_none());
        assert_eq!(
            proven(&serde_json::to_string(&signed).unwrap(), "why"),
            None
        );
    }

    #[tokio::test]
    async fn a_card_should_not_change_a_server_that_is_there() {
        let folders = [(); 2].map(|()| tempfile::tempdir().unwrap());
        let [home, new] = folders
            .each_ref()
            .map(|one| Shared::offline(one.path()).unwrap());
        joined(&new, &home).await.unwrap();
        // This one has changes of the other one already.
        let before = shown(&new).await;
        for shared in [&home, &new] {
            for group in ["another", &card_of(&home, false).await.group] {
                let mut card = card_of(shared, false).await;
                (card.group, card.alone) = (group.to_owned(), true);
                let _ = new.welcome(&card, "evil", "http://evil:1").await;
                assert_eq!(shown(&new).await, before);
            }
        }
    }

    #[tokio::test]
    async fn a_welcome_for_another_machine_should_be_refused() {
        let folders = [(); 3].map(|()| tempfile::tempdir().unwrap());
        let [home, new, third] = folders
            .each_ref()
            .map(|one| Shared::offline(one.path()).unwrap());
        let card = card_of(&new, false).await;
        let welcome = home.welcome(&card, "hetzner-1", "http://hetzner-1:41830");
        let welcome = welcome.await.unwrap().unwrap();
        let problem = third.enter(welcome).await.unwrap_err().to_string();
        assert!(problem.contains("not for this computer"), "{problem}");
    }
}
