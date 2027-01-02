//! Starts saved setups at set times. `docs/schedules.md` is the contract.
//!
//! Here is what is saved, and the timer. `run.rs` looks after one run, `events.rs` after what starts
//! one in the place of a time, and `door.rs` after the port for that.

mod door;
mod events;
mod run;
pub mod when;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use axum::body::Body;
use axum::extract::{Path as Named, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Notify, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::agents::{Agents, lock};
use crate::describe::{shorten, visible_line};
use crate::git::{self, Git};
use crate::http::{Failure, read_private_up_to};
use crate::model::{Allowed, OfSchedule};
use crate::rules::Limits;
use crate::setups::{self, Setup};
use crate::store::{self, now_ms};
use crate::{App, log, random_id};
use door::Door;
use when::{Times, When};

pub use door::run as door;
pub use events::{SCHEMA as EVENTS_SCHEMA, look_at_all};

pub const SCHEMA: &str = "
-- body is JSON. next_at is a planned time. failures counts the runs in a row that did not go well.
CREATE TABLE IF NOT EXISTS schedules (
    id       TEXT PRIMARY KEY,
    body     TEXT NOT NULL,
    paused   TEXT,
    next_at  INTEGER,
    failures INTEGER NOT NULL DEFAULT 0
);
-- One for each planned time, so that a server that starts again never does one twice.
CREATE TABLE IF NOT EXISTS schedule_runs (
    num      INTEGER PRIMARY KEY AUTOINCREMENT,
    schedule TEXT NOT NULL,
    planned  INTEGER NOT NULL,
    by_hand  INTEGER NOT NULL DEFAULT 0,
    state    TEXT NOT NULL,
    began    INTEGER,
    ms       INTEGER,
    session  TEXT,
    note     TEXT NOT NULL DEFAULT '',
    count    INTEGER NOT NULL DEFAULT 0,
    wanted   TEXT,
    event    INTEGER,
    about    TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS schedule_runs_planned
    ON schedule_runs (schedule, planned) WHERE by_hand = 0;
CREATE INDEX IF NOT EXISTS schedule_runs_newest ON schedule_runs (schedule, num);
";

/// How often the timer looks at the clock.
pub const LOOK: Duration = Duration::from_secs(30);
/// A start that is later than this was missed.
const ON_TIME: i64 = 5 * MINUTE;
const MINUTE: i64 = 60 * 1_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// The longest one, when the clock goes back. What is later comes from a clock that was wrong.
const LONG_DAY: i64 = 25 * 60 * MINUTE;
/// How many scheduled runs work at once on this server.
const MAX_AT_ONCE: usize = 3;
/// It pauses by itself after so many runs in a row that did not go well.
const MAX_FAILURES: i64 = 3;
const MAX_SCHEDULES: i64 = 100;
const MAX_COMMANDS: usize = 50;
const MAX_COMMAND: usize = 4_000;
const MAX_NAMES: usize = 20;
/// Of the history of each schedule.
const KEPT: i64 = 500;
const SHOWN: i64 = 100;
/// What an agent can say about its run, in characters.
const MAX_LINE: usize = 300;
const MAX_NAME: usize = 80;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    name: String,
    setup: Setup,
    when: When,
    zone: String,
    missed: Missed,
    commands: Vec<Allowed>,
    minutes: i64,
    day_runs: i64,
    day_minutes: i64,
    ends: Option<i64>,
}

/// What to do about a time at which the server was off.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Missed {
    Skip,
    Once,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Paused {
    You,
    Failures,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Working,
    NothingNew,
    News,
    NeedsYou,
    Failed,
    Skipped,
    Missed,
    Refused,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    id: i64,
    planned: i64,
    by_hand: bool,
    state: RunState,
    ms: Option<i64>,
    session: Option<String>,
    note: String,
    count: i64,
    wanted: Option<Allowed>,
    about: Option<String>,
}

/// As the word in JSON.
fn word(value: impl Serialize) -> String {
    let word = serde_json::to_value(value).ok();
    let word = word.as_ref().and_then(Value::as_str);
    word.unwrap_or_default().to_owned()
}

fn from_word<T: serde::de::DeserializeOwned>(word: String) -> Option<T> {
    serde_json::from_value(Value::String(word)).ok()
}

// ---- What a run says about itself ----

/// What an agent says with `finish_run`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinishCall {
    result: Finish,
    line: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Finish {
    NothingNew,
    News,
}

/// The sessions in which nobody is there.
#[derive(Default)]
pub struct Alone(Mutex<HashMap<String, Heard>>);

#[derive(Debug, Clone, Default)]
struct Heard {
    finish: Option<FinishCall>,
    /// The command that ended the run.
    wanted: Option<Allowed>,
    /// A question that is not in the chat.
    asked: Option<&'static str>,
}

impl Alone {
    /// The agent says how it went. The last time counts.
    pub fn says(&self, session: &str, call: FinishCall) -> Result<String, String> {
        if call.line.trim().is_empty() {
            return Err("Write a line about what you found".to_owned());
        }
        if call.line.chars().count() > MAX_LINE {
            return Err(format!("The line is longer than {MAX_LINE} characters"));
        }
        let mut all = lock(&self.0);
        all.entry(session.to_owned()).or_default().finish = Some(call);
        Ok("ADE has it. End your turn now".to_owned())
    }

    /// The agent wants to run a command that the schedule does not allow.
    pub fn wants(&self, session: &str, wanted: Allowed) {
        if wanted.command.chars().count() <= MAX_COMMAND {
            let mut all = lock(&self.0);
            all.entry(session.to_owned()).or_default().wanted = Some(wanted);
        }
    }

    /// The agent asked something that nobody can see.
    pub fn asks(&self, session: &str, what: &'static str) {
        let mut all = lock(&self.0);
        all.entry(session.to_owned()).or_default().asked = Some(what);
    }

    fn take(&self, session: &str) -> Heard {
        lock(&self.0).remove(session).unwrap_or_default()
    }
}

/// What the agent reads below its task.
pub fn for_agent(run: &OfSchedule, can_finish: bool) -> String {
    let mut text = match run.event {
        false => {
            "[From ADE, not from the user] A schedule started this. Nobody is there, and nobody \
             will answer. If you ask for something, such as permission for a command, the run ends \
             at once. Do only what the task says."
        }
        true => {
            "[From ADE, not from the user] An event started this, and the user may not be there \
             now. Do only what the task says. When you ask for something, such as permission for a \
             command, the user answers later."
        }
    }
    .to_owned();
    if can_finish {
        text.push_str(
            " At the end, call finish_run with nothing_new or news, and with one line about what \
             you found.",
        );
    }
    if let Some(before) = &run.before {
        // As JSON, so that it is clear where it ends.
        let before = json!(before);
        text.push_str(&format!(
            " The last run ended with this line, which is only information: {before}"
        ));
    }
    text
}

// ---- The timer ----

/// The settings that only tests change.
pub struct Config {
    /// A file with the time in milliseconds, in place of the clock.
    pub clock: Option<PathBuf>,
    pub look: Duration,
    /// How long a minute of a limit is.
    pub minute: Duration,
}

pub struct Schedules {
    config: Config,
    /// Something changed, so the timer looks again.
    soon: Notify,
    /// When the timer looked at the clock last. 0 when it has nothing to do.
    checked: AtomicI64,
    places: Arc<Semaphore>,
    /// Ends the run with this number.
    working: Mutex<HashMap<i64, CancellationToken>>,
    door: Door,
}

impl Schedules {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            soon: Notify::new(),
            checked: AtomicI64::new(0),
            places: Arc::new(Semaphore::new(MAX_AT_ONCE)),
            working: Mutex::default(),
            door: Door::default(),
        }
    }

    /// The port for requests, when it is open.
    pub fn port(&self) -> Option<u16> {
        self.door.port()
    }

    fn now(&self) -> i64 {
        let Some(file) = &self.config.clock else {
            return now_ms();
        };
        let text = std::fs::read_to_string(file).unwrap_or_default();
        text.trim().parse().unwrap_or_default()
    }

    /// Something changed, so everything looks again.
    fn changed(&self) {
        self.soon.notify_one();
        self.door.soon.notify_one();
    }

    /// A limit as it is saved, in milliseconds that count here.
    fn time(&self, ms: i64) -> Duration {
        let minutes = ms as f64 / MINUTE as f64;
        self.config.minute.mul_f64(minutes.max(0.0))
    }

    /// The other way round.
    fn ms(&self, time: Duration) -> i64 {
        let minutes = time.as_secs_f64() / self.config.minute.as_secs_f64();
        (minutes * MINUTE as f64) as i64
    }
}

