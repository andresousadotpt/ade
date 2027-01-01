//! Adds up the lines of turns.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::{Context, Result};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use rusqlite::{Connection, params};
use serde::Serialize;

use super::Tokens;

/// More sessions than this are only in the sums.
const MAX_SESSIONS: usize = 100;
const HOUR: i64 = 3_600_000;

#[derive(Debug, Serialize)]
pub struct Cost {
    currency: String,
    amount: f64,
}

#[derive(Debug, Serialize)]
pub struct Sum {
    sessions: usize,
    turns: i64,
    ms: i64,
    input: Option<i64>,
    cached: Option<i64>,
    output: Option<i64>,
    tokens: Option<i64>,
    /// Empty when no agent said one.
    costs: Vec<Cost>,
}

#[derive(Debug, Serialize)]
pub struct OfAgent {
    agent: String,
    #[serde(flatten)]
    sum: Sum,
}

#[derive(Debug, Serialize)]
pub struct Bar {
    at: i64,
    /// A session with two agents counts once here.
    total: Sum,
    agents: Vec<OfAgent>,
}

/// How many turns have no report.
#[derive(Debug, Default, Serialize)]
pub struct Gaps {
    tokens: i64,
    cost: i64,
}

#[derive(Debug, Serialize)]
pub struct Agent {
    id: String,
    name: String,
    gaps: Gaps,
    #[serde(flatten)]
    sum: Sum,
}

#[derive(Debug, Serialize)]
pub struct Project {
    id: String,
    name: String,
    #[serde(flatten)]
    sum: Sum,
}

#[derive(Debug, Serialize)]
pub struct Session {
    id: String,
    title: String,
    agent: String,
    #[serde(flatten)]
    sum: Sum,
}

#[derive(Debug, Serialize)]
pub struct Model {
    /// Nothing when nobody knows it.
    name: Option<String>,
    /// The agent did not say one, so it is the one that was chosen in the session.
    chosen: bool,
    #[serde(flatten)]
    sum: Sum,
}

#[derive(Debug, Serialize)]
pub struct Usage {
    since: Option<i64>,
    total: Sum,
    bars: Vec<Bar>,
    agents: Vec<Agent>,
    projects: Vec<Project>,
    sessions: Vec<Session>,
    models: Vec<Model>,
}

/// The line of a turn.
struct Line {
    session: i64,
    agent: String,
    project: String,
    project_name: String,
    helper: bool,
    began: i64,
    ended: i64,
    ms: i64,
    chosen: Option<String>,
    cost: Option<(i64, String)>,
    tokens: Vec<(Option<String>, Tokens)>,
}

impl Line {
    /// The model of some tokens, and whether it is only the chosen one.
    fn named(&self, model: Option<&String>) -> (Option<String>, bool) {
        match model {
            Some(model) => (Some(model.clone()), false),
            None => (self.chosen.clone(), self.chosen.is_some()),
        }
    }

    /// The model with the most tokens.
    fn main_model(&self) -> (Option<String>, bool) {
        let most = self.tokens.iter().max_by_key(|(_, tokens)| tokens.total);
        self.named(most.and_then(|(model, _)| model.as_ref()))
    }
}

#[derive(Default)]
struct Adder {
    sessions: HashSet<i64>,
    turns: i64,
    ms: i64,
    tokens: Tokens,
    costs: BTreeMap<String, i64>,
}

impl Adder {
    fn turn(&mut self, line: &Line) {
        self.sessions.insert(line.session);
        self.turns += 1;
        self.ms += line.ms;
        if let Some((micros, currency)) = &line.cost {
            match self.costs.get_mut(currency) {
                Some(sum) => *sum = sum.saturating_add(*micros),
                None => drop(self.costs.insert(currency.clone(), *micros)),
            }
        }
    }

    fn all(&mut self, line: &Line) {
        self.turn(line);
        for (_, tokens) in &line.tokens {
            self.tokens.add(tokens);
        }
    }

    /// The most first: the cost, then the tokens, then the time.
    fn size(&self) -> (i64, i64, i64) {
        let cost = self.costs.values().max().copied().unwrap_or_default();
        (cost, self.tokens.total.unwrap_or_default(), self.ms)
    }

    fn sum(self) -> Sum {
        let costs = self.costs.into_iter().map(|(currency, micros)| Cost {
            currency,
            amount: micros as f64 / 1e6,
        });
        Sum {
            sessions: self.sessions.len(),
            turns: self.turns,
            ms: self.ms,
            input: self.tokens.input,
            cached: self.tokens.cached,
            output: self.tokens.output,
            tokens: self.tokens.total,
            costs: costs.collect(),
        }
    }
}

fn biggest_first<K>(all: HashMap<K, Adder>) -> Vec<(K, Adder)> {
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_by_key(|(_, adder)| std::cmp::Reverse(adder.size()));
    all
}

