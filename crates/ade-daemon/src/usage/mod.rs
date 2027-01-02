//! How much the agents worked: time, turns, tokens and cost. `docs/usage.md` is the contract.
//! Each turn that ended has one line, with no text of the user. An agent that doesn't say
//! something leaves a gap, which is never 0.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;

use crate::App;
use crate::acp;
use crate::describe::visible_line;
use crate::http::Failure;
use crate::schedules::when::zone;
use crate::store::{Entry, now_ms};

mod read;

pub const SCHEMA: &str = "
-- One for each turn. session is the number of the session, and model the one that was chosen in it.
-- micros is the cost in millionths of the currency. Nothing when the agent did not say one.
CREATE TABLE IF NOT EXISTS usage_turns (
    num          INTEGER PRIMARY KEY,
    session      INTEGER NOT NULL,
    agent        TEXT NOT NULL,
    project      TEXT NOT NULL,
    project_name TEXT NOT NULL,
    helper       INTEGER NOT NULL,
    began        INTEGER NOT NULL,
    ended        INTEGER NOT NULL,
    ms           INTEGER NOT NULL,
    model        TEXT,
    micros       INTEGER,
    currency     TEXT
);
CREATE INDEX IF NOT EXISTS usage_turns_by_end ON usage_turns (ended);
CREATE INDEX IF NOT EXISTS usage_turns_by_session ON usage_turns (session, num);
-- One for each model that the agent named in a turn. input is what did not come from the cache.
CREATE TABLE IF NOT EXISTS usage_tokens (
    turn   INTEGER NOT NULL,
    model  TEXT,
    input  INTEGER,
    cached INTEGER,
    output INTEGER,
    total  INTEGER
);
CREATE INDEX IF NOT EXISTS usage_tokens_by_turn ON usage_tokens (turn);
-- The last cost that an agent said for its whole session.
CREATE TABLE IF NOT EXISTS usage_costs (
    session  INTEGER PRIMARY KEY,
    micros   INTEGER NOT NULL,
    currency TEXT NOT NULL
);
";

/// More than this in one report is not true.
const MAX_TOKENS: u64 = 1_000_000_000_000;
const MAX_AMOUNT: f64 = 1e9;
/// More models than this in one turn count as not named.
const MAX_MODELS: usize = 20;
const MAX_MODEL: usize = 100;
const MAX_CURRENCY: usize = 12;

/// What one report says. Nothing where the agent said nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Tokens {
    input: Option<i64>,
    cached: Option<i64>,
    output: Option<i64>,
    total: Option<i64>,
}

/// Adds a number that can be missing. What is there stays there.
fn add(sum: &mut Option<i64>, more: Option<i64>) {
    if let Some(more) = more {
        *sum = Some(sum.unwrap_or_default().saturating_add(more));
    }
}

impl Tokens {
    /// From `token_usage`, where the cache is a part of the input.
    fn of_calls(usage: &acp::Usage) -> Self {
        let number = |n: Option<u64>| n.map(|n| n.min(MAX_TOKENS) as i64);
        let (input, cached) = (number(usage.input_tokens), number(usage.cached_read_tokens));
        let output = number(usage.output_tokens);
        Self {
            input: input.map(|input| (input - cached.unwrap_or_default()).max(0)),
            cached,
            output,
            total: number(usage.total_tokens).or(input.zip(output).map(|(i, o)| i + o)),
        }
    }

    /// From the end of a turn. Agents filled this in two ways, and only the total tells which.
    fn of_turn(usage: &acp::Usage) -> Self {
        let known = |n: Option<u64>| n.unwrap_or_default().min(MAX_TOKENS);
        let (input, output) = (known(usage.input_tokens), known(usage.output_tokens));
        let (cached, written) = (
            known(usage.cached_read_tokens),
            known(usage.cached_write_tokens),
        );
        let apart = input + output + cached + written;
        let total = known(usage.total_tokens);
        let is_apart = total == apart || total == apart + known(usage.thought_tokens);
        if total == input + output || (usage.total_tokens.is_none() && cached + written == 0) {
            Self::of_calls(usage)
        } else if is_apart {
            Self {
                input: Some((input + written) as i64),
                cached: Some(cached as i64),
                output: Some((total - input - cached - written) as i64),
                total: Some(total as i64),
            }
        } else {
            Self {
                total: usage.total_tokens.map(|_| total as i64),
                ..Self::default()
            }
        }
    }