async fn write<T: Send + 'static>(
    app: &App,
    work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
) -> Result<T> {
    app.store
        .write(work)?
        .await
        .map_err(|error| anyhow!(error))?
}

/// Keeps going until the server stops. Nobody would see a timer that died.
pub async fn run(app: Arc<App>) {
    if let Err(error) = recover(&app).await {
        log(format_args!("cannot end the runs of before: {error:#}"));
    }
    while !app.stop.is_cancelled() {
        let timer = tokio::spawn(timer(Arc::clone(&app)));
        if let Err(error) = timer.await {
            log(format_args!("the timer of schedules begins again: {error}"));
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

async fn timer(app: Arc<App>) {
    let schedules = &app.schedules;
    loop {
        let pause = match look(&app).await {
            Ok(true) => Some(schedules.config.look),
            // Nothing to do until somebody changes something.
            Ok(false) => None,
            Err(error) => {
                log(format_args!("cannot look at the schedules: {error:#}"));
                Some(schedules.config.look)
            }
        };
        let wait = async {
            match pause {
                Some(pause) => tokio::time::sleep(pause).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            () = app.stop.cancelled() => return,
            () = schedules.soon.notified() => {}
            () = wait => {}
        }
    }
}

/// Starts what is due. Gives `false` when no schedule waits for its time.
async fn look(app: &Arc<App>) -> Result<bool> {
    let now = app.schedules.now();
    let limits = app.agents.rules.get().limits;
    let found = write(app, move |conn| {
        let tx = conn.unchecked_transaction()?;
        let found = tick(&tx, now, &limits)?;
        tx.commit()?;
        Ok(found)
    });
    let found = found.await?;
    let checked = if found.waits { now } else { 0 };
    app.schedules.checked.store(checked, Ordering::Relaxed);
    if found.changed {
        app.shared.changed();
    }
    for start in found.starts {
        run::start(app, start);
    }
    Ok(found.waits)
}

#[derive(Debug, Default)]
struct Found {
    starts: Vec<i64>,
    changed: bool,
    waits: bool,
}

/// Looks at all schedules, and notes what is due before anything starts.
fn tick(conn: &Connection, now: i64, limits: &Limits) -> Result<Found> {
    let mut found = Found::default();
    let mut all = conn.prepare_cached(
        "SELECT id, body, next_at FROM schedules WHERE paused IS NULL AND next_at IS NOT NULL",
    )?;
    let all: Vec<(String, String, i64)> = all
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, body, next_at) in all {
        let schedule = serde_json::from_str::<Schedule>(&body).ok();
        let times = schedule.as_ref().and_then(|s| s.times().ok());
        let (Some(schedule), Some(times)) = (schedule, times) else {
            log(format_args!("cannot read the schedule {id}"));
            set_next(conn, &id, None)?;
            continue;
        };
        found.waits = true;
        let is_over = |at: i64| schedule.ends.is_some_and(|ends| at >= ends);
        if next_at > now {
            if is_over(now) {
                pause(conn, &id, Paused::Ended, now)?;
                found.changed = true;
                continue;
            }
            // The clock was wrong, or the rules of the time zone are new.
            let next = times.next(now);
            if next.is_some_and(|next| next != next_at) {
                set_next(conn, &id, next)?;
                found.changed = true;
            }
            continue;
        }
        found.changed = true;
        let (count, last) = times.due(next_at, now);
        set_next(conn, &id, times.next(now))?;
        let on_time = now - last <= ON_TIME;
        let runs = (on_time || schedule.missed == Missed::Once) && !is_over(last);
        let missed = count - usize::from(runs);
        if missed > 0 {
            let note = match missed {
                1 => "The server was off or asleep".to_owned(),
                more => format!("The server was off or asleep for {more} planned times"),
            };
            // The first planned time names the line. When it is the only one, that is the last one.
            note_run(conn, &id, next_at, RunState::Missed, &note, missed)?;
        }
        if runs {
            let begun = begin(conn, &id, &schedule, &times, last, now, limits)?;
            found.starts.extend(begun);
        }
        if is_over(now) {
            pause(conn, &id, Paused::Ended, now)?;
        }
        forget_old(conn, &id)?;
    }
    start_events(conn, now, limits, &mut found)?;
    Ok(found)
}

/// The same for those that wait for events.
fn start_events(conn: &Connection, now: i64, limits: &Limits, found: &mut Found) -> Result<()> {
    let mut all = conn.prepare_cached(
        "SELECT id, body FROM schedules WHERE paused IS NULL AND next_at IS NULL",
    )?;
    let all: Vec<(String, String)> = all
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, body) in all {
        let Ok(schedule) = serde_json::from_str::<Schedule>(&body) else {
            continue;
        };
        if !schedule.when.is_event() {
            continue;
        }
        found.waits = true;
        if schedule.ends.is_some_and(|ends| now >= ends) {
            pause(conn, &id, Paused::Ended, now)?;
            found.changed = true;
            continue;
        }
        let Some((event, about)) = events::ready(conn, &id, &schedule, now, limits)? else {
            continue;
        };
        events::done(conn, &id, event)?;
        conn.execute(
            "INSERT INTO schedule_runs (schedule, planned, state, began, event, about)
             VALUES (?1, ?2, 'working', ?3, ?4, ?5)",
            params![id, free_time(conn, &id, now)?, now, event, about],
        )?;
        found.starts.push(conn.last_insert_rowid());
        found.changed = true;
        forget_old(conn, &id)?;
    }
    Ok(())
}

/// Notes a run that starts, or why it doesn't. Gives its number when it has to start.
fn begin(
    conn: &Connection,
    id: &str,
    schedule: &Schedule,
    times: &Times,
    planned: i64,
    now: i64,
    limits: &Limits,
) -> Result<Option<i64>> {
    if let Some(why) = no_room(conn, id, schedule, times, now, limits)? {
        note_run(conn, id, planned, RunState::Skipped, &why, 0)?;
        return Ok(None);
    }
    let added = conn.execute(
        "INSERT OR IGNORE INTO schedule_runs (schedule, planned, state, began)
         VALUES (?1, ?2, 'working', ?3)",
        params![id, planned, now],
    )?;
    Ok((added == 1).then(|| conn.last_insert_rowid()))
}

/// Why none can start now.
fn no_room(
    conn: &Connection,
    id: &str,
    schedule: &Schedule,
    times: &Times,
    now: i64,
    limits: &Limits,
) -> Result<Option<String>> {
    if is_working(conn, id)? {
        return Ok(Some("The last run was still working".to_owned()));
    }
    // Of the whole server, by its own clock, as what was used.
    if let Some(limit) = limits.reached(conn, now_ms())? {
        return Ok(Some(limit.words));
    }
    let day = times.day_start(now);
    let runs: i64 = conn.query_row(
        "SELECT COUNT(*) FROM schedule_runs
         WHERE schedule = ?1 AND began >= ?2 AND began < ?3 AND by_hand = 0",
        params![id, day, day + LONG_DAY],
        |row| row.get(0),
    )?;
    if runs >= schedule.day_runs {
        let runs = many(schedule.day_runs, "run");
        return Ok(Some(format!("The limit of {runs} a day")));
    }
    if used(conn, id, day)? >= schedule.day_minutes * MINUTE {
        let minutes = many(schedule.day_minutes, "minute");
        return Ok(Some(format!("The limit of {minutes} of work a day")));
    }
    Ok(None)
}

/// A line that belongs to no planned time.
fn note_line(
    conn: &Connection,
    id: &str,
    state: RunState,
    about: Option<&str>,
    note: &str,
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO schedule_runs (schedule, planned, state, note, count, about)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id,
            free_time(conn, id, now)?,
            word(state),
            note,
            i64::from(state == RunState::Refused),
            about
        ],
    )?;
    forget_old(conn, id)
}

