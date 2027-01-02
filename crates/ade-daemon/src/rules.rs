//! Settings that all servers of the group share, and that each one enforces itself: the limits of
//! use, and whether a setup may let an agent edit without asking. `docs/settings.md` is the
//! contract.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use rusqlite::{Connection, OptionalExtension, params};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::agents::{Agents, lock};
use crate::http::Failure;
use crate::model::Permission;
use crate::shared::Shared;
use crate::store::{Work, now_ms};
use crate::{App, log};

pub const EDITS: &str = "setting/edits";
pub const LIMITS: &str = "setting/limits";
pub const AFTER_RESTART: &str = "setting/after-restart";
pub const AFTER_LIMIT: &str = "setting/after-limit";

const HOUR: i64 = 60 * 60 * 1000;
const DAY: i64 = 24 * HOUR;
const MAX_HOURS: u32 = 1_000;
const MAX_AMOUNT: f64 = 1e6;
const MAX_CURRENCY: usize = 10;
/// After an error, such as a full disk.
const PAUSE: Duration = Duration::from_secs(30);

/// What counts on this server now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rules {
    /// No setup can let an agent edit without asking.
    pub always_ask: bool,
    /// What was cut off when this server stopped waits for the user.
    pub waits_after_restart: bool,
    /// What a limit ended goes on by itself after it, when somebody said when that is.
    pub goes_on_after_limit: bool,
    pub limits: Limits,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    #[serde(default, deserialize_with = "whole")]
    hours: Option<u32>,
    cost: Option<Cost>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cost {
    amount: f64,
    currency: String,
}

/// The app writes 8, and another program may write 8.0, which is the same number.
fn whole<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
    let Some(number) = Option::<f64>::deserialize(from)? else {
        return Ok(None);
    };
    let is_whole = number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&number);
    let number = is_whole.then_some(number as u32);
    number
        .map(Some)
        .ok_or_else(|| D::Error::custom("not a whole number"))
}

/// The rules for the whole server.
#[derive(Default)]
pub struct Current(Mutex<Rules>);

impl Current {
    pub fn get(&self) -> Rules {
        lock(&self.0).clone()
    }
}

fn limits(content: &Value) -> Result<Limits, &'static str> {
    const WRONG: &str = "Choose 1 to 1,000 hours, and a cost of 1 to 1,000,000";
    // Otherwise a list would count, too.
    let is_object = |value: &Value| value.is_object() || value.is_null();
    if !is_object(content) || !content.get("cost").is_none_or(is_object) {
        return Err(WRONG);
    }
    let limits = Limits::deserialize(content).map_err(|_| WRONG)?;
    let is_word = |text: &str| {
        (1..=MAX_CURRENCY).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    let hours = limits.hours.is_none_or(|h| (1..=MAX_HOURS).contains(&h));
    let cost = limits.cost.as_ref();
    let cost = cost.is_none_or(|c| (1.0..=MAX_AMOUNT).contains(&c.amount) && is_word(&c.currency));
    if hours && cost {
        Ok(limits)
    } else {
        Err(WRONG)
    }
}

/// Whether the user may write this. Another server can write anything, so reading it is careful.
pub fn check(item: &str, content: &Value) -> Result<(), String> {
    match item {
        _ if content.is_null() => Ok(()),
        LIMITS => limits(content).map(|_| ()).map_err(str::to_owned),
        EDITS if !["setup", "never"].map(Value::from).contains(content) => {
            Err("ADE does not know this rule".to_owned())
        }
        AFTER_RESTART | AFTER_LIMIT if !["go-on", "wait"].map(Value::from).contains(content) => {
            Err("ADE does not know this rule".to_owned())
        }
        _ => Ok(()),
    }
}

async fn read(shared: &Shared) -> Result<Rules> {
    let mut rules = Rules::default();
    for item in shared.items_of("setting/").await? {
        match item.name.as_str() {
            // Anything else than a clear yes is a no.
            EDITS => rules.always_ask = item.content != "setup",
            AFTER_RESTART => rules.waits_after_restart = item.content != "go-on",
            AFTER_LIMIT => rules.goes_on_after_limit = item.content == "go-on",
            LIMITS => {
                rules.limits = limits(&item.content).unwrap_or_else(|_| {
                    log(format_args!(
                        "cannot read the limits of use, so there are none"
                    ));
                    Limits::default()
                });
            }
            _ => {}
        }
    }
    Ok(rules)
}

/// Before anything starts, so that no agent runs without them.
pub async fn load(agents: &Agents, shared: &Shared) -> Result<()> {
    *lock(&agents.rules.0) = read(shared).await?;
    Ok(())
}

