//! The links that lead to this machine, while they are used. When one allows less than before,
//! everything that came in with it ends.

use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::Result;
use tokio_util::sync::CancellationToken;

use super::right::{Level, Right};
use super::{Shared, State, link};
use crate::agents::lock;

pub(super) struct LinkEnds {
    /// What each machine could do at its last request, and what ends with that.
    links: Mutex<HashMap<String, (Right, CancellationToken)>>,
    stop: CancellationToken,
}

impl LinkEnds {
    pub(super) fn new(stop: CancellationToken) -> Self {
        Self {
            links: Mutex::default(),
            stop,
        }
    }

    /// Looks again at every link.
    pub(super) fn review(&self, now: impl Fn(&str) -> Right) {
        lock(&self.links).retain(|from, (before, end)| {
            let stays = now(from).covers(before);
            if !stays {
                end.cancel();
            }
            stays
        });
    }

    /// Notes what a machine can do now. Gives what is cancelled when it can do less.
    fn enter(&self, from: &str, now: &Right) -> CancellationToken {
        let mut links = lock(&self.links);
        if let Some((before, end)) = links.get_mut(from) {
            if now.covers(before) {
                before.clone_from(now);
                return end.clone();
            }
            end.cancel();
        }
        let end = self.stop.child_token();
        links.insert(from.to_owned(), (now.clone(), end.clone()));
        end
    }
}

/// Another machine, as an agent here sees it.
#[derive(Clone)]
pub struct Target {
    pub machine: String,
    pub name: String,
    /// As this machine knows it. The other one decides.
    pub level: Level,
}

/// A machine that can use this one.
pub struct Guest {
    pub machine: String,
    pub right: Right,
}

impl State {
    fn target(&self, machine: &str) -> Option<Target> {
        let item = self
            .log
            .item(&format!("{}{machine}/{}", super::ACCESS, self.me.id))?;
        let level = Right::read(item.content()).level;
        let counts = self.is_member(machine) && level > Level::None;
        counts.then(|| Target {
            machine: machine.to_owned(),
            name: self.card(machine).0,
            level,
        })
    }
}

impl Shared {
    /// What the agents of this machine may do here now, and what ends when that gets less.
    pub async fn link_from(&self, from: &str) -> Result<(Right, CancellationToken)> {
        let state = self.state().await?;
        let right = state.link(from);
        // With the state, so that nothing can change in between.
        let end = self.links.enter(from, &right);
        Ok((right, end))
    }

    /// Everybody who can use this machine now.
    pub async fn guests(&self) -> Result<Vec<Guest>> {
        let state = self.state().await?;
        let guests = state.others().map(|from| Guest {
            machine: from.clone(),
            right: state.link(from),
        });
        Ok(guests
            .filter(|guest| guest.right.level > Level::None)
            .collect())
    }

    /// The machines that agents here may use.
    pub async fn targets(&self) -> Result<Vec<Target>> {
        let state = self.state().await?;
        Ok(state.others().filter_map(|id| state.target(id)).collect())
    }

    /// The name of another machine of the group.
    pub async fn called(&self, machine: &str) -> Result<String> {
        Ok(self.state().await?.card(machine).0)
    }

    /// Asks another machine something about its link.
    pub async fn ask_link(
        &self,
        machine: &str,
        ask: serde_json::Value,
    ) -> Result<link::Told, link::Problem> {
        let gone = |_: anyhow::Error| link::Problem::Silent;
        let (me, addresses) = {
            let state = self.state().await.map_err(gone)?;
            if machine == state.me.id || !state.is_member(machine) {
                return Err(link::Problem::Refused);
            }
            (state.me.clone(), state.card(machine).1)
        };
        link::ask_link(&me, machine, &addresses, ask).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_came_in_should_end_when_a_link_allows_less() {
        let links = LinkEnds::new(CancellationToken::new());
        let right = |level| Right {
            level,
            projects: None,
        };
        let first = links.enter("a", &right(Level::Ask));
        let other = links.enter("b", &right(Level::Ask));
        // More is no reason to end anything, and then it counts as what there was.
        assert!(!links.enter("a", &right(Level::Full)).is_cancelled());
        links.review(|from| right(if from == "a" { Level::Edit } else { Level::Ask }));
        assert!(first.is_cancelled() && !other.is_cancelled());
        let again = links.enter("a", &right(Level::Edit));
        assert!(!again.is_cancelled());
        // Also when nobody has looked at it in between.
        links.enter("a", &right(Level::None));
        assert!(again.is_cancelled());
        links.stop.cancel();
        assert!(other.is_cancelled());
    }
}