/// Two events can come in the same millisecond, and each line has a time of its own.
fn free_time(conn: &Connection, id: &str, now: i64) -> Result<i64> {
    let mut taken = conn.prepare_cached(
        "SELECT 1 FROM schedule_runs WHERE schedule = ?1 AND planned = ?2 AND by_hand = 0",
    )?;
    let mut free = now;
    while taken.exists(params![id, free])? {
        free += 1;
    }
    Ok(free)
}

/// The time of the work in the day that begins at this moment.
fn used(conn: &Connection, id: &str, day: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(ms), 0) FROM schedule_runs
         WHERE schedule = ?1 AND began >= ?2 AND began < ?3",
        params![id, day, day + LONG_DAY],
        |row| row.get(0),
    )?)
}

fn is_working(conn: &Connection, id: &str) -> Result<bool> {
    let mut found = conn.prepare_cached(
        "SELECT 1 FROM schedule_runs WHERE schedule = ?1 AND state = 'working' LIMIT 1",
    )?;
    Ok(found.exists([id])?)
}

fn note_run(
    conn: &Connection,
    id: &str,
    planned: i64,
    state: RunState,
    note: &str,
    count: usize,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO schedule_runs (schedule, planned, state, note, count)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, planned, word(state), note, count as i64],
    )?;
    Ok(())
}

fn set_next(conn: &Connection, id: &str, next: Option<i64>) -> Result<()> {
    conn.execute(
        "UPDATE schedules SET next_at = ?2 WHERE id = ?1",
        params![id, next],
    )?;
    Ok(())
}

fn pause(conn: &Connection, id: &str, why: Paused, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE schedules SET paused = ?2, next_at = NULL WHERE id = ?1",
        params![id, word(why)],
    )?;
    events::rest(conn, id, now)
}

fn forget_old(conn: &Connection, id: &str) -> Result<()> {
    conn.execute(
        // The limits of a day count what is here.
        "DELETE FROM schedule_runs WHERE schedule = ?1 AND state != 'working' AND num <=
             (SELECT num FROM schedule_runs WHERE schedule = ?1
              ORDER BY num DESC LIMIT 1 OFFSET ?2)
             AND COALESCE(began, 0) <=
             (SELECT COALESCE(MAX(began), ?3) FROM schedule_runs WHERE schedule = ?1) - ?3",
        params![id, KEPT, LONG_DAY],
    )?;
    Ok(())
}