pub async fn run(app: Arc<App>) {
    let mut shared = app.shared.changes();
    loop {
        // What comes while it looks makes it look again.
        shared.mark_unchanged();
        let pause = match once(&app).await {
            Ok(()) => Duration::MAX,
            Err(error) => {
                log(format_args!("cannot read the shared rules: {error:#}"));
                PAUSE
            }
        };
        tokio::select! {
            () = app.stop.cancelled() => return,
            _ = shared.changed() => {}
            () = tokio::time::sleep(pause) => {}
        }
    }
}

async fn once(app: &App) -> Result<()> {
    load(&app.agents, &app.shared).await?;
    if !app.agents.rules.get().always_ask {
        return Ok(());
    }
    // So that the app says at once that they ask.
    let edit: Vec<String> = {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        let edit = sessions
            .values()
            .filter(|entry| entry.session.begun.permission == Permission::Edits);
        edit.map(|entry| entry.session.id.clone()).collect()
    };
    for id in edit {
        let work = Work {
            ask_again: true,
            ..Work::default()
        };
        let _ = app.store.save(&id, work)?.await;
    }
    Ok(())
}

// ---- The limits ----

fn many(count: u32, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

/// A limit of use that this server has reached.
#[derive(Debug, PartialEq, Eq)]
pub struct Full {
    pub words: String,
    /// When enough of the work is old enough to count no more, if nothing else works until then.
    pub until: i64,
}

impl Limits {
    /// The limit that this server has reached, for the user and for an agent. All of its work
    /// counts, also the one that the user started.
    pub fn reached(&self, conn: &Connection, now: i64) -> Result<Option<Full>> {
        if let Some(hours) = self.hours
            && worked(conn, now)? >= i64::from(hours) * HOUR
        {
            let most = i64::from(hours) * HOUR;
            let sql = "SELECT ended, ms FROM usage_turns WHERE ended > ?1 ORDER BY ended";
            return Ok(Some(Full {
                words: format!("The limit of {} of work in 24 hours", many(hours, "hour")),
                until: fits(conn, sql, params![now - DAY], most)? + DAY,
            }));
        }
        if let Some(Cost { amount, currency }) = &self.cost {
            let micros: Option<i64> = conn
                .prepare_cached(
                    "SELECT SUM(micros) FROM usage_turns WHERE ended > ?1 AND currency = ?2",
                )?
                .query_row((now - 30 * DAY, currency), |row| row.get(0))
                .optional()?
                .flatten();
            if micros.unwrap_or_default() as f64 >= amount * 1e6 {
                let sql = "SELECT ended, micros FROM usage_turns
                     WHERE ended > ?1 AND currency = ?2 AND micros IS NOT NULL ORDER BY ended";
                let since = now - 30 * DAY;
                // It is at most what a user can set, so this is exact.
                let most = (amount * 1e6).ceil() as i64;
                return Ok(Some(Full {
                    words: format!("The limit of {amount} {currency} in 30 days"),
                    until: fits(conn, sql, params![since, currency], most)? + 30 * DAY,
                }));
            }
        }
        Ok(None)
    }

    fn used(&self, conn: &Connection, now: i64) -> Result<Used> {
        let mut costs = conn.prepare_cached(
            "SELECT currency, SUM(micros) FROM usage_turns
             WHERE ended > ?1 AND currency IS NOT NULL AND micros IS NOT NULL
             GROUP BY currency ORDER BY currency",
        )?;
        let costs = costs.query_map([now - 30 * DAY], |row| {
            Ok(Spent {
                currency: row.get(0)?,
                amount: row.get::<_, i64>(1)? as f64 / 1e6,
            })
        })?;
        Ok(Used {
            ms: worked(conn, now)?,
            costs: costs.collect::<Result<_, _>>()?,
            reached: self.reached(conn, now)?.map(|full| full.words),
        })
    }
}

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/limits", get(used))
}

/// What counts on this server, for the page of the limits.
#[derive(Serialize)]
struct Used {
    /// The work of the last 24 hours.
    ms: i64,
    /// The last 30 days.
    costs: Vec<Spent>,
    reached: Option<String>,
}

#[derive(Serialize)]
struct Spent {
    currency: String,
    amount: f64,
}

async fn used(State(app): State<Arc<App>>) -> Result<Json<Used>, Failure> {
    let limits = app.agents.rules.get().limits;
    let read = move |conn: &Connection| limits.used(conn, now_ms());
    Ok(Json(app.store.read(read).await?))
}

