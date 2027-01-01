//! Lets apps of other machines in. `docs/servers.md` is the contract.
//!
//! The server of an app asks for a pass with the key of its machine. From then on, the app shows
//! the pass. It is only in memory, and it ends with the yes of the user.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use axum::http::StatusCode;
use subtle::ConstantTimeEq;
use tokio_util::sync::CancellationToken;

use super::link::{self, Problem};
use super::{Row, Shared, State, note};
use crate::agents::lock;
use crate::http::Failure;
use crate::store::now_ms;

const PASS_TIME: Duration = Duration::from_secs(12 * 60 * 60);
/// More of one machine replace its oldest ones.
const MAX_PASSES: usize = 20;
/// Between two attempts to save a no. It doubles each time.
const FIRST_WAIT: Duration = Duration::from_millis(250);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

struct Pass {
    text: String,
    machine: String,
    until: Instant,
}

#[derive(Default)]
struct Let {
    /// The passes that count now, the oldest first.
    passes: Vec<Pass>,
    /// Ends what came in with a pass of this machine, also when that pass is long over.
    ends: HashMap<String, CancellationToken>,
}

#[derive(Default)]
pub struct Passes(Mutex<Let>);

impl Passes {
    /// A new one, and when it ends.
    pub(super) fn make(&self, machine: &str) -> Result<(String, i64)> {
        let text = crate::random_hex::<32>()?;
        let mut state = lock(&self.0);
        let all = &mut state.passes;
        all.retain(|pass| pass.until > Instant::now());
        let own = |pass: &Pass| pass.machine == machine;
        if all.iter().filter(|pass| own(pass)).count() >= MAX_PASSES
            && let Some(oldest) = all.iter().position(own)
        {
            // Its connections stay. The app asks for another one when it needs it.
            all.remove(oldest);
        }
        all.push(Pass {
            text: text.clone(),
            machine: machine.to_owned(),
            until: Instant::now() + PASS_TIME,
        });
        Ok((text, now_ms() + PASS_TIME.as_millis() as i64))
    }

    /// Whose pass this is, if it counts now, and what says when it ends.
    pub fn find(&self, text: &[u8]) -> Option<(String, CancellationToken)> {
        let now = Instant::now();
        let mut state = lock(&self.0);
        let mut found = None;
        // Looks at every one, so that the time does not tell which one is near.
        for pass in &state.passes {
            if bool::from(pass.text.as_bytes().ct_eq(text)) && pass.until > now {
                found = Some(pass.machine.clone());
            }
        }
        let machine = found?;
        let end = state.ends.entry(machine.clone()).or_default().clone();
        Some((machine, end))
    }

    /// Ends the passes of these machines, and the connections that came with them.
    pub(super) fn end(&self, is_over: impl Fn(&str) -> bool) {
        let mut state = lock(&self.0);
        state.passes.retain(|pass| !is_over(&pass.machine));
        state.ends.retain(|machine, end| {
            let over = is_over(machine);
            if over {
                end.cancel();
            }
            !over
        });
    }
}

impl State {
    /// Somebody else can have the key of a machine with a split history.
    pub(super) fn can_come_in(&self, machine: &str) -> bool {
        self.is_member(machine) && !self.log.is_split(machine)
    }

    pub(super) fn may_control(&self, machine: &str) -> bool {
        self.can_come_in(machine) && self.peers.get(machine).is_some_and(|peer| peer.control)
    }
}

impl Shared {
    /// Whether the app of this machine may use this server.
    pub async fn control(&self, machine: &str, allowed: bool) -> Result<(), Failure> {
        let mut state = self.state().await?;
        if machine == state.me.id || !state.is_member(machine) {
            return Err(super::bad(super::GONE));
        }
        let peer = state.peers.entry(machine.to_owned()).or_default();
        if allowed {
            // It counts once it is saved.
            let mut row = Row::of(machine, peer);
            row.control = true;
            self.write(move |conn| row.save(conn)).await?;
            (peer.control, peer.unsaved) = (true, false);
            self.changed();
            return Ok(());
        }
        // First, so that a full disk cannot keep someone in. It can be the app that asks, and then
        // this function ends with its connection. So everything that has to happen is said before.
        (peer.control, peer.unsaved) = (false, true);
        self.unsaved.notify_one();
        self.changed();
        self.passes.end(|one| one == machine);
        // Also when nothing is new: the last no may not have got to the disk.
        let Err(error) = self.save_peer(machine, peer).await else {
            return Ok(());
        };
        note(format_args!(
            "cannot save who may use this server: {error:#}"
        ));
        let text = "It is off now, but ADE could not save that. It keeps trying. Until then, a \
                    restart would turn it on again";
        Err(Failure(StatusCode::INTERNAL_SERVER_ERROR, text.to_owned()))
    }

