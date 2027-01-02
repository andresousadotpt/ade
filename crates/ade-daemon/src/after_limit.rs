//! Sessions that wait for the end of a limit go on then. `docs/chat.md` is the contract.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::agents::{Command, Then};
use crate::model::Status;
use crate::restart::{self, tell};
use crate::store::{Reached, TOO_OLD, Work, now_ms};
use crate::{App, log};

/// The clock of the agent's provider and this one are never quite the same.
const MARGIN: i64 = 2_000;
/// The longest wait until the next look, because a computer that slept has another time.
const LOOK: Duration = Duration::from_secs(30);

const DID_NOT: &str = "It did not go on by itself after the limit";

/// `apart` is the time between two agents that start.
pub async fn run(app: Arc<App>, apart: Duration) {
    loop {
        let next = look(&app, apart).await;
        let wait = async {
            match next {
                Some(at) => {
                    let left = u64::try_from(at - now_ms()).unwrap_or_default();
                    tokio::time::sleep(Duration::from_millis(left).min(LOOK)).await;
                }
                // Nobody waits, until the store says so.
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = app.stop.cancelled() => return,
            () = app.store.limited.notified() => {}
            () = wait => {}
        }
    }
}

/// Lets those go on whose limit has ended. Says when the next one does.
async fn look(app: &App, apart: Duration) -> Option<i64> {
    let now = now_ms();
    let (mut due, mut next) = (Vec::new(), None::<i64>);
    {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        for entry in sessions.values() {
            let session = &entry.session;
            let until = session.limit.filter(|limit| limit.waits);
            let Some(until) = until.and_then(|limit| limit.until) else {
                continue;
            };
            let at = until + MARGIN;
            if at > now {
                next = Some(next.map_or(at, |next| next.min(at)));
            } else if session.status == Status::Done {
                due.push((until, session.id.clone(), session.agent.clone()));
            } else {
                // Something else is open in it. It goes on when that is over.
                next = Some(next.unwrap_or(i64::MAX));
            }
        }
    }
    due.sort();
    let mut start = Instant::now();
    for (until, id, agent) in due {
        let why = if app.client {
            Some("this computer only controls others now".to_owned())
        } else if app.agents.program(&agent).is_none() {
            Some("its agent is gone".to_owned())
        } else if now - until > TOO_OLD {
            Some("ADE was off for more than 7 days".to_owned())
        } else if let Some(own) = restart::limit(&app.agents).await {
            if let Some(until) = own.until {
                wait_longer(app, &id, until).await;
                next = Some(next.map_or(until + MARGIN, |next| next.min(until + MARGIN)));
                continue;
            }
            Some(own.why)
        } else {
            go_on(app, &id, start).await.err()
        };
        match why {
            Some(why) => tell(&app.agents, &id, format!("{DID_NOT}: {why}"), None).await,
            None => start += apart,
        }
    }
    next
}

async fn go_on(app: &App, id: &str, start: Instant) -> Result<(), String> {
    let (reply, taken) = oneshot::channel();
    let then = Then::Ended { start };
    app.agents
        .send(id, Command::AfterLimit { then, reply })
        .map_err(|error| error.to_string())?;
    taken
        .await
        .unwrap_or_else(|_| Err("its agent ended".to_owned()))
}

/// The limit of ADE itself is reached now.
async fn wait_longer(app: &App, id: &str, until: i64) {
    let work = Work {
        reached: Some(Reached {
            until: Some(until),
            waits: true,
        }),
        ..Work::default()
    };
    let saved = match app.store.save(id, work) {
        Ok(saved) => saved.await.is_ok_and(|saved| saved.is_ok()),
        Err(_) => false,
    };
    if !saved {
        log(format_args!("{id}: cannot save that it waits longer"));
    }
}