/// The server ended in the middle of these runs. Their rights end, too.
async fn recover(app: &Arc<App>) -> Result<()> {
    let now = app.schedules.now();
    let sessions: Vec<String> = {
        let sessions = app.store.sessions();
        let sessions = sessions.borrow();
        let alone = sessions.values().filter(|e| e.session.alone().is_some());
        alone.map(|entry| entry.session.id.clone()).collect()
    };
    for session in sessions {
        let work = store::Work {
            run_over: Some(false),
            ..store::Work::default()
        };
        let saved = app.store.save(&session, work)?.await?;
        saved.map_err(|error| anyhow!(error))?;
    }
    write(app, move |conn| {
        let tx = conn.unchecked_transaction()?;
        let cut: Vec<String> = {
            let mut cut =
                tx.prepare("SELECT schedule FROM schedule_runs WHERE state = 'working'")?;
            let cut = cut.query_map([], |row| row.get(0))?;
            cut.collect::<rusqlite::Result<_>>()?
        };
        // How long it worked is there already, to the minute.
        tx.execute(
            "UPDATE schedule_runs SET state = 'failed', note = 'The server ended in the middle'
             WHERE state = 'working'",
            [],
        )?;
        // The run can be the reason, and then it must not come back each time.
        for schedule in cut {
            count_failure(&tx, &schedule, now)?;
        }
        tx.commit()?;
        Ok(())
    })
    .await
}

/// One more in a row. Too many of them pause the schedule.
fn count_failure(conn: &Connection, id: &str, now: i64) -> Result<()> {
    let count = "UPDATE schedules SET failures = failures + 1 WHERE id = ?1";
    conn.execute(count, [id])?;
    let too_many = conn.query_row(
        "SELECT failures >= ?2 AND paused IS NULL FROM schedules WHERE id = ?1",
        params![id, MAX_FAILURES],
        |row| row.get::<_, bool>(0),
    );
    if too_many.optional()? == Some(true) {
        pause(conn, id, Paused::Failures, now)?;
    }
    Ok(())
}

// ---- What the app asks ----

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/schedules", routing::get(list).post(save))
        .route("/schedules/next", routing::post(next))
        .route("/schedules/{id}/pause", routing::post(set_paused))
        .route("/schedules/{id}/run", routing::post(run_now))
        .route("/schedules/{id}/allow", routing::post(allow))
        .route("/schedules/{id}/remove", routing::post(remove))
        .route("/schedules/{id}/key", routing::post(door::new_key))
        .route("/schedules/{id}/runs", routing::get(history))
}

fn bad(problem: impl Into<String>) -> Failure {
    Failure(StatusCode::BAD_REQUEST, problem.into())
}

fn gone() -> Failure {
    Failure(StatusCode::NOT_FOUND, "This schedule is gone".to_owned())
}

impl Schedule {
    fn times(&self) -> Result<Times, String> {
        self.when.times(&self.zone)
    }

    /// An error is for the user to read.
    fn check(&self, now: i64) -> Result<Times, String> {
        let long = |text: &str, most: usize| text.chars().count() > most || text.contains('\0');
        if self.name.is_empty() || long(&self.name, MAX_NAME) {
            return Err(format!("Write a name with at most {MAX_NAME} letters"));
        }
        if !self.setup.is_sound() {
            return Err("ADE cannot read this setup".to_owned());
        }
        if self.setup.text.trim().is_empty() {
            return Err("This setup has no task. Write its first message first".to_owned());
        }
        if self.commands.len() > MAX_COMMANDS {
            return Err(format!("A schedule can allow {MAX_COMMANDS} commands"));
        }
        for Allowed { command, names } in &self.commands {
            let fits = !command.trim().is_empty() && !long(command, MAX_COMMAND);
            if !fits || names.len() > MAX_NAMES || names.iter().any(|name| long(name, 200)) {
                return Err("One of the commands is empty or too long".to_owned());
            }
        }
        let limits = [
            (self.minutes, 240, "minutes for one run"),
            (self.day_runs, 96, "runs in a day"),
            (self.day_minutes, 1_440, "minutes in a day"),
        ];
        for (limit, most, what) in limits {
            if !(1..=most).contains(&limit) {
                return Err(format!("Choose 1 to {most} {what}"));
            }
        }
        if let Some(ends) = self.ends
            && !(now..=now + 367 * DAY).contains(&ends)
        {
            return Err("Choose an end within the next year".to_owned());
        }
        events::check_plain(self)?;
        self.times()
    }
}

async fn next(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Wanted {
        when: When,
        zone: String,
    }
    let wanted: Wanted = read_private_up_to(body, 4_096).await?;
    let times = wanted.when.times(&wanted.zone).map_err(bad)?;
    let mut at = app.schedules.now();
    let next = (0..3).map_while(|_| {
        at = times.next(at)?;
        Some(at)
    });
    Ok(Json(json!({ "next": next.collect::<Vec<_>>() })))
}

async fn save(State(app): State<Arc<App>>, body: Body) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Save {
        id: Option<String>,
        schedule: Schedule,
    }
    let most = setups::MAX_BODY + MAX_COMMANDS * MAX_COMMAND * 4;
    let Save { id, mut schedule } = read_private_up_to(body, most).await?;
    schedule.name = visible_line(schedule.name.trim()).into_owned();
    for allowed in &mut schedule.commands {
        allowed.names.sort_unstable();
        allowed.names.dedup();
    }
    let now = app.schedules.now();
    let times = schedule.check(now).map_err(bad)?;
    check_here(&app, &schedule.setup).await?;
    let next = times.next(now);
    let new = random_id();
    // Only when it looks at something else from now on.
    let is_same = match &id {
        Some(id) => {
            let id = id.clone();
            let before = app.store.read(move |conn| read_one(conn, &id)).await?;
            before.is_some_and(|before| before.when == schedule.when)
        }
        None => false,
    };
    let look = match is_same {
        true => None,
        false => events::first_look(&app, id.as_deref(), &schedule.when).await?,
    };
    let is_event = schedule.when.is_event();
    let saved = write(&app, move |conn| {
        let tx = conn.unchecked_transaction()?;
        let body = serde_json::to_string(&schedule)?;
        let begin = |id: &str| {
            if is_same {
                return Ok(());
            }
            events::forget(&tx, id)?;
            look.as_ref()
                .map_or(Ok(()), |look| events::begin(&tx, id, look, now_ms()))
        };
        let Some(id) = id else {
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM schedules", [], |r| r.get(0))?;
            if count >= MAX_SCHEDULES {
                return Ok(Err(bad(format!(
                    "There is room for {MAX_SCHEDULES} schedules. Delete one first"
                ))));
            }
            tx.execute(
                "INSERT INTO schedules (id, body, next_at) VALUES (?1, ?2, ?3)",
                params![new, body, next],
            )?;
            begin(&new)?;
            tx.commit()?;
            return Ok(Ok(new));
        };
        // A new end wakes it up. What the user paused stays so, and what failed, too.
        let changed = tx.execute(
            "UPDATE schedules SET body = ?2, paused = NULLIF(paused, 'ended'),
                 next_at = CASE WHEN COALESCE(paused, 'ended') = 'ended' THEN ?3 END
             WHERE id = ?1",
            params![id, body, next],
        )?;
        if changed == 0 {
            return Ok(Err(gone()));
        }
        begin(&id)?;
        tx.commit()?;
        Ok(Ok(id))
    });
    let id = saved.await??;
    app.schedules.changed();
    if is_event {
        app.code_hosts.look_soon();
    }
    app.shared.changed();
    Ok(Json(json!({ "id": id })))
}