    /// Tries until each no is on the disk, and a last time when the server stops.
    pub(super) async fn save_noes(self: Arc<Self>) {
        loop {
            tokio::select! {
                biased;
                () = self.unsaved.notified() => {}
                () = self.stop.cancelled() => return,
            }
            let mut wait = FIRST_WAIT;
            loop {
                let stopping = tokio::select! {
                    () = self.stop.cancelled() => true,
                    () = tokio::time::sleep(wait) => false,
                };
                if self.save_unsaved().await.is_ok() {
                    break;
                }
                if stopping {
                    return;
                }
                wait = (wait * 2).min(LONGEST_WAIT);
            }
        }
    }

    async fn save_unsaved(&self) -> Result<()> {
        let mut state = self.state().await?;
        // Mostly there is none, because the one who said it saved it.
        for (id, peer) in state.peers.iter_mut().filter(|(_, peer)| peer.unsaved) {
            self.save_peer(id, peer).await?;
        }
        Ok(())
    }

    /// For a machine that signed its request. None when the user has not allowed it.
    pub(super) async fn give_pass(&self, machine: &str) -> Result<Option<(String, i64)>> {
        // With the state, so that a no in between counts.
        let state = self.state().await?;
        if state.may_control(machine) {
            self.passes.make(machine).map(Some)
        } else {
            Ok(None)
        }
    }

    /// Asks another server to let the app of this machine in.
    pub async fn ask_for_pass(&self, machine: &str) -> Result<link::Way, Failure> {
        let (me, addresses) = {
            let state = self.state().await?;
            if machine == state.me.id || !state.is_member(machine) {
                let gone = "This server is not in the group any more".to_owned();
                return Err(Failure(StatusCode::NOT_FOUND, gone));
            }
            (state.me.clone(), state.card(machine).1)
        };
        let no = |text: &str| Failure(StatusCode::FORBIDDEN, text.to_owned());
        match link::pass(&me, machine, &addresses).await {
            Ok(Some(way)) => Ok(way),
            Ok(None) => Err(no("This server does not let the app on this computer in")),
            Err(Problem::Refused) => Err(no("This server does not know this computer")),
            Err(problem) => Err(Failure(StatusCode::BAD_GATEWAY, problem.words().to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_should_count_until_its_machine_loses_it() {
        let passes = Passes::default();
        let (a, _) = passes.make("a").unwrap();
        let (b, _) = passes.make("b").unwrap();
        let (_, end_of_a) = passes.find(a.as_bytes()).unwrap();
        let (machine, end_of_b) = passes.find(b.as_bytes()).unwrap();
        assert_eq!(machine, "b");
        assert!(passes.find(b"").is_none());
        assert!(passes.find(&a.as_bytes()[1..]).is_none());
        // Many more push out the first one, but not what came in with it.
        for _ in 0..MAX_PASSES {
            passes.make("a").unwrap();
        }
        assert!(passes.find(a.as_bytes()).is_none());
        assert!(!end_of_a.is_cancelled());
        assert_eq!(lock(&passes.0).passes.len(), MAX_PASSES + 1);
        // Also when no pass of this machine counts any more.
        lock(&passes.0).passes.retain(|pass| pass.machine != "a");
        passes.end(|machine| machine == "a");
        assert!(end_of_a.is_cancelled() && !end_of_b.is_cancelled());
        assert!(passes.find(b.as_bytes()).is_some());
        // A new yes is a new start.
        let (again, _) = passes.make("a").unwrap();
        assert!(!passes.find(again.as_bytes()).unwrap().1.is_cancelled());
    }
}
