//! Sessions that wait for the end of a limit go on then. `docs/chat.md` is the contract.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::agents::{BUSY, Command, FULL, Then};
use crate::model::Status;
use crate::restart::{self, tell};
use crate::store::{GONE, TOO_OLD, Work, now_ms};
use crate::{App, log};

/// The clock of the agent's provider and this one are never quite the same.
const MARGIN: i64 = 2_000;
/// The longest wait until the next look, because a computer that slept has another time.
const LOOK: Duration = Duration::from_secs(30);
/// The time until the next try, in milliseconds, when something else keeps a session from going on.
const AGAIN: i64 = 5_000;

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
    let mut rest = Vec::new();
    let goes_on = app.agents.rules.get().goes_on_after_limit;
    {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        for entry in sessions.values() {
            let session = &entry.session;
            let Some(limit) = session.limit.filter(|limit| limit.waits) else {
                continue;
            };
            let Some(until) = limit.until else {
                continue;
            };
            if !limit.chosen && !goes_on {
                rest.push((until, session.id.clone()));
                continue;
            }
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
    // The setting began these, and is off now.
    for (until, id) in rest {
        change(app, &id, until, |work| work.waits_for_limit = Some(false)).await;
    }
    due.sort();
    let mut start = Instant::now();
    let mut again = |at: i64| next = Some(next.map_or(at, |next| next.min(at)));
    for (until, id, agent) in due {
        let why = if app.client {
            "this computer only controls others now".to_owned()
        } else if app.agents.program(&agent).is_none() {
            "its agent is gone".to_owned()
        } else if now - until > TOO_OLD {
            "ADE was off for more than 7 days".to_owned()
        } else if let Some(own) = restart::limit(&app.agents).await {
            if let Some(later) = own.until {
                // The limit of ADE itself is reached now.
                let later = later.max(now + AGAIN);
                change(app, &id, until, |work| work.later = Some(later)).await;
                again(later + MARGIN);
                continue;
            }
            own.why
        } else {
            match go_on(app, &id, until, start).await {
                Ok(()) => start += apart,
                // There is no room for its agent, or it gets a new model just now.
                Err(problem) if [BUSY, FULL].contains(&&*problem) => again(now_ms() + AGAIN),
                Err(problem) => {
                    let text = format!("{DID_NOT}: {problem}");
                    tell(&app.agents, &id, text, None, None).await;
                }
            }
            continue;
        };
        let text = format!("{DID_NOT}: {why}");
        tell(&app.agents, &id, text, None, Some(until)).await;
    }
    next
}

async fn go_on(app: &App, id: &str, until: i64, start: Instant) -> Result<(), String> {
    let (reply, taken) = oneshot::channel();
    let then = Then::Ended { until, start };
    app.agents
        .send(id, Command::AfterLimit { then, reply })
        .map_err(|error| error.to_string())?;
    taken
        .await
        .unwrap_or_else(|_| Err("its agent ended".to_owned()))
}

/// Changes what a session waits for, if it still waits for the limit that ends then.
async fn change(app: &App, id: &str, until: i64, what: impl FnOnce(&mut Work)) {
    let mut work = Work {
        while_waits: Some(until),
        ..Work::default()
    };
    what(&mut work);
    match app.store.save_now(id, work).await {
        Err(problem) if problem != GONE => {
            log(format_args!(
                "{id}: cannot change what it waits for: {problem}"
            ));
        }
        _ => {}
    }
}