/// Calls `each` with the lines of the turns that ended in this time.
fn lines(conn: &Connection, from: i64, to: i64, mut each: impl FnMut(&Line)) -> Result<()> {
    let mut statement = conn.prepare_cached(
        "SELECT t.num, t.session, t.agent, t.project, t.project_name, t.helper, t.began, t.ended,
             t.ms, t.model, t.micros, t.currency,
             u.turn, u.model, u.input, u.cached, u.output, u.total
         FROM usage_turns t LEFT JOIN usage_tokens u ON u.turn = t.num
         WHERE t.ended >= ?1 AND t.ended < ?2
         ORDER BY t.ended, t.num",
    )?;
    let mut rows = statement.query(params![from, to])?;
    let mut open: Option<(i64, Line)> = None;
    while let Some(row) = rows.next()? {
        let num = row.get(0)?;
        if open.as_ref().is_none_or(|(last, _)| *last != num) {
            let cost: Option<i64> = row.get(10)?;
            let currency: Option<String> = row.get(11)?;
            let line = Line {
                session: row.get(1)?,
                agent: row.get(2)?,
                project: row.get(3)?,
                project_name: row.get(4)?,
                helper: row.get(5)?,
                began: row.get(6)?,
                ended: row.get(7)?,
                ms: row.get(8)?,
                chosen: row.get(9)?,
                cost: cost.zip(currency),
                tokens: Vec::new(),
            };
            if let Some((_, done)) = open.replace((num, line)) {
                each(&done);
            }
        }
        let is_report = row.get::<_, Option<i64>>(12)?.is_some();
        if let Some((_, line)) = open.as_mut().filter(|_| is_report) {
            let tokens = Tokens {
                input: row.get(14)?,
                cached: row.get(15)?,
                output: row.get(16)?,
                total: row.get(17)?,
            };
            line.tokens.push((row.get(13)?, tokens));
        }
    }
    if let Some((_, done)) = open {
        each(&done);
    }
    Ok(())
}

fn since(conn: &Connection) -> Result<Option<i64>> {
    Ok(conn.query_row("SELECT MIN(ended) FROM usage_turns", [], |row| row.get(0))?)
}

fn midnight(day: Date, zone: &TimeZone) -> Result<i64> {
    let start = day.to_zoned_datetime(zone.clone())?;
    Ok(start.timestamp().as_millisecond())
}

/// Where each bar starts, and the end of the last one.
pub fn bars(zone: &TimeZone, days: u16, now: i64) -> Result<Vec<i64>> {
    let now = Timestamp::from_millisecond(now)?.to_zoned_datetime(zone.clone());
    if days == 1 {
        let hour = now
            .with()
            .minute(0)
            .second(0)
            .subsec_nanosecond(0)
            .build()?;
        let hour = hour.timestamp().as_millisecond();
        return Ok((-23..=1).map(|back| hour + back * HOUR).collect());
    }
    let first = 1 - i64::from(days);
    let starts = (first..=1).map(|day| midnight(now.date().checked_add(day.days())?, zone));
    starts.collect()
}

pub fn usage(conn: &Connection, bars: &[i64], names: &HashMap<String, String>) -> Result<Usage> {
    let (from, to) = (
        *bars.first().context("no bars")?,
        *bars.last().context("no bars")?,
    );
    let mut total = Adder::default();
    let mut in_bars: Vec<(Adder, BTreeMap<String, Adder>)> = Vec::new();
    in_bars.resize_with(bars.len() - 1, Default::default);
    let mut agents: HashMap<String, Adder> = HashMap::new();
    let mut gaps: HashMap<String, Gaps> = HashMap::new();
    let mut projects: HashMap<String, Adder> = HashMap::new();
    let mut project_names: HashMap<String, String> = HashMap::new();
    let mut sessions: HashMap<(i64, String), Adder> = HashMap::new();
    let mut models: HashMap<(Option<String>, bool), Adder> = HashMap::new();
    lines(conn, from, to, |line| {
        total.all(line);
        let at = bars.partition_point(|start| *start <= line.ended) - 1;
        let (of_all, of_agents) = &mut in_bars[at];
        of_all.all(line);
        let of_agent = of_agents.entry(line.agent.clone()).or_default();
        of_agent.all(line);
        agents.entry(line.agent.clone()).or_default().all(line);
        let gap = gaps.entry(line.agent.clone()).or_default();
        gap.tokens += i64::from(line.tokens.is_empty());
        gap.cost += i64::from(line.cost.is_none());
        projects.entry(line.project.clone()).or_default().all(line);
        project_names.insert(line.project.clone(), line.project_name.clone());
        let of_session = (line.session, line.agent.clone());
        sessions.entry(of_session).or_default().all(line);
        models.entry(line.main_model()).or_default().turn(line);
        for (model, tokens) in &line.tokens {
            let of_model = models.entry(line.named(model.as_ref())).or_default();
            of_model.tokens.add(tokens);
            of_model.sessions.insert(line.session);
        }
    })?;

    let name = |id: &str| names.get(id).cloned().unwrap_or_else(|| id.to_owned());
    let mut found = conn.prepare_cached("SELECT id, title FROM sessions WHERE num = ?1")?;
    let sessions = biggest_first(sessions).into_iter().take(MAX_SESSIONS);
    let sessions = sessions.map(|((num, agent), adder)| {
        let known = found.query_row([num], |row| Ok((row.get(0)?, row.get(1)?)));
        let (id, title) = known?;
        Ok(Session {
            id,
            title,
            agent,
            sum: adder.sum(),
        })
    });
    let sessions = sessions.collect::<Result<_>>()?;
    let in_bars = bars.iter().zip(in_bars).map(|(at, (total, agents))| Bar {
        at: *at,
        total: total.sum(),
        agents: agents
            .into_iter()
            .map(|(agent, adder)| OfAgent {
                agent,
                sum: adder.sum(),
            })
            .collect(),
    });
    Ok(Usage {
        since: since(conn)?,
        total: total.sum(),
        bars: in_bars.collect(),
        agents: biggest_first(agents)
            .into_iter()
            .map(|(id, adder)| Agent {
                name: name(&id),
                gaps: gaps.remove(&id).unwrap_or_default(),
                id,
                sum: adder.sum(),
            })
            .collect(),
        projects: biggest_first(projects)
            .into_iter()
            .map(|(id, adder)| Project {
                name: project_names.remove(&id).unwrap_or_default(),
                id,
                sum: adder.sum(),
            })
            .collect(),
        sessions,
        models: biggest_first(models)
            .into_iter()
            .map(|((name, chosen), adder)| Model {
                name,
                chosen,
                sum: adder.sum(),
            })
            .collect(),
    })
}

