//! One run of a schedule, from its start to its line in the history.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use tokio::time::{MissedTickBehavior, sleep};
use tokio_util::sync::CancellationToken;

use super::{
    Finish, MINUTE, RunState, Schedule, count_failure, end_rights, events, last_line, line, many,
    read_one, used, word, write,
};
use crate::agents::{Task, lock};
use crate::codehosts::Event;
use crate::git::{self, Git};
use crate::model::{Action, Allowed, Begun, Level, OfSchedule, Permission, Row, RowBody, Status};
use crate::store::{now_ms, read_live, read_rows};
use crate::{App, copies, helpers, log, setups};

/// Of a session, the newest rows. The reason of its end is in them.
const MAX_ROWS: i64 = 200;

/// So many agents of events may keep their place while they wait for an answer. Others decide how many
/// events come, and the user and all other schedules need places, too.
const MOST_ASKING: usize = 2;

/// An agent that is asked to end has so long for it.
const END_TIME: Duration = Duration::from_secs(60);

/// How a run ended.
struct End {
    state: RunState,
    note: String,
    wanted: Option<Allowed>,
    /// Somebody stopped it, so it says nothing about the schedule.
    stopped: bool,
}

impl End {
    fn new(state: RunState, note: impl AsRef<str>) -> Self {
        Self {
            state,
            note: line(note.as_ref()),
            wanted: None,
            stopped: false,
        }
    }

    fn failed(note: impl AsRef<str>) -> Self {
        Self::new(RunState::Failed, note)
    }
}

/// What is known when a run begins.
struct Begins {
    id: String,
    schedule: Schedule,
    /// The task, with the parts of the event.
    text: String,
    event: Option<Event>,
    before: Option<String>,
    /// How much of its day is left.
    left: i64,
    /// Why it doesn't start any more.
    skipped: Option<String>,
}

/// Does the run with this number, which is noted already.
pub fn start(app: &Arc<App>, num: i64) {
    let stop = app.stop.child_token();
    lock(&app.schedules.working).insert(num, stop.clone());
    let app = Arc::clone(app);
    app.tasks.clone().spawn(async move {
        let mut session = None;
        if let Err(error) = work(&app, num, &stop, &mut session).await {
            log(format_args!("a run of a schedule went wrong: {error:#}"));
            if let Err(error) = give_up(&app, num, session).await {
                log(format_args!("cannot note the end of a run: {error:#}"));
            }
        }
        lock(&app.schedules.working).remove(&num);
        app.shared.changed();
        // An event can wait for its end.
        app.schedules.soon.notify_one();
    });
}

/// ADE itself had a problem. Nothing may go on alone.
async fn give_up(app: &Arc<App>, num: i64, session: Option<String>) -> Result<()> {
    if let Some(session) = session {
        end_agent(app, &session, true).await;
        end_rights(&app.agents, &session, false, false).await?;
    }
    let end = End::failed("ADE had a problem of its own. Its log says more");
    finish(app, num, end, 0).await
}