    fn add(&mut self, more: &Self) {
        add(&mut self.input, more.input);
        add(&mut self.cached, more.cached);
        add(&mut self.output, more.output);
        add(&mut self.total, more.total);
    }
}

/// What the agent said since the last turn ended.
#[derive(Debug, Default)]
pub struct Meter {
    tokens: Vec<(Option<String>, Tokens)>,
    /// Of the whole session.
    cost: Option<(i64, String)>,
}

/// What a turn used, for its line.
#[derive(Debug)]
pub struct Used {
    /// How long the agent worked. Nothing for what came after a turn.
    pub ms: Option<i64>,
    tokens: Vec<(Option<String>, Tokens)>,
    cost: Option<(i64, String)>,
}

impl Meter {
    pub fn calls(&mut self, model: Option<&str>, usage: &acp::Usage) {
        let model = model.map(|model| visible_line(model.trim()));
        let model = model.filter(|model| !model.is_empty());
        let model = model.map(|model| model.chars().take(MAX_MODEL).collect());
        self.count(model, Tokens::of_calls(usage));
    }

    /// Only from an agent that did not say the tokens of each call.
    pub fn turn(&mut self, usage: &acp::Usage) {
        if self.tokens.is_empty() {
            self.count(None, Tokens::of_turn(usage));
        }
    }

    fn count(&mut self, model: Option<String>, tokens: Tokens) {
        if tokens == Tokens::default() {
            return;
        }
        let is_full = self.tokens.len() >= MAX_MODELS;
        let known = self.tokens.iter().any(|(name, _)| *name == model);
        let model = model.filter(|_| known || !is_full);
        match self.tokens.iter_mut().find(|(name, _)| *name == model) {
            Some((_, sum)) => sum.add(&tokens),
            None => self.tokens.push((model, tokens)),
        }
    }

    /// The cost of the whole session until now.
    pub fn cost(&mut self, amount: f64, currency: &str) {
        let is_word = currency.bytes().all(|b| b.is_ascii_alphanumeric());
        let fits = (1..=MAX_CURRENCY).contains(&currency.len()) && is_word;
        if fits && (0.0..=MAX_AMOUNT).contains(&amount) {
            let micros = (amount * 1e6).round() as i64;
            self.cost = Some((micros, currency.to_owned()));
        }
    }

    /// With the time of a turn that ended. Nothing when there is nothing to save.
    pub fn take(&mut self, ms: Option<i64>) -> Option<Used> {
        let Self { tokens, cost } = std::mem::take(self);
        let is_empty = ms.is_none() && tokens.is_empty() && cost.is_none();
        (!is_empty).then_some(Used { ms, tokens, cost })
    }
}

/// A new session of the agent begins to count at 0.
pub fn begin(conn: &Connection, session: i64) -> Result<()> {
    conn.prepare_cached("INSERT OR REPLACE INTO usage_costs VALUES (?1, 0, '')")?
        .execute([session])?;
    Ok(())
}