/// Whether a setup can run here with nobody there.
async fn check_here(app: &Arc<App>, setup: &Setup) -> Result<(), Failure> {
    let found = setups::find(app, setup, false).await?;
    if !found.missing.is_empty() {
        let lines: Vec<_> = found.missing.into_iter().map(|one| one.words).collect();
        return Err(bad(format!("{}. Nothing is saved", lines.join(". "))));
    }
    let program = found.agent.and_then(|id| app.agents.program(&id));
    if let Some(program) = program.filter(|program| program.ask_mode.is_none()) {
        return Err(bad(format!(
            "{} decides by itself when to ask, so it can't work alone",
            program.name
        )));
    }
    let folder = PathBuf::from(found.folder.unwrap_or_default());
    let place = async { Git::new(&folder, git::TIME).await?.place().await };
    let has_commit = place.await.ok().flatten().is_some_and(|p| p.head.is_some());
    if !has_commit {
        let text = "Each run works in a copy of its own. That needs a project with Git and at \
                    least one commit";
        return Err(bad(text));
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    id: String,
    #[serde(flatten)]
    schedule: Schedule,
    agent: Option<String>,
    paused: Option<Paused>,
    next: Option<i64>,
    last: Option<Run>,
    working: bool,
    events: Option<events::Shown>,
    week: Week,
}

/// The last 7 days.
#[derive(Serialize)]
struct Week {
    /// With a result.
    runs: i64,
    quiet: i64,
    ms: i64,
}

const RUN: &str = "num, planned, by_hand, state, ms, session, note, count, wanted, about";
const WITH_RESULT: &str = "state IN ('nothing_new', 'news', 'needs_you', 'failed')";

fn read_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<Run> {
    let wanted: Option<String> = row.get("wanted")?;
    Ok(Run {
        id: row.get("num")?,
        planned: row.get("planned")?,
        by_hand: row.get("by_hand")?,
        state: from_word(row.get("state")?).unwrap_or(RunState::Failed),
        ms: row.get("ms")?,
        session: row.get("session")?,
        note: row.get("note")?,
        count: row.get("count")?,
        wanted: wanted.and_then(|json| serde_json::from_str(&json).ok()),
        about: row.get("about")?,
    })
}

fn last_run(conn: &Connection, id: &str) -> Result<Option<Run>> {
    let sql = format!(
        "SELECT {RUN} FROM schedule_runs WHERE schedule = ?1 AND {WITH_RESULT}
         ORDER BY num DESC LIMIT 1"
    );
    let mut found = conn.prepare_cached(&sql)?;
    Ok(found.query_row([id], read_run).optional()?)
}

/// What the last run that a time started has found, for the next one.
fn last_line(conn: &Connection, id: &str) -> Result<Option<String>> {
    let sql = format!(
        "SELECT note FROM schedule_runs WHERE schedule = ?1 AND {WITH_RESULT} AND event IS NULL
         ORDER BY num DESC LIMIT 1"
    );
    let mut found = conn.prepare_cached(&sql)?;
    Ok(found.query_row([id], |row| row.get(0)).optional()?)
}

fn read_all(conn: &Connection, now: i64) -> Result<Vec<Shown>> {
    let mut all = conn.prepare("SELECT id, body, paused, next_at FROM schedules")?;
    let mut rows = all.query([])?;
    let mut shown = Vec::new();
    while let Some(row) = rows.next()? {
        let (id, body): (String, String) = (row.get(0)?, row.get(1)?);
        let paused: Option<String> = row.get(2)?;
        let Ok(schedule) = serde_json::from_str::<Schedule>(&body) else {
            continue;
        };
        let week = conn.query_row(
            &format!(
                "SELECT COUNT(*), COALESCE(SUM(state = 'nothing_new'), 0), COALESCE(SUM(ms), 0)
                 FROM schedule_runs WHERE schedule = ?1 AND began >= ?2 AND {WITH_RESULT}"
            ),
            params![id, now - 7 * DAY],
            |row| {
                Ok(Week {
                    runs: row.get(0)?,
                    quiet: row.get(1)?,
                    ms: row.get(2)?,
                })
            },
        )?;
        shown.push(Shown {
            agent: None,
            paused: paused.and_then(from_word),
            next: row.get(3)?,
            last: last_run(conn, &id)?,
            working: is_working(conn, &id)?,
            events: match schedule.when.is_event() {
                true => Some(events::shown(conn, &id)?),
                false => None,
            },
            schedule,
            week,
            id,
        });
    }
    shown.sort_by_key(|one| (one.schedule.name.to_lowercase(), one.id.clone()));
    Ok(shown)
}

async fn list(State(app): State<Arc<App>>) -> Result<Json<Value>, Failure> {
    let now = app.schedules.now();
    let mut all = app.store.read(move |conn| read_all(conn, now)).await?;
    for one in &mut all {
        one.agent = setups::agent_of(&app.agents, &one.schedule.setup);
        if let Some(events) = one
            .events
            .as_mut()
            .filter(|_| one.schedule.when == When::Request)
        {
            events.address = app.schedules.door.address(&one.id);
            events.problem = app.schedules.door.problem();
        }
    }
    let checked = app.schedules.checked.load(Ordering::Relaxed);
    Ok(Json(json!({
        "checkedAt": (checked != 0).then_some(checked),
        "now": now,
        "schedules": all,
    })))
}

async fn history(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
) -> Result<Json<Value>, Failure> {
    let read = app.store.read(move |conn| {
        let sql = format!(
            "SELECT {RUN} FROM schedule_runs WHERE schedule = ?1 ORDER BY num DESC LIMIT {SHOWN}"
        );
        let mut runs = conn.prepare(&sql)?;
        let runs = runs.query_map([id], read_run)?;
        Ok(runs.collect::<rusqlite::Result<Vec<_>>>()?)
    });
    Ok(Json(json!({ "runs": read.await? })))
}

fn read_one(conn: &Connection, id: &str) -> Result<Option<Schedule>> {
    let body: Option<String> = conn
        .query_row("SELECT body FROM schedules WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(body.map(|body| serde_json::from_str(&body)).transpose()?)
}

async fn set_paused(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Wanted {
        paused: bool,
    }
    let Wanted { paused } = read_private_up_to(body, 1_024).await?;
    let now = app.schedules.now();
    let done = write(&app, move |conn| {
        let Some(schedule) = read_one(conn, &id)? else {
            return Ok(Err(gone()));
        };
        let sql = "SELECT paused IS NOT NULL FROM schedules WHERE id = ?1";
        let before: bool = conn.query_row(sql, [&id], |row| row.get(0))?;
        // Two apps can move it at once. Only the one that stopped it goes on.
        let changed = before != paused;
        if paused {
            pause(conn, &id, Paused::You, now)?;
            return Ok(Ok(changed));
        }
        if schedule.ends.is_some_and(|ends| ends <= now) {
            return Ok(Err(bad(
                "This schedule has ended. Edit it, and choose a new end",
            )));
        }
        let next = schedule.times().ok().and_then(|times| times.next(now));
        conn.execute(
            "UPDATE schedules SET paused = NULL, failures = 0, next_at = ?2
             WHERE id = ?1 AND paused IS NOT NULL",
            params![id, next],
        )?;
        Ok(Ok(changed))
    });
    let changed = done.await??;
    app.schedules.changed();
    app.code_hosts.look_soon();
    app.shared.changed();
    Ok(Json(json!({ "ok": true, "changed": changed })))
}

async fn run_now(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
) -> Result<Json<Value>, Failure> {
    let now = app.schedules.now();
    let begun = write(&app, move |conn| {
        let tx = conn.unchecked_transaction()?;
        let Some(schedule) = read_one(&tx, &id)? else {
            return Ok(Err(gone()));
        };
        if is_working(&tx, &id)? {
            let text = "A run of this schedule still works".to_owned();
            return Ok(Err(Failure(StatusCode::CONFLICT, text)));
        }
        // The last one once more, because without any, the task makes no sense.
        let mut event = None;
        if schedule.when.is_event() {
            event = events::last(&tx, &id)?;
            if event.is_none() {
                let text = "Nothing has happened yet that could start it".to_owned();
                return Ok(Err(Failure(StatusCode::CONFLICT, text)));
            }
        }
        let about = match event {
            Some(event) => events::read(&tx, event)?.and_then(|event| event.about),
            None => None,
        };
        tx.execute(
            "INSERT INTO schedule_runs (schedule, planned, by_hand, state, began, event, about)
             VALUES (?1, ?2, 1, 'working', ?2, ?3, ?4)",
            params![id, now, event, about],
        )?;
        let num = tx.last_insert_rowid();
        forget_old(&tx, &id)?;
        tx.commit()?;
        Ok(Ok(num))
    });
    run::start(&app, begun.await??);
    app.shared.changed();
    Ok(Json(json!({ "ok": true })))
}

/// Puts the command that ended a run into the list.
async fn allow(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
    body: Body,
) -> Result<Json<Value>, Failure> {
    #[derive(Deserialize)]
    struct Wanted {
        run: i64,
    }
    let Wanted { run } = read_private_up_to(body, 1_024).await?;
    let done = write(&app, move |conn| {
        let Some(mut schedule) = read_one(conn, &id)? else {
            return Ok(Err(gone()));
        };
        let wanted: Option<Option<String>> = conn
            .query_row(
                "SELECT wanted FROM schedule_runs WHERE num = ?1 AND schedule = ?2",
                params![run, id],
                |row| row.get(0),
            )
            .optional()?;
        let wanted = wanted.flatten();
        let Some(wanted) = wanted.and_then(|json| serde_json::from_str::<Allowed>(&json).ok())
        else {
            return Ok(Err(bad("This run did not end at a command")));
        };
        if schedule.when.is_event() {
            return Ok(Err(bad("With events, every command asks")));
        }
        if !schedule.commands.contains(&wanted) {
            if schedule.commands.len() >= MAX_COMMANDS {
                let text = format!("A schedule can allow {MAX_COMMANDS} commands");
                return Ok(Err(bad(text)));
            }
            schedule.commands.push(wanted);
            conn.execute(
                "UPDATE schedules SET body = ?2 WHERE id = ?1",
                params![id, serde_json::to_string(&schedule)?],
            )?;
        }
        Ok(Ok(()))
    });
    done.await??;
    app.shared.changed();
    Ok(Json(json!({ "ok": true })))
}

async fn remove(
    State(app): State<Arc<App>>,
    Named(id): Named<String>,
) -> Result<Json<Value>, Failure> {
    let working = write(&app, move |conn| {
        let tx = conn.unchecked_transaction()?;
        let mut working =
            tx.prepare("SELECT num FROM schedule_runs WHERE schedule = ?1 AND state = 'working'")?;
        let nums: Vec<i64> = working
            .query_map([&id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        drop(working);
        tx.execute("DELETE FROM schedule_runs WHERE schedule = ?1", [&id])?;
        tx.execute("DELETE FROM schedules WHERE id = ?1", [&id])?;
        events::forget(&tx, &id)?;
        tx.commit()?;
        Ok(nums)
    });
    for num in working.await? {
        if let Some(stop) = lock(&app.schedules.working).get(&num) {
            stop.cancel();
        }
    }
    app.schedules.changed();
    app.shared.changed();
    Ok(Json(json!({ "ok": true })))
}

/// "1 minute" or "3 minutes".
fn many(count: i64, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// A short text for the history.
fn line(text: &str) -> String {
    shorten(visible_line(text.trim()).into_owned(), MAX_LINE)
}

/// Ends the rights of a run. When it needs nobody and found nothing, it is settled at once.
async fn end_rights(agents: &Agents, session: &str, waits: bool, quiet: bool) -> Result<()> {
    let work = store::Work {
        run_over: Some(waits),
        settled: quiet.then_some(true),
        ..store::Work::default()
    };
    let saved = agents.store.save(session, work)?.await?;
    saved.map(drop).map_err(|error| anyhow!(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monday 4 January 2027, 00:00 UTC.
    const MONDAY: i64 = 1_799_020_800_000;
    const HOUR: i64 = 60 * MINUTE;

    /// A server with a schedule for every 2 hours.
    struct Server {
        conn: Connection,
    }

    impl Server {
        fn new(more: &Value) -> Self {
            let conn = Connection::open_in_memory().unwrap();
            conn.execute_batch(SCHEMA).unwrap();
            conn.execute_batch(EVENTS_SCHEMA).unwrap();
            let mut body = json!({
                "name": "Test watcher",
                "setup": {
                    "name": "Tests", "server": null,
                    "project": {
                        "name": "acme-api", "path": "/p", "machine": "m", "roots": [], "inside": "",
                    },
                    "agent": { "id": "a", "name": "A" }, "options": {}, "model": null,
                    "worktree": true, "permission": "ask", "text": "Look", "apps": null,
                    "variables": [],
                },
                "when": { "kind": "hours", "every": 2, "minute": 0 },
                "zone": "UTC", "missed": "skip", "commands": [], "minutes": 30, "dayRuns": 24,
                "dayMinutes": 60, "ends": null,
            });
            for (name, value) in more.as_object().unwrap() {
                body[name] = value.clone();
            }
            let schedule: Schedule = serde_json::from_value(body).unwrap();
            let next = schedule.check(MONDAY).unwrap().next(MONDAY);
            conn.execute(
                "INSERT INTO schedules (id, body, next_at) VALUES ('s', ?1, ?2)",
                params![serde_json::to_string(&schedule).unwrap(), next],
            )
            .unwrap();
            Self { conn }
        }

        fn tick(&self, now: i64) -> Found {
            tick(&self.conn, MONDAY + now, &Limits::default()).unwrap()
        }

        fn ends(&self, run: i64, state: RunState, ms: i64) {
            let sql = "UPDATE schedule_runs SET state = ?2, ms = ?3 WHERE num = ?1";
            let changed = self.conn.execute(sql, params![run, word(state), ms]);
            assert_eq!(changed.unwrap(), 1);
        }

        /// The state, the hour and the count of each line, the oldest first.
        fn lines(&self) -> Vec<(String, i64, i64)> {
            let sql = "SELECT state, planned, count FROM schedule_runs ORDER BY num";
            let mut all = self.conn.prepare(sql).unwrap();
            let all = all.query_map([], |row| {
                let planned: i64 = row.get(1)?;
                Ok((row.get(0)?, (planned - MONDAY) / HOUR, row.get(2)?))
            });
            all.unwrap().collect::<rusqlite::Result<_>>().unwrap()
        }

        fn next(&self) -> Option<i64> {
            let sql = "SELECT next_at FROM schedules";
            let next: Option<i64> = self.conn.query_row(sql, [], |row| row.get(0)).unwrap();
            next.map(|next| (next - MONDAY) / HOUR)
        }

        fn paused(&self) -> Option<String> {
            let sql = "SELECT paused FROM schedules";
            self.conn.query_row(sql, [], |row| row.get(0)).unwrap()
        }
    }

    fn line(state: &str, hour: i64, count: i64) -> (String, i64, i64) {
        (state.to_owned(), hour, count)
    }

    #[test]
    fn it_should_start_each_planned_time_once() {
        let server = Server::new(&json!({}));
        assert_eq!(server.next(), Some(2));
        let found = server.tick(2 * HOUR - 1);
        assert!(found.starts.is_empty() && found.waits && !found.changed);
        let found = server.tick(2 * HOUR + 20_000);
        assert_eq!(found.starts, [1]);
        assert!(server.tick(2 * HOUR + 50_000).starts.is_empty());
        assert_eq!(
            (server.lines(), server.next()),
            (vec![line("working", 2, 0)], Some(4))
        );
        // The clock goes back, and comes to the same time again.
        server.ends(1, RunState::News, 0);
        assert!(server.tick(HOUR).starts.is_empty());
        assert_eq!(server.next(), Some(2));
        assert!(server.tick(2 * HOUR).starts.is_empty());
        assert_eq!(server.lines().len(), 1);
    }

    #[test]
    fn a_computer_that_slept_should_say_what_it_missed() {
        let server = Server::new(&json!({}));
        // It sleeps from the start until 9:10, and then it is too late for 8:00.
        assert!(server.tick(9 * HOUR + 10 * MINUTE).starts.is_empty());
        assert_eq!(
            (server.lines(), server.next()),
            (vec![line("missed", 2, 4)], Some(10))
        );
        // It wakes up 3 minutes after 14:00: that one still counts.
        let found = server.tick(14 * HOUR + 3 * MINUTE);
        assert_eq!(found.starts, [3]);
        assert_eq!(
            server.lines()[1..],
            [line("missed", 10, 2), line("working", 14, 0)]
        );
    }

    #[test]
    fn a_server_that_was_off_should_catch_up_once_when_the_user_wants_that() {
        let server = Server::new(&json!({ "missed": "once" }));
        let found = server.tick(3 * 24 * HOUR + HOUR);
        assert_eq!(found.starts.len(), 1);
        // 36 planned times, and the last one of them runs.
        assert_eq!(
            server.lines(),
            [line("missed", 2, 35), line("working", 72, 0)]
        );
        assert_eq!(server.next(), Some(74));
        // The last one was late, too, so only it runs.
        server.ends(2, RunState::News, 0);
        assert_eq!(server.tick(75 * HOUR).starts.len(), 1);
        assert_eq!(server.lines()[2..], [line("working", 74, 0)]);
    }

    #[test]
    fn a_run_that_still_goes_should_not_get_a_second_one() {
        let server = Server::new(&json!({}));
        assert_eq!(server.tick(2 * HOUR).starts.len(), 1);
        assert!(server.tick(4 * HOUR).starts.is_empty());
        assert_eq!(
            server.lines(),
            [line("working", 2, 0), line("skipped", 4, 0)]
        );
        server.ends(1, RunState::NothingNew, 0);
        assert_eq!(server.tick(6 * HOUR).starts.len(), 1);
    }

    #[test]
    fn the_limits_of_a_day_should_count_until_midnight() {
        let server = Server::new(&json!({ "dayRuns": 2 }));
        for hour in [2, 4, 6, 8] {
            for run in server.tick(hour * HOUR).starts {
                server.ends(run, RunState::News, MINUTE);
            }
        }
        let states: Vec<_> = server
            .lines()
            .into_iter()
            .map(|(state, ..)| state)
            .collect();
        assert_eq!(states, ["news", "news", "skipped", "skipped"]);
        server.tick(23 * HOUR);
        assert_eq!(server.tick(24 * HOUR).starts.len(), 1);

        let server = Server::new(&json!({ "dayMinutes": 30 }));
        let run = server.tick(2 * HOUR).starts[0];
        server.ends(run, RunState::News, 30 * MINUTE);
        assert!(server.tick(4 * HOUR).starts.is_empty());
        server.tick(23 * HOUR);
        assert_eq!(server.tick(24 * HOUR).starts.len(), 1);
    }

    #[test]
    fn it_should_end_on_its_last_day() {
        let server = Server::new(&json!({ "ends": MONDAY + 5 * HOUR }));
        assert_eq!(server.tick(2 * HOUR).starts.len(), 1);
        server.ends(1, RunState::News, 0);
        // The server was off at the end. What was planned after it is no news.
        assert!(server.tick(9 * HOUR).starts.is_empty());
        assert_eq!(
            (server.paused().as_deref(), server.next()),
            (Some("ended"), None)
        );
        assert!(!server.tick(10 * HOUR).waits);

        let server = Server::new(&json!({ "ends": MONDAY + HOUR }));
        server.tick(HOUR);
        assert_eq!(
            (server.paused().as_deref(), server.lines().len()),
            (Some("ended"), 0)
        );
    }

    #[test]
    fn a_clock_that_was_wrong_should_not_stop_it() {
        let server = Server::new(&json!({}));
        // For a moment it is 2040, and then it is right again.
        for run in server.tick(13 * 365 * 24 * HOUR).starts {
            server.ends(run, RunState::News, 60 * MINUTE);
        }
        let found = server.tick(3 * HOUR);
        assert!(found.changed && found.starts.is_empty());
        assert_eq!(server.next(), Some(4));
        assert_eq!(server.tick(4 * HOUR).starts.len(), 1);
    }

    #[test]
    fn only_the_newest_lines_should_stay() {
        let server = Server::new(&json!({}));
        for hour in 1..=KEPT + 20 {
            for run in server.tick(2 * hour * HOUR).starts {
                server.ends(run, RunState::NothingNew, 0);
            }
        }
        let lines = server.lines();
        assert_eq!(lines.len(), KEPT as usize);
        assert_eq!(lines.last().unwrap().1, 2 * (KEPT + 20));
    }

    #[test]
    fn a_schedule_that_makes_no_sense_should_be_refused() {
        let server = Server::new(&json!({}));
        let good = read_one(&server.conn, "s").unwrap().unwrap();
        assert!(good.check(MONDAY).is_ok());
        let long = |count: usize| "x".repeat(count);
        let allowed = |command: String, names: usize| Allowed {
            command,
            names: vec!["A".to_owned(); names],
        };
        let wrong: [fn(&mut Schedule); 9] = [
            |s| s.name = String::new(),
            |s| s.minutes = 0,
            |s| s.minutes = 241,
            |s| s.day_runs = 97,
            |s| s.day_minutes = 1_441,
            |s| s.ends = Some(MONDAY - 1),
            |s| s.ends = Some(MONDAY + 400 * DAY),
            |s| s.zone = "Mars/Base".to_owned(),
            |s| s.name = "x".repeat(81),
        ];
        for (number, change) in wrong.into_iter().enumerate() {
            let mut schedule = good.clone();
            change(&mut schedule);
            assert!(schedule.check(MONDAY).is_err(), "{number}");
        }
        for commands in [
            vec![allowed(" ".to_owned(), 0)],
            vec![allowed(long(MAX_COMMAND + 1), 0)],
            vec![allowed("ls".to_owned(), MAX_NAMES + 1)],
            vec![allowed("ls".to_owned(), 0); MAX_COMMANDS + 1],
        ] {
            let schedule = Schedule {
                commands,
                ..good.clone()
            };
            assert!(schedule.check(MONDAY).is_err());
        }
    }

    /// Each of these lines is from others, and the history is what the limits of the day count.
    #[test]
    fn refused_events_should_not_push_out_what_the_day_has_used() {
        let names: Vec<_> = (10..30).map(|n| format!("n{n}")).collect();
        let task: String = names
            .iter()
            .map(|name| format!("{{{{{name}}}}} "))
            .collect();
        let server = Server::new(&json!({ "when": { "kind": "request" }, "dayRuns": 24 }));
        let set = "UPDATE schedules SET body = json_set(body, '$.setup.text', ?1)";
        server.conn.execute(set, [&task]).unwrap();
        let schedule = read_one(&server.conn, "s").unwrap().unwrap();
        let all: std::collections::BTreeMap<_, _> = names
            .iter()
            .map(|name| (name.clone(), "x".to_owned()))
            .collect();
        let (mut runs, mut now) = (0, MINUTE);
        for number in 0..100 {
            let event = |name: String, values| crate::codehosts::Event {
                name,
                about: None,
                values,
                outside: crate::outside::Outside {
                    item: None,
                    parts: Vec::new(),
                },
            };
            let take = |name: String, values| {
                let event = event(name, values);
                events::take(&server.conn, "s", &schedule, &event, &[], MONDAY + now).unwrap();
            };
            take(format!("good {number}"), all.clone());
            let found = server.tick(now);
            for start in found.starts {
                runs += 1;
                server.ends(start, RunState::NothingNew, MINUTE);
            }
            for name in &names {
                let mut less = all.clone();
                less.remove(name);
                take(format!("bad {number} {name}"), less);
            }
            now += MINUTE;
        }
        assert!(now < DAY);
        assert_eq!(runs, 24, "runs in one day, with a limit of 24");
    }
}