/// Ends the process of the agent, so that nothing of the run goes on. `stop`: it may still work.
async fn end_agent(app: &App, session: &str, stop: bool) {
    let until = Instant::now() + END_TIME;
    let mut stop = stop;
    while !app.stop.is_cancelled() {
        if stop {
            helpers::end(&app.agents, session).await;
        }
        match app.agents.end_run(session).await {
            Ok(()) => {
                // What it said after the end of its turn counts for nothing.
                app.agents.alone.take(session);
                return;
            }
            Err(problem) if Instant::now() > until => {
                log(format_args!("{session}: its agent did not end: {problem}"));
                return;
            }
            // A message came just now.
            Err(_) => stop = true,
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn work(
    app: &Arc<App>,
    num: i64,
    stop: &CancellationToken,
    started: &mut Option<String>,
) -> Result<()> {
    let places = Arc::clone(&app.schedules.places);
    let _place = tokio::select! {
        biased;
        () = stop.cancelled() => return Ok(()),
        place = places.acquire_owned() => place?,
    };
    // Only now, because the user can have changed it while this waited.
    let Some(begins) = read(app, num).await? else {
        return Ok(());
    };
    if let Some(why) = begins.skipped {
        return skip(app, num, why).await;
    }
    let most = (begins.schedule.minutes * MINUTE).min(begins.left);
    let by_event = begins.event.is_some();
    let began = Instant::now();
    let session = match begin(app, begins).await? {
        Ok(session) => session,
        Err(problem) => return finish(app, num, End::failed(problem), 0).await,
    };
    *started = Some(session.clone());
    let noted = session.clone();
    write(app, move |conn| {
        conn.execute(
            "UPDATE schedule_runs SET session = ?2 WHERE num = ?1",
            params![num, noted],
        )?;
        Ok(())
    })
    .await?;
    app.shared.changed();
    let (end, after) = follow(app, num, &session, most, by_event, stop).await?;
    // While the rights of the run still count, so that it can't get more. One that asks has none.
    if after != After::Asks {
        end_agent(app, &session, after == After::Works).await;
    }
    if app.stop.is_cancelled() {
        // The next server notes it.
        return Ok(());
    }
    let ms = app.schedules.ms(began.elapsed());
    let quiet = end.state == RunState::NothingNew;
    let waits = end.state == RunState::NeedsYou;
    end_rights(&app.agents, &session, waits, quiet).await?;
    finish(app, num, end, ms).await?;
    if quiet {
        clean(app, &session).await;
    }
    Ok(())
}

async fn read(app: &App, num: i64) -> Result<Option<Begins>> {
    let now = app.schedules.now();
    let limits = app.agents.rules.get().limits;
    let read = app.store.read(move |conn| {
        let id: Option<String> = conn
            .query_row(
                "SELECT schedule FROM schedule_runs WHERE num = ?1",
                [num],
                |row| row.get(0),
            )
            .optional()?;
        let Some(id) = id else {
            return Ok(None);
        };
        let Some(schedule) = read_one(conn, &id)? else {
            return Ok(None);
        };
        let day = schedule.times().map_or(now, |times| times.day_start(now));
        // One that the user started gets its whole time.
        let (by_hand, event): (bool, Option<i64>) = conn.query_row(
            "SELECT by_hand, event FROM schedule_runs WHERE num = ?1",
            [num],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let event = event.map(|event| events::read(conn, event)).transpose()?;
        let event = event.flatten();
        // It can have other times, or other names in its task, since the event came.
        let text = match &event {
            Some(event) => events::fill(&schedule.setup.text, &event.values),
            None if schedule.when.is_event() => Err("The event is gone".to_owned()),
            None => Ok(schedule.setup.text.clone()),
        };
        let left = match by_hand {
            true => i64::MAX,
            false => schedule.day_minutes * MINUTE - used(conn, &id, day)?,
        };
        let paused: bool = conn.query_row(
            "SELECT paused IS NOT NULL FROM schedules WHERE id = ?1",
            [&id],
            |row| row.get(0),
        )?;
        let is_over = schedule.ends.is_some_and(|ends| now >= ends);
        let reached = match by_hand {
            true => None,
            false => limits.reached(conn, now_ms())?.map(|full| full.words),
        };
        let skipped = match by_hand {
            _ if text.is_err() => text.as_ref().err().cloned(),
            true => None,
            false if is_over => Some("The schedule ended while this waited for a place".to_owned()),
            false if paused => {
                Some("The schedule was paused while this waited for a place".to_owned())
            }
            false if left <= 0 => Some("The minutes of the day were used up".to_owned()),
            false => reached,
        };
        // What others wrote can be in the line of a run that an event started.
        let before = match &event {
            Some(_) => None,
            None => last_line(conn, &id)?,
        };
        Ok(Some(Begins {
            before: before.filter(|note| !note.is_empty()),
            text: text.unwrap_or_default(),
            event,
            id,
            schedule,
            left,
            skipped,
        }))
    });
    read.await
}

/// Starts the session. An inner error is for the user to read.
async fn begin(app: &Arc<App>, begins: Begins) -> Result<Result<String, String>> {
    let Begins {
        id,
        schedule,
        text,
        event,
        before,
        ..
    } = begins;
    let setup = &schedule.setup;
    let by_event = event.is_some();
    let found = match setups::find(app, setup, false).await {
        Ok(found) => found,
        Err(problem) => return Ok(Err(problem.1)),
    };
    if !found.missing.is_empty() {
        let lines: Vec<_> = found.missing.into_iter().map(|one| one.words).collect();
        return Ok(Err(lines.join(". ")));
    }
    let (Some(folder), Some(agent)) = (found.folder, found.agent) else {
        return Ok(Err("The project or the agent is gone".to_owned()));
    };
    let asks = app.agents.program(&agent);
    if asks.is_none_or(|program| program.ask_mode.is_none()) {
        let text = "This agent decides by itself when to ask, so it can't work alone";
        return Ok(Err(text.to_owned()));
    }
    let created = app.agents.create(Task {
        agent,
        folder,
        text,
        images: Vec::new(),
        worktree: true,
        options: setup.options.clone(),
        // It makes the session a guarded one, whatever the setup says.
        outside: event.map(|event| {
            let title = event.about.unwrap_or_else(|| schedule.name.clone());
            (title, event.outside)
        }),
        begin: None,
        begun: Begun {
            setup: Some(setup.name.clone()),
            permission: match by_event {
                true => Permission::Ask,
                false => setup.permission,
            },
            apps: found.apps,
        },
        schedule: Some(OfSchedule {
            id,
            name: schedule.name.clone(),
            commands: match by_event {
                true => Vec::new(),
                false => schedule.commands.clone(),
            },
            before,
            over: false,
            waits: false,
            heard: false,
            event: by_event,
        }),
    });
    Ok(created.await?.map(|session| session.id))
}

/// It waited for a place, and then it had no reason to start any more.
async fn skip(app: &App, num: i64, why: String) -> Result<()> {
    write(app, move |conn| {
        conn.execute(
            "UPDATE schedule_runs SET state = 'skipped', note = ?2, began = NULL WHERE num = ?1",
            params![num, why],
        )?;
        Ok(())
    })
    .await
}

/// Notes how long it has worked so far, for the limit of the day, if the server ends now.
async fn note_time(app: &App, num: i64, began: Instant) -> Result<()> {
    let ms = app.schedules.ms(began.elapsed());
    write(app, move |conn| {
        let sql = "UPDATE schedule_runs SET ms = ?2 WHERE num = ?1 AND state = 'working'";
        conn.execute(sql, params![num, ms])?;
        Ok(())
    })
    .await
}

/// What the agent does after the end of its run.
#[derive(Clone, Copy, PartialEq)]
enum After {
    Nothing,
    Works,
    /// It waits for the user, as in every other session.
    Asks,
}

/// Waits until the turn ends, needs somebody or takes too long.
async fn follow(
    app: &Arc<App>,
    num: i64,
    session: &str,
    most: i64,
    by_event: bool,
    stop: &CancellationToken,
) -> Result<(End, After)> {
    enum Why {
        Done,
        Needs,
        Late,
        Stopped,
    }
    let agents = &app.agents;
    let mut news = agents.store.sessions();
    let late = sleep(app.schedules.time(most));
    tokio::pin!(late);
    let began = Instant::now();
    let minute = app.schedules.time(MINUTE);
    let mut minutes = tokio::time::interval_at(tokio::time::Instant::now() + minute, minute);
    minutes.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let why = loop {
        let status = {
            let sessions = news.borrow_and_update();
            sessions.get(session).map(|entry| {
                let is_over = entry.queue.messages.is_empty() || entry.queue.paused;
                (entry.session.status, is_over)
            })
        };
        match status {
            None => break Why::Stopped,
            Some((Status::NeedsYou, _)) => break Why::Needs,
            Some((Status::Done, true)) => break Why::Done,
            Some(_) => {}
        }
        tokio::select! {
            biased;
            () = stop.cancelled() => break Why::Stopped,
            changed = news.changed() => if changed.is_err() { break Why::Stopped },
            () = &mut late => break Why::Late,
            _ = minutes.tick() => note_time(app, num, began).await?,
        }
    };
    // Before the end, because that closes what was asked.
    let asked = match why {
        Why::Needs => open_request(&rows(app, session).await?),
        _ => None,
    };
    let after = match why {
        Why::Done => After::Nothing,
        Why::Needs if by_event && asking(app, session) < MOST_ASKING => After::Asks,
        _ => After::Works,
    };
    if after == After::Works {
        helpers::end(agents, session).await;
    }
    let heard = agents.alone.take(session);
    let end = match why {
        Why::Done if let Some(asked) = heard.asked => End::new(RunState::NeedsYou, asked),
        Why::Needs => End {
            // A list of commands doesn't count there.
            wanted: heard.wanted.filter(|_| !by_event),
            ..End::new(
                RunState::NeedsYou,
                asked.as_deref().unwrap_or("It needed you to go on"),
            )
        },
        Why::Late => {
            let minutes = many(most / MINUTE, "minute");
            End::failed(format!("It took longer than {minutes}"))
        }
        Why::Stopped => End {
            stopped: true,
            ..End::failed("It was stopped")
        },
        Why::Done => {
            let rows = rows(app, session).await?;
            let last = rows.last().map(|row| &row.body);
            match (last, heard.finish) {
                (
                    Some(RowBody::Notice {
                        text,
                        action: Some(Action::SignIn),
                        ..
                    }),
                    _,
                ) => End::new(RunState::NeedsYou, text),
                (
                    Some(RowBody::Notice {
                        level: Level::Error,
                        text,
                        ..
                    }),
                    _,
                ) => End::failed(text),
                (Some(RowBody::Notice { text, .. }), _) if text == "Stopped" => End {
                    stopped: true,
                    ..End::failed("It was stopped")
                },
                (Some(RowBody::Notice { text, .. }), None) => End::failed(text),
                (_, Some(finish)) => End::new(
                    match finish.result {
                        Finish::NothingNew => RunState::NothingNew,
                        Finish::News => RunState::News,
                    },
                    finish.line,
                ),
                // Somebody should look at it.
                (_, None) => End::new(RunState::News, answer(&rows)),
            }
        }
    };
    Ok((end, after))
}

/// How many other sessions of events wait for an answer.
fn asking(app: &App, session: &str) -> usize {
    let sessions = app.agents.store.sessions();
    let sessions = sessions.borrow();
    let others = sessions.values().map(|entry| &entry.session);
    others
        .filter(|one| one.id != session && one.status == Status::NeedsYou)
        .filter(|one| one.schedule.as_ref().is_some_and(|of| of.event))
        .count()
}

async fn rows(app: &App, session: &str) -> Result<Vec<Row>> {
    let num = app.store.session_num(session).unwrap_or_default();
    let read = app
        .store
        .read(move |conn| read_rows(conn, num, None, MAX_ROWS));
    let mut rows = read.await?.rows;
    rows.sort_by_key(|row| row.index);
    Ok(rows)
}

/// What the session waits for, in words.
fn open_request(rows: &[Row]) -> Option<String> {
    use crate::model::{AskState, CommandState, ProposalState, QuestionState, SecretState};
    rows.iter().rev().find_map(|row| match &row.body {
        RowBody::Ask {
            title,
            detail,
            state: AskState::Open,
            ..
        } => {
            let first = detail.lines().next().unwrap_or_default();
            Some(format!("It wanted to: {title}. {first}"))
        }
        RowBody::Command {
            command,
            state: CommandState::Waiting,
            ..
        } => Some(format!("It wanted to run: {command}")),
        RowBody::Question {
            message,
            state: QuestionState::Open,
            ..
        } => Some(format!("It had a question: {message}")),
        RowBody::Secret {
            name,
            state: SecretState::Waiting,
            ..
        } => Some(format!("It needed a value for {name}")),
        RowBody::Proposal {
            title,
            state: ProposalState::Waiting,
            ..
        } => Some(format!("It wrote something for you to send: {title}")),
        _ => None,
    })
}

/// The first line of the last answer.
fn answer(rows: &[Row]) -> String {
    let text = rows.iter().rev().find_map(|row| match &row.body {
        RowBody::Text { text, .. } => text.lines().find(|line| !line.trim().is_empty()),
        _ => None,
    });
    text.unwrap_or("It ended without an answer").to_owned()
}

/// Notes how a run ended, and pauses a schedule that does not go well.
async fn finish(app: &App, num: i64, end: End, ms: i64) -> Result<()> {
    let wanted = end.wanted.map(|wanted| serde_json::to_string(&wanted));
    let wanted = wanted.transpose()?;
    let now = app.schedules.now();
    write(app, move |conn| {
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE schedule_runs SET state = ?2, note = ?3, ms = ?4, wanted = ?5 WHERE num = ?1",
            params![num, word(end.state), end.note, ms, wanted],
        )?;
        let of: Option<(String, bool)> = tx
            .query_row(
                "SELECT schedule, event IS NOT NULL FROM schedule_runs WHERE num = ?1",
                [num],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let went_well = match &of {
            // To ask is how such a run goes.
            Some((_, true)) => end.state != RunState::Failed,
            _ => matches!(end.state, RunState::NothingNew | RunState::News),
        };
        match of.map(|(id, _)| id).filter(|_| !end.stopped) {
            Some(id) if went_well => {
                tx.execute("UPDATE schedules SET failures = 0 WHERE id = ?1", [id])?;
            }
            Some(id) => count_failure(&tx, &id, now)?,
            None => {}
        }
        tx.commit()?;
        Ok(())
    })
    .await
}

/// Deletes the copy of a run that found nothing, and its branch, when nothing is in them.
async fn clean(app: &Arc<App>, session: &str) {
    let num = app.store.session_num(session).unwrap_or_default();
    let of = session.to_owned();
    let read = app.store.read(move |conn| {
        let copy: Option<String> = conn
            .query_row("SELECT path FROM copies WHERE session = ?1", [of], |row| {
                row.get(0)
            })
            .optional()?;
        Ok((copy, read_live(conn, num)?.and_then(|live| live.base)))
    });
    let Ok((Some(copy), Some(base))) = read.await else {
        return;
    };
    let Some(session) = app.agents.session(session) else {
        return;
    };
    let project = app.agents.project_of(&session.id);
    match copies::remove(&app.agents, &copy, false).await {
        Ok(Ok(())) => app.copies_space.forget(),
        // It stays in the list of copies.
        Ok(Err(_)) => return,
        Err(error) => {
            log(format_args!("cannot delete the copy of a run: {error:#}"));
            return;
        }
    }
    let (Some(project), Some(branch)) = (project, session.branch) else {
        return;
    };
    let deleted = async {
        let git = Git::new(Path::new(&project), git::TIME).await?;
        // Only when it is still where it began.
        let name = format!("refs/heads/{branch}");
        git.answer(["update-ref", "-d", "--no-deref", &name, &base])
            .await
    };
    if branch.starts_with("ade/")
        && let Err(problem) = deleted.await
    {
        log(format_args!("cannot delete the branch of a run: {problem}"));
    }
}