/// Writes the line of a turn, or adds to the last one what came after it.
pub fn note(conn: &Connection, entry: &Entry, used: &Used, now: i64) -> Result<()> {
    let session = &entry.session;
    let turn = match used.ms {
        Some(ms) => {
            let began = entry.turn.as_ref().map(|last| last.turn.started_at);
            let began = began.unwrap_or(now).min(now);
            let is_helper = session.asker.is_some() && !session.side
                || session.link.as_ref().is_some_and(|link| link.helper);
            conn.prepare_cached(
                "INSERT INTO usage_turns
                     (session, agent, project, project_name, helper, began, ended, ms, model)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?
            .execute(params![
                entry.num,
                session.agent,
                entry.project_key.as_ref().unwrap_or(&session.project),
                session.project,
                is_helper,
                began,
                now,
                ms.clamp(0, now - began),
                session.model,
            ])?;
            Some(conn.last_insert_rowid())
        }
        None => conn
            .prepare_cached("SELECT MAX(num) FROM usage_turns WHERE session = ?1")?
            .query_row([entry.num], |row| row.get(0))?,
    };
    let added = match &used.cost {
        Some((micros, currency)) => added_cost(conn, entry.num, *micros, currency)?,
        None => None,
    };
    let Some(turn) = turn else {
        return Ok(());
    };
    for (model, tokens) in &used.tokens {
        conn.prepare_cached("INSERT INTO usage_tokens VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?
            .execute(params![
                turn,
                model,
                tokens.input,
                tokens.cached,
                tokens.output,
                tokens.total
            ])?;
    }
    if let (Some(micros), Some((_, currency))) = (added, &used.cost) {
        // One turn has one currency.
        conn.prepare_cached(
            "UPDATE usage_turns SET micros = COALESCE(micros, 0) + ?2, currency = ?3
             WHERE num = ?1 AND COALESCE(currency, ?3) = ?3",
        )?
        .execute(params![turn, micros, currency])?;
    }
    Ok(())
}

/// What a session costs more than the last time. Nothing when nobody can know that.
fn added_cost(conn: &Connection, session: i64, micros: i64, currency: &str) -> Result<Option<i64>> {
    // An agent that knows no price says 0.
    if micros == 0 {
        return Ok(None);
    }
    let last: Option<(i64, String)> = conn
        .prepare_cached("SELECT micros, currency FROM usage_costs WHERE session = ?1")?
        .query_row([session], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    conn.prepare_cached("INSERT OR REPLACE INTO usage_costs VALUES (?1, ?2, ?3)")?
        .execute(params![session, micros, currency])?;
    Ok(last.map(|(last, before)| {
        let goes_on = (before.is_empty() || before == currency) && micros >= last;
        // Otherwise the agent began again.
        if goes_on { micros - last } else { micros }
    }))
}

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/usage", get(usage))
        .route("/usage/year", get(year))
}

fn bad(problem: impl Into<String>) -> Failure {
    Failure(StatusCode::BAD_REQUEST, problem.into())
}

fn names(app: &App) -> HashMap<String, String> {
    let agents = app.agents.list().into_iter();
    agents
        .map(|(id, known)| (id, known.program.name.clone()))
        .collect()
}

async fn usage(
    State(app): State<Arc<App>>,
    Query(wanted): Query<OfDays>,
) -> Result<Json<read::Usage>, Failure> {
    let zone = zone(&wanted.zone).map_err(bad)?;
    if ![1, 7, 30, 90].contains(&wanted.days) {
        return Err(bad("Choose 1, 7, 30 or 90 days"));
    }
    let names = names(&app);
    let read = app.store.read(move |conn| {
        let bars = read::bars(&zone, wanted.days, now_ms())?;
        read::usage(conn, &bars, &names)
    });
    Ok(Json(read.await?))
}

#[derive(Deserialize)]
struct OfDays {
    zone: String,
    days: u16,
}

#[derive(Deserialize)]
struct OfYear {
    zone: String,
    year: i16,
}

async fn year(
    State(app): State<Arc<App>>,
    Query(wanted): Query<OfYear>,
) -> Result<Json<read::Year>, Failure> {
    let zone = zone(&wanted.zone).map_err(bad)?;
    if !(2020..=2200).contains(&wanted.year) {
        return Err(bad("There is nothing of this year"));
    }
    let names = names(&app);
    let read = app
        .store
        .read(move |conn| read::year(conn, &zone, wanted.year, &names));
    Ok(Json(read.await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(total: u64, input: u64, output: u64, cached: u64, written: u64) -> acp::Usage {
        acp::Usage {
            total_tokens: Some(total),
            input_tokens: Some(input),
            output_tokens: Some(output),
            cached_read_tokens: Some(cached),
            cached_write_tokens: Some(written),
            thought_tokens: None,
        }
    }

    fn all(tokens: Tokens) -> [Option<i64>; 4] {
        [tokens.input, tokens.cached, tokens.output, tokens.total]
    }

    #[test]
    fn a_turn_should_count_the_cache_once_in_both_ways_to_say_it() {
        let same = [Some(10), Some(30), Some(10), Some(50)];
        assert_eq!(all(Tokens::of_turn(&report(50, 40, 10, 30, 0))), same);
        assert_eq!(all(Tokens::of_turn(&report(50, 10, 10, 30, 0))), same);
        let written = [Some(15), Some(30), Some(10), Some(55)];
        assert_eq!(all(Tokens::of_turn(&report(55, 10, 10, 30, 5))), written);
        let strange = [None, None, None, Some(99)];
        assert_eq!(all(Tokens::of_turn(&report(99, 10, 10, 30, 5))), strange);
    }

    #[test]
    fn what_is_not_said_should_stay_a_gap() {
        let only_total = acp::Usage {
            total_tokens: Some(70),
            ..acp::Usage::default()
        };
        let gaps = [None, None, None, Some(70)];
        assert_eq!(all(Tokens::of_calls(&only_total)), gaps);
        let mut meter = Meter::default();
        meter.turn(&acp::Usage::default());
        assert!(meter.take(None).is_none());
        assert!(meter.take(Some(5)).unwrap().tokens.is_empty());
    }

    #[test]
    fn the_end_of_a_turn_should_not_count_again_what_its_calls_said() {
        let mut meter = Meter::default();
        meter.calls(Some("big"), &report(50, 40, 10, 30, 0));
        meter.calls(Some(" big "), &report(50, 40, 10, 30, 0));
        meter.calls(None, &report(5, 4, 1, 0, 0));
        meter.turn(&report(105, 84, 21, 60, 0));
        let used = meter.take(Some(1)).unwrap();
        let totals: Vec<_> = used
            .tokens
            .iter()
            .map(|(model, tokens)| (model.as_deref(), tokens.total))
            .collect();
        assert_eq!(totals, [(Some("big"), Some(100)), (None, Some(5))]);
    }

    #[test]
    fn an_agent_should_not_fill_the_disk_with_models_or_count_without_end() {
        let mut meter = Meter::default();
        for model in 0..100 {
            meter.calls(Some(&format!("m{model}")), &report(3, 2, 1, 0, 0));
        }
        meter.calls(None, &report(u64::MAX, u64::MAX, 0, 0, 0));
        let used = meter.take(None).unwrap();
        assert_eq!(used.tokens.len(), MAX_MODELS + 1);
        assert_eq!(
            used.tokens.last().unwrap().1.total,
            Some(240 + MAX_TOKENS as i64)
        );
        for (amount, currency) in [(-1.0, "USD"), (1e12, "USD"), (1.0, ""), (1.0, "U\u{202e}S")] {
            meter.cost(amount, currency);
        }
        assert!(meter.take(None).is_none());
    }

    #[test]
    fn a_turn_should_cost_what_was_added() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        let added = |micros, currency| added_cost(&conn, 1, micros, currency).unwrap();
        // Nobody knows what it was before.
        assert_eq!(added(500, "USD"), None);
        assert_eq!(added(700, "USD"), Some(200));
        assert_eq!(added(700, "USD"), Some(0));
        // No price, and then again one.
        assert_eq!(added(0, "USD"), None);
        assert_eq!(added(900, "USD"), Some(200));
        // It began again.
        assert_eq!(added(100, "USD"), Some(100));
        assert_eq!(added(300, "credits"), Some(300));
        begin(&conn, 1).unwrap();
        assert_eq!(added(40, "USD"), Some(40));
    }
}
