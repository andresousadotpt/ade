//! SQLite storage: one writer thread, a few read connections.
//!
//! **Order of work.** An event is numbered, saved and committed, and only then made visible to
//! sockets. So a number that an app has seen is always on disk, and a restarted server continues
//! after it.
//!
//! **Grouping.** The writer commits at once if the last commit was at least [`GROUP`] ago.
//! Otherwise it collects events until then. A lone event has no added delay, and a busy server
//! makes at most 125 commits a second, however many events arrive.
//!
//! **Text that is still streaming** is not in its row. A reader joins it from the events, and the
//! final text is saved in the row when it ends. This keeps the cost of each new piece small,
//! however long the text is.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::{oneshot, watch};

use crate::log;
use crate::model::{AskState, Event, EventBody, Level, Row, RowBody, Session, Status, ToolState};
use crate::transcript::row_id;

pub const DB_FILE: &str = "ade.sqlite3";

/// How long events may be collected before they are committed and sent together.
const GROUP: Duration = Duration::from_millis(8);
/// More missed events than this gives a reset instead of a replay.
pub const MAX_REPLAY_EVENTS: i64 = 2_000;
/// More waiting bytes than this gives a reset instead of a replay.
const MAX_WAITING_BYTES: i64 = 4 * 1024 * 1024;
/// Limits of one `events` message, so that a replay never holds much memory.
const CHUNK_EVENTS: i64 = 500;
const CHUNK_BYTES: usize = 256 * 1024;
const MAX_IDLE_READERS: usize = 4;
/// The longest event that is made by joining pieces of text.
const MAX_JOINED: usize = 64 * 1024;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sessions (
    num        INTEGER PRIMARY KEY,
    id         TEXT NOT NULL UNIQUE,
    title      TEXT NOT NULL,
    project    TEXT NOT NULL,
    agent      TEXT NOT NULL,
    status     TEXT NOT NULL,
    last_seq   INTEGER NOT NULL,
    row_count  INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
-- json is the complete event, exactly as it is sent.
CREATE TABLE IF NOT EXISTS events (
    session INTEGER NOT NULL,
    seq     INTEGER NOT NULL,
    json    TEXT NOT NULL,
    PRIMARY KEY (session, seq)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS rows (
    session   INTEGER NOT NULL,
    idx       INTEGER NOT NULL,
    id        TEXT NOT NULL,
    first_seq INTEGER NOT NULL,
    last_seq  INTEGER NOT NULL,
    ts        INTEGER NOT NULL,
    body      TEXT NOT NULL,
    PRIMARY KEY (session, idx)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS rows_by_id ON rows (session, id);
-- Apart from the rows, so that reading rows never touches large outputs.
CREATE TABLE IF NOT EXISTS outputs (
    session INTEGER NOT NULL,
    row_id  TEXT NOT NULL,
    text    TEXT NOT NULL,
    PRIMARY KEY (session, row_id)
);
-- Sessions with a real agent. agent_session is the agent's own id, needed to continue it.
CREATE TABLE IF NOT EXISTS live (
    session       INTEGER PRIMARY KEY,
    folder        TEXT NOT NULL,
    agent_session TEXT
);
-- Connected phones. key_hash is the SHA-256 of the key, which only the phone has.
CREATE TABLE IF NOT EXISTS phones (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    key_hash     BLOB NOT NULL,
    added_at     INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL
);
";

/// A session and its number in the database.
#[derive(Debug, Clone)]
pub struct Entry {
    pub num: i64,
    pub session: Session,
}

/// The committed state of every session, by id.
pub type Sessions = HashMap<String, Entry>;

/// The answer after a commit: the number of the last event.
pub type Saved = oneshot::Receiver<Result<i64, String>>;

/// What a real agent adds to its session, in one transaction.
#[derive(Default)]
pub struct Work {
    pub create: Option<NewSession>,
    pub agent_session: Option<String>,
    /// The full texts of rows, by row id.
    pub outputs: Vec<(String, String)>,
    pub bodies: Vec<EventBody>,
}

impl Work {
    /// About how much memory this needs.
    pub fn size(&self) -> usize {
        let outputs: usize = self.outputs.iter().map(|(_, text)| text.len()).sum();
        let texts: usize = self
            .bodies
            .iter()
            .map(|body| match body {
                EventBody::TextDelta { text, .. } => text.len(),
                _ => 0,
            })
            .sum();
        outputs + texts
    }
}

pub struct NewSession {
    pub title: String,
    pub project: String,
    pub agent: String,
    pub folder: String,
}

/// What the server must know to continue a session with a real agent.
pub struct LiveSession {
    pub folder: String,
    pub agent_session: Option<String>,
}

struct Append {
    session: String,
    work: Work,
    /// Pieces of text that arrive together may become one event.
    join: bool,
    replies: Vec<oneshot::Sender<Result<i64, String>>>,
}

#[expect(
    clippy::large_enum_variant,
    reason = "nearly every job is the large one, and a box would cost time for each event"
)]
enum Job {
    Append(Append),
    /// Anything that is not part of a session.
    Other(Other),
}

type Other = Box<dyn FnOnce(&Connection) + Send>;

pub struct Store {
    path: PathBuf,
    writer: SyncSender<Job>,
    readers: Mutex<Vec<Connection>>,
    sessions: watch::Receiver<Sessions>,
}

/// The next events for a socket.
pub enum Pull {
    /// `last` is the number of the last event in `json`, a JSON array.
    Events {
        json: String,
        last: i64,
        more: bool,
    },
    UpToDate,
    /// Too far behind, or ahead of the database.
    Reset {
        seq: i64,
    },
}

impl Store {
    pub fn open(folder: &Path) -> Result<Arc<Self>> {
        let path = folder.join(DB_FILE);
        let mut conn = Connection::open(&path).context("cannot open the database")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // FULL syncs the log at each commit, before readers can see it. NORMAL would survive a
        // crash of this process, but not one of the whole machine. On a Mac, only `fullfsync`
        // also empties the cache of the disk, which a power cut would lose. It costs about
        // 0.5 ms for each commit. Other systems ignore it, because their sync already does this.
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update(None, "fullfsync", true)?;
        conn.execute_batch(SCHEMA)?;

        let mut sessions = load_sessions(&conn)?;
        end_interrupted(&mut conn, &mut sessions)?;
        let (publish, committed) = watch::channel(sessions.clone());
        let (writer, jobs) = sync_channel(1024);
        std::thread::Builder::new()
            .name("store-writer".into())
            .spawn(move || write_loop(conn, &jobs, sessions, &publish))?;
        Ok(Arc::new(Self {
            path,
            writer,
            readers: Mutex::default(),
            sessions: committed,
        }))
    }

    /// The committed state. It changes after each commit, never before.
    pub fn sessions(&self) -> watch::Receiver<Sessions> {
        self.sessions.clone()
    }

    pub fn session_num(&self, id: &str) -> Option<i64> {
        self.sessions.borrow().get(id).map(|entry| entry.num)
    }

    /// Every session, newest first.
    pub fn list(&self) -> Vec<Session> {
        newest_first(&self.sessions.borrow())
    }

    /// Queues events. The order of calls is the order of numbers. The answer arrives after the
    /// commit, with the number of the last event.
    pub fn append(&self, session: &str, bodies: Vec<EventBody>) -> Result<Saved> {
        let work = Work {
            bodies,
            ..Work::default()
        };
        self.queue(session, work, false)
    }

    /// Like `append`, for a session with a real agent.
    pub fn save(&self, session: &str, work: Work) -> Result<Saved> {
        self.queue(session, work, true)
    }

    fn queue(&self, session: &str, work: Work, join: bool) -> Result<Saved> {
        let (reply, answer) = oneshot::channel();
        self.writer
            .try_send(Job::Append(Append {
                session: session.to_owned(),
                work,
                join,
                replies: vec![reply],
            }))
            .map_err(|_| anyhow!("the server is too busy to save this"))?;
        Ok(answer)
    }

    /// Queues `work` for the writer thread, which has the only connection that writes. Once
    /// queued, it runs even if nobody waits for the answer.
    pub fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<oneshot::Receiver<Result<T>>> {
        let (reply, answer) = oneshot::channel();
        let work = move |conn: &Connection| {
            let _ = reply.send(work(conn));
        };
        self.writer
            .try_send(Job::Other(Box::new(work)))
            .map_err(|_| anyhow!("the server is too busy to save this"))?;
        Ok(answer)
    }

    /// Runs `work` with a read connection, away from the async threads.
    pub async fn read<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let idle = store.lock_readers().pop();
            let conn = match idle {
                Some(conn) => conn,
                None => {
                    let conn = Connection::open(&store.path)?;
                    conn.pragma_update(None, "query_only", true)?;
                    conn
                }
            };
            let result = work(&conn);
            let mut readers = store.lock_readers();
            if readers.len() < MAX_IDLE_READERS {
                readers.push(conn);
            }
            result
        })
        .await?
    }

    fn lock_readers(&self) -> std::sync::MutexGuard<'_, Vec<Connection>> {
        self.readers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn newest_first(sessions: &Sessions) -> Vec<Session> {
    let mut list: Vec<_> = sessions.values().map(|e| e.session.clone()).collect();
    list.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    list
}