/// Counts of sessions. Each one counts once in each of them.
#[derive(Debug, Serialize)]
pub struct Count {
    id: String,
    name: String,
    sessions: usize,
}

#[derive(Debug, Serialize)]
pub struct Year {
    since: Option<i64>,
    days: Vec<usize>,
    hours: Vec<i64>,
    months: Vec<usize>,
    sessions: usize,
    ms: i64,
    helpers: usize,
    agents: Vec<Count>,
    projects: Vec<Count>,
}

pub fn year(
    conn: &Connection,
    zone: &TimeZone,
    year: i16,
    names: &HashMap<String, String>,
) -> Result<Year> {
    let first = Date::new(year, 1, 1)?;
    let days: i32 = first.days_in_year().into();
    let starts: Result<Vec<_>> = (0..=days)
        .map(|day| midnight(first.checked_add(day.days())?, zone))
        .collect();
    let starts = starts?;
    let (from, to) = (starts[0], starts[days as usize]);
    let mut in_days = vec![BTreeSet::new(); days as usize];
    let mut hours = vec![0; 24];
    let mut ms = 0;
    let (mut all, mut helpers) = (HashSet::new(), HashSet::new());
    type Of = HashMap<String, (String, HashSet<i64>)>;
    let (mut agents, mut projects) = (Of::new(), Of::new());
    lines(conn, from, to, |line| {
        let session = line.session;
        in_days[starts.partition_point(|start| *start <= line.ended) - 1].insert(session);
        if let Ok(began) = Timestamp::from_millisecond(line.began) {
            hours[began.to_zoned_datetime(zone.clone()).hour() as usize] += 1;
        }
        ms += line.ms;
        all.insert(session);
        if line.helper {
            helpers.insert(session);
        }
        let agent = agents.entry(line.agent.clone()).or_insert_with(|| {
            let name = names.get(&line.agent).unwrap_or(&line.agent);
            (name.clone(), HashSet::new())
        });
        agent.1.insert(session);
        let project = projects.entry(line.project.clone()).or_default();
        project.0.clone_from(&line.project_name);
        project.1.insert(session);
    })?;
    let mut months = vec![BTreeSet::<i64>::new(); 12];
    for (day, sessions) in in_days.iter().enumerate() {
        let month = first.checked_add((day as i32).days())?.month();
        months[month as usize - 1].extend(sessions);
    }
    let counts = |of: Of| {
        let mut counts: Vec<_> = of
            .into_iter()
            .map(|(id, (name, sessions))| Count {
                id,
                name,
                sessions: sessions.len(),
            })
            .collect();
        counts.sort_by(|a, b| b.sessions.cmp(&a.sessions).then(a.name.cmp(&b.name)));
        counts
    };
    Ok(Year {
        since: since(conn)?,
        days: in_days.iter().map(BTreeSet::len).collect(),
        hours,
        months: months.iter().map(BTreeSet::len).collect(),
        sessions: all.len(),
        ms,
        helpers: helpers.len(),
        agents: counts(agents),
        projects: counts(projects),
    })
}