/// The end of the turn that has to stop to count, so that the turns after it are less than `most`.
/// `sql` gives the end and the use of each turn, the oldest first.
fn fits(conn: &Connection, sql: &str, of: impl rusqlite::Params, most: i64) -> Result<i64> {
    let turns: Vec<(i64, i64)> = conn
        .prepare_cached(sql)?
        .query_map(of, |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut left: i64 = turns.iter().map(|(_, used)| used).sum();
    let last = turns.iter().find(|(_, used)| {
        left -= used;
        left < most
    });
    Ok(last.map_or(0, |(ended, _)| *ended))
}

fn worked(conn: &Connection, now: i64) -> Result<i64> {
    let mut sum =
        conn.prepare_cached("SELECT COALESCE(SUM(ms), 0) FROM usage_turns WHERE ended > ?1")?;
    Ok(sum.query_row([now - DAY], |row| row.get(0))?)
}

impl Agents {
    /// Why no helper starts here now. For the agent that asks.
    pub async fn no_helpers(&self) -> Result<(), String> {
        let limits = self.rules.get().limits;
        if limits == Limits::default() {
            return Ok(());
        }
        let reached = self
            .store
            .read(move |conn| limits.reached(conn, now_ms()))
            .await;
        match reached {
            Ok(None) => Ok(()),
            Ok(Some(limit)) => Err(format!(
                "{} is reached on this server, so no helper starts. Do it yourself, or tell \
                 the user",
                limit.words
            )),
            Err(error) => {
                log(format_args!("cannot read what was used: {error:#}"));
                Err("ADE cannot read how much was used. Try again".to_owned())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_limits_that_make_sense_should_be_taken() {
        for good in [
            json!({ "hours": null, "cost": null }),
            json!({ "hours": 1, "cost": null }),
            json!({ "hours": 1000, "cost": { "amount": 20.5, "currency": "USD" } }),
            json!(null),
        ] {
            assert_eq!(check(LIMITS, &good), Ok(()), "{good}");
        }
        for bad in [
            json!({ "hours": 0, "cost": null }),
            json!({ "hours": 1001, "cost": null }),
            json!({ "hours": 1.5, "cost": null }),
            json!({ "hours": -1, "cost": null }),
            json!({ "hours": null, "cost": { "amount": 0, "currency": "USD" } }),
            json!({ "hours": null, "cost": { "amount": 5, "currency": "" } }),
            json!({ "hours": null, "cost": { "amount": 5, "currency": "U D" } }),
            json!({ "hour": 5 }),
            json!("none"),
        ] {
            assert!(check(LIMITS, &bad).is_err(), "{bad}");
        }
        assert!(check(EDITS, &json!("setup")).is_ok());
        assert!(check(EDITS, &json!("sometimes")).is_err());
        assert!(check("setting/other", &json!({ "a": 1 })).is_ok());
    }

    #[test]
    fn a_limit_should_count_only_its_own_time_and_currency() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(crate::usage::SCHEMA).unwrap();
        let now = 100 * DAY;
        let turn = |ended: i64, ms: i64, micros: i64, currency: &str| {
            conn.execute(
                "INSERT INTO usage_turns (session, agent, project, project_name, helper, began,
                     ended, ms, micros, currency)
                 VALUES (1, 'a', 'p', 'p', 0, ?1, ?1, ?2, ?3, ?4)",
                (ended, ms, micros, currency),
            )
            .unwrap();
        };
        turn(now - 25 * HOUR, 5 * HOUR, 4_000_000, "USD");
        turn(now - 31 * DAY, HOUR, 90_000_000, "USD");
        turn(now - HOUR, 2 * HOUR, 90_000_000, "EUR");
        let limit = |hours: u32, amount: f64| {
            let cost = Some(Cost {
                amount,
                currency: "USD".to_owned(),
            });
            let hours = Some(hours);
            let full = Limits { hours, cost }.reached(&conn, now).unwrap();
            full.map(|full| (full.words, (full.until - now) / HOUR))
        };
        assert_eq!(limit(3, 5.0), None);
        let hours = "The limit of 2 hours of work in 24 hours";
        assert_eq!(limit(2, 5.0), Some((hours.to_owned(), 23)));
        let cost = "The limit of 4 USD in 30 days";
        assert_eq!(limit(3, 4.0), Some((cost.to_owned(), 30 * 24 - 25)));
        assert_eq!(Limits::default().reached(&conn, now).unwrap(), None);
        let used = Limits::default().used(&conn, now).unwrap();
        let costs: Vec<_> = (used.costs.iter())
            .map(|c| (c.currency.as_str(), c.amount))
            .collect();
        assert_eq!(costs, [("EUR", 90.0), ("USD", 4.0)]);
        assert_eq!((used.ms, used.reached), (2 * HOUR, None));
    }
}