// ---- Writing ----

fn write_loop(
    mut conn: Connection,
    jobs: &Receiver<Job>,
    mut sessions: Sessions,
    publish: &watch::Sender<Sessions>,
) {
    let mut last_commit: Option<Instant> = None;
    while let Ok(first) = jobs.recv() {
        let mut batch = match first {
            Job::Append(job) => vec![job],
            Job::Other(work) => {
                work(&conn);
                continue;
            }
        };
        let mut others = Vec::new();
        let deadline = last_commit.map(|at| at + GROUP);
        loop {
            let wait = deadline.map_or(Duration::ZERO, |at| {
                at.saturating_duration_since(Instant::now())
            });
            match jobs.recv_timeout(wait) {
                Ok(Job::Append(job)) => add_to_batch(&mut batch, job),
                Ok(Job::Other(work)) => others.push(work),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
            if batch.len() >= 1024 {
                break;
            }
        }

        match save(&mut conn, &sessions, &batch) {
            Ok(changed) => {
                last_commit = Some(Instant::now());
                for (id, entry) in &changed {
                    sessions.insert(id.clone(), entry.clone());
                }
                publish.send_modify(|state| state.extend(changed));
                for job in batch {
                    let answer = sessions
                        .get(&job.session)
                        .map(|entry| entry.session.last_seq)
                        .ok_or_else(|| "unknown session".to_owned());
                    for reply in job.replies {
                        // The caller may have gone. The events are saved either way.
                        let _ = reply.send(answer.clone());
                    }
                }
            }
            // Nothing was committed and `sessions` is unchanged, so the numbers are free again.
            Err(error) => {
                log(format_args!("saving failed: {error:#}"));
                for reply in batch.into_iter().flat_map(|job| job.replies) {
                    let _ = reply.send(Err("saving failed".to_owned()));
                }
            }
        }
        for work in others {
            work(&conn);
        }
    }
}

/// Adds a job, or joins its piece of text to the previous one of the same row.
fn add_to_batch(batch: &mut Vec<Append>, job: Append) {
    if job.join
        && job.work.agent_session.is_none()
        && let [EventBody::TextDelta { row_id, text }] = job.work.bodies.as_slice()
        && let Some(before) = batch.iter_mut().rev().find(|j| j.session == job.session)
        && let Some(EventBody::TextDelta {
            row_id: same,
            text: start,
        }) = before.work.bodies.last_mut()
        && same == row_id
        && start.len() + text.len() <= MAX_JOINED
    {
        start.push_str(text);
        before.replies.extend(job.replies);
    } else {
        batch.push(job);
    }
}

/// Saves a batch in one transaction, and returns the sessions that changed.
fn save(conn: &mut Connection, sessions: &Sessions, batch: &[Append]) -> Result<Sessions> {
    let tx = conn.transaction()?;
    let mut changed = Sessions::new();
    let now = now_ms();
    for job in batch {
        if let Some(new) = &job.work.create {
            let entry = create_session(&tx, &job.session, new, sessions, &changed)?;
            changed.insert(job.session.clone(), entry);
        } else if !changed.contains_key(&job.session) {
            let Some(entry) = sessions.get(&job.session) else {
                continue;
            };
            changed.insert(job.session.clone(), entry.clone());
        }
        if let Some(entry) = changed.get_mut(&job.session) {
            if let Some(agent_session) = &job.work.agent_session {
                tx.prepare_cached("UPDATE live SET agent_session = ?2 WHERE session = ?1")?
                    .execute(params![entry.num, agent_session])?;
            }
            for (row_id, text) in &job.work.outputs {
                save_output(&tx, entry.num, row_id, text)?;
            }
            for body in &job.work.bodies {
                apply(&tx, entry, now, body.clone())?;
            }
        }
    }
    for entry in changed.values() {
        save_session(&tx, entry)?;
    }
    tx.commit()?;
    Ok(changed)
}

fn create_session(
    conn: &Connection,
    id: &str,
    new: &NewSession,
    sessions: &Sessions,
    changed: &Sessions,
) -> Result<Entry> {
    let used = sessions.values().chain(changed.values()).map(|e| e.num);
    let num = used.max().unwrap_or(0) + 1;
    conn.execute(
        "INSERT INTO live (session, folder) VALUES (?1, ?2)",
        params![num, new.folder],
    )?;
    Ok(Entry {
        num,
        session: Session {
            id: id.to_owned(),
            title: new.title.clone(),
            project: new.project.clone(),
            agent: new.agent.clone(),
            status: Status::Running,
            last_seq: 0,
            row_count: 0,
            updated_at: 0,
            live: true,
        },
    })
}

/// Ends the turns that a previous server left open. Made-up sessions are left alone.
fn end_interrupted(conn: &mut Connection, sessions: &mut Sessions) -> Result<()> {
    let tx = conn.transaction()?;
    let working = |entry: &&mut Entry| entry.session.live && entry.session.status != Status::Done;
    for entry in sessions.values_mut().filter(working) {
        let open: Vec<(String, String)> = tx
            .prepare(
                "SELECT id, body ->> 'type' FROM rows WHERE session = ?1
                   AND (body ->> 'done' = 0 OR body ->> 'state' IN ('running', 'open'))
                 ORDER BY idx",
            )?
            .query_map([entry.num], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut bodies: Vec<EventBody> = open
            .into_iter()
            .map(|(row_id, kind)| match kind.as_str() {
                "text" => EventBody::TextEnd { row_id },
                "ask" => EventBody::AskEnd {
                    row_id,
                    answer: None,
                },
                _ => EventBody::ToolEnd {
                    row_id,
                    ok: false,
                    result: "failed".to_owned(),
                    preview: String::new(),
                    output_bytes: 0,
                },
            })
            .collect();
        bodies.push(EventBody::Notice {
            row_id: row_id("notice"),
            level: Level::Error,
            text: "ADE stopped while the agent was working".to_owned(),
            action: None,
        });
        bodies.push(EventBody::Status {
            status: Status::Done,
        });
        for body in bodies {
            apply(&tx, entry, now_ms(), body)?;
        }
        save_session(&tx, entry)?;
    }
    Ok(tx.commit()?)
}

/// Saves one event, and updates its row and `entry`. The caller saves `entry` and commits.
pub fn apply(conn: &Connection, entry: &mut Entry, ts: i64, body: EventBody) -> Result<()> {
    let num = entry.num;
    let session = &mut entry.session;
    let seq = session.last_seq + 1;
    let ts = ts.max(session.updated_at);

    match &body {
        EventBody::User { row_id, text } => {
            let row = RowBody::User { text: text.clone() };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::TextStart { row_id } => {
            let row = RowBody::Text {
                text: String::new(),
                done: false,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::TextDelta { row_id, .. } => {
            let changed = conn
                .prepare_cached("UPDATE rows SET last_seq = ?3 WHERE session = ?1 AND id = ?2")?
                .execute(params![num, row_id, seq])?;
            if changed != 1 {
                bail!("text for an unknown row");
            }
        }
        EventBody::TextEnd { row_id } => {
            let first: i64 = conn
                .prepare_cached("SELECT first_seq FROM rows WHERE session = ?1 AND id = ?2")?
                .query_row(params![num, row_id], |row| row.get(0))?;
            let row = RowBody::Text {
                text: join_text(conn, num, row_id, first, seq)?,
                done: true,
            };
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::ToolStart {
            row_id,
            verb,
            target,
        } => {
            let row = RowBody::Tool {
                verb: verb.clone(),
                target: target.clone(),
                state: ToolState::Running,
                result: String::new(),
                preview: String::new(),
                output_bytes: 0,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::ToolEnd {
            row_id,
            ok,
            result,
            preview,
            output_bytes,
        } => {
            let RowBody::Tool { verb, target, .. } = read_body(conn, num, row_id)? else {
                bail!("a tool ended in a row that is not a tool");
            };
            let row = RowBody::Tool {
                verb,
                target,
                state: if *ok {
                    ToolState::Ok
                } else {
                    ToolState::Failed
                },
                result: result.clone(),
                preview: preview.clone(),
                output_bytes: *output_bytes,
            };
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::ToolUpdate {
            row_id,
            verb,
            target,
        } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Tool {
                verb: old_verb,
                target: old_target,
                ..
            } = &mut row
            else {
                bail!("a tool changed in a row that is not a tool");
            };
            old_verb.clone_from(verb);
            old_target.clone_from(target);
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::Ask {
            row_id,
            title,
            detail,
            detail_bytes,
            options,
        } => {
            let row = RowBody::Ask {
                title: title.clone(),
                detail: detail.clone(),
                detail_bytes: *detail_bytes,
                options: options.clone(),
                state: AskState::Open,
                answer: None,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::AskEnd { row_id, answer } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Ask {
                state,
                answer: chosen,
                ..
            } = &mut row
            else {
                bail!("an answer in a row that is not an approval");
            };
            *state = match answer {
                Some(_) => AskState::Answered,
                None => AskState::Cancelled,
            };
            chosen.clone_from(answer);
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::Notice {
            row_id,
            level,
            text,
            action,
        } => {
            let row = RowBody::Notice {
                level: *level,
                text: text.clone(),
                action: *action,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::Status { status } => session.status = *status,
    }

    let json = serde_json::to_string(&Event { seq, ts, body })?;
    conn.prepare_cached("INSERT INTO events (session, seq, json) VALUES (?1, ?2, ?3)")?
        .execute(params![num, seq, json])?;
    session.last_seq = seq;
    session.updated_at = ts;
    Ok(())
}

fn insert_row(
    conn: &Connection,
    num: i64,
    session: &mut Session,
    id: &str,
    seq: i64,
    ts: i64,
    body: &RowBody,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO rows (session, idx, id, first_seq, last_seq, ts, body)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6)",
    )?
    .execute(params![
        num,
        session.row_count,
        id,
        seq,
        ts,
        serde_json::to_string(body)?
    ])?;
    session.row_count += 1;
    Ok(())
}

fn read_body(conn: &Connection, num: i64, row_id: &str) -> Result<RowBody> {
    let body: String = conn
        .prepare_cached("SELECT body FROM rows WHERE session = ?1 AND id = ?2")?
        .query_row(params![num, row_id], |row| row.get(0))?;
    Ok(serde_json::from_str(&body)?)
}

fn finish_row(conn: &Connection, num: i64, id: &str, seq: i64, body: &RowBody) -> Result<()> {
    conn.prepare_cached("UPDATE rows SET last_seq = ?3, body = ?4 WHERE session = ?1 AND id = ?2")?
        .execute(params![num, id, seq, serde_json::to_string(body)?])?;
    Ok(())
}

pub fn create_tables(conn: &Connection) -> Result<()> {
    Ok(conn.execute_batch(SCHEMA)?)
}

pub fn save_session(conn: &Connection, entry: &Entry) -> Result<()> {
    let s = &entry.session;
    conn.prepare_cached(
        "INSERT INTO sessions
             (num, id, title, project, agent, status, last_seq, row_count, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (num) DO UPDATE SET status = ?6, last_seq = ?7, row_count = ?8,
             updated_at = ?9",
    )?
    .execute(params![
        entry.num,
        s.id,
        s.title,
        s.project,
        s.agent,
        status_name(s.status),
        s.last_seq,
        s.row_count,
        s.updated_at
    ])?;
    Ok(())
}

pub fn save_output(conn: &Connection, num: i64, row_id: &str, text: &str) -> Result<()> {
    conn.prepare_cached("INSERT INTO outputs (session, row_id, text) VALUES (?1, ?2, ?3)")?
        .execute(params![num, row_id, text])?;
    Ok(())
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::Running => "running",
        Status::NeedsYou => "needs_you",
        Status::Done => "done",
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

// ---- Reading ----

const SESSION_COLUMNS: &str =
    "num, id, title, project, agent, status, last_seq, row_count, updated_at,
     EXISTS (SELECT 1 FROM live WHERE live.session = sessions.num)";

fn read_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    let status: String = row.get(5)?;
    Ok(Entry {
        num: row.get(0)?,
        session: Session {
            id: row.get(1)?,
            title: row.get(2)?,
            project: row.get(3)?,
            agent: row.get(4)?,
            status: match status.as_str() {
                "running" => Status::Running,
                "needs_you" => Status::NeedsYou,
                _ => Status::Done,
            },
            last_seq: row.get(6)?,
            row_count: row.get(7)?,
            updated_at: row.get(8)?,
            live: row.get(9)?,
        },
    })
}

fn load_sessions(conn: &Connection) -> Result<Sessions> {
    let mut statement = conn.prepare(&format!("SELECT {SESSION_COLUMNS} FROM sessions"))?;
    let entries = statement.query_map([], read_entry)?;
    entries
        .map(|entry| entry.map(|e| (e.session.id.clone(), e)))
        .collect::<rusqlite::Result<_>>()
        .map_err(Into::into)
}

/// Rows from `start`, or the last rows, with the session as it was at the same commit.
pub fn read_rows(
    conn: &Connection,
    num: i64,
    start: Option<i64>,
    limit: i64,
) -> Result<(Session, Vec<Row>)> {
    // One transaction, so that the session, the rows and the streaming text agree.
    let tx = conn.unchecked_transaction()?;
    let session = tx
        .prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions WHERE num = ?1"
        ))?
        .query_row([num], read_entry)?
        .session;
    let start = start.unwrap_or(session.row_count - limit).max(0);
    let mut statement = tx.prepare_cached(
        "SELECT id, idx, first_seq, last_seq, ts, body FROM rows
         WHERE session = ?1 AND idx >= ?2 AND idx < ?3 ORDER BY idx",
    )?;
    let mut found = statement.query(params![num, start, start.saturating_add(limit)])?;
    let mut rows = Vec::new();
    while let Some(row) = found.next()? {
        let mut row = Row {
            id: row.get(0)?,
            index: row.get(1)?,
            first_seq: row.get(2)?,
            last_seq: row.get(3)?,
            ts: row.get(4)?,
            body: serde_json::from_str(row.get_ref(5)?.as_str()?)?,
        };
        if let RowBody::Text { text, done: false } = &mut row.body {
            *text = join_text(&tx, num, &row.id, row.first_seq, row.last_seq)?;
        }
        rows.push(row);
    }
    Ok((session, rows))
}

/// Joins the pieces of one text row from its events.
fn join_text(conn: &Connection, num: i64, row_id: &str, first: i64, last: i64) -> Result<String> {
    let mut statement = conn.prepare_cached(
        "SELECT json ->> 'text' FROM events
         WHERE session = ?1 AND seq BETWEEN ?2 AND ?3
           AND json ->> 'kind' = 'text_delta' AND json ->> 'rowId' = ?4
         ORDER BY seq",
    )?;
    let mut pieces = statement.query(params![num, first, last, row_id])?;
    let mut text = String::new();
    while let Some(piece) = pieces.next()? {
        text.push_str(piece.get_ref(0)?.as_str()?);
    }
    Ok(text)
}

pub fn read_output(conn: &Connection, num: i64, row_id: &str) -> Result<Option<String>> {
    Ok(conn
        .prepare_cached("SELECT text FROM outputs WHERE session = ?1 AND row_id = ?2")?
        .query_row(params![num, row_id], |row| row.get(0))
        .optional()?)
}

/// What is needed to continue a session. Nothing for a made-up one.
pub fn read_live(conn: &Connection, num: i64) -> Result<Option<LiveSession>> {
    Ok(conn
        .prepare_cached("SELECT folder, agent_session FROM live WHERE session = ?1")?
        .query_row([num], |row| {
            Ok(LiveSession {
                folder: row.get(0)?,
                agent_session: row.get(1)?,
            })
        })
        .optional()?)
}

/// The last message of the user, if the agent refused it because nobody was signed in. This looks
/// at how the last turn ended, so it also works after a restart, and only once.
pub fn read_refused_message(conn: &Connection, num: i64) -> Result<Option<String>> {
    let refused: bool = conn.query_row(
        "SELECT EXISTS (
           SELECT 1
             FROM (SELECT seq, json FROM events
                    WHERE session = ?1 AND json ->> 'kind' = 'status'
                    ORDER BY seq DESC LIMIT 1) AS ended
             JOIN events AS reason ON reason.session = ?1 AND reason.seq = ended.seq - 1
            WHERE ended.json ->> 'status' = 'done'
              AND reason.json ->> 'kind' = 'notice'
              AND reason.json ->> 'action' = 'sign_in')",
        [num],
        |row| row.get(0),
    )?;
    if !refused {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            "SELECT body ->> 'text' FROM rows WHERE session = ?1 AND body ->> 'type' = 'user'
              ORDER BY idx DESC LIMIT 1",
            [num],
            |row| row.get(0),
        )
        .optional()?)
}

/// Reads the next events after `after`, or says that the reader is too far behind.
pub fn pull(conn: &Connection, num: i64, after: i64) -> Result<Pull> {
    // One transaction, so that no commit can land between the check and the read.
    let tx = conn.unchecked_transaction()?;
    let newest: i64 = tx
        .prepare_cached("SELECT last_seq FROM sessions WHERE num = ?1")?
        .query_row([num], |row| row.get(0))?;
    if after == newest {
        return Ok(Pull::UpToDate);
    }
    if after > newest || newest - after > MAX_REPLAY_EVENTS {
        return Ok(Pull::Reset { seq: newest });
    }

    let mut statement = tx.prepare_cached(
        "SELECT seq, json FROM events WHERE session = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
    )?;
    let mut events = statement.query(params![num, after, CHUNK_EVENTS])?;
    let mut json = String::from("[");
    let mut last = after;
    while let Some(event) = events.next()? {
        if last > after {
            json.push(',');
        }
        last = event.get(0)?;
        json.push_str(event.get_ref(1)?.as_str()?);
        if json.len() >= CHUNK_BYTES {
            break;
        }
    }
    json.push(']');

    let more = last < newest;
    if more {
        let waiting: i64 = tx
            .prepare_cached(
                "SELECT sum(octet_length(json)) FROM events WHERE session = ?1 AND seq > ?2",
            )?
            .query_row(params![num, after], |row| row.get(0))?;
        if waiting > MAX_WAITING_BYTES {
            return Ok(Pull::Reset { seq: newest });
        }
    }
    Ok(Pull::Events { json, last, more })
}
