//! `ade-daemon seed`: fills a folder with made-up sessions.

use std::path::Path;

use anyhow::{Result, bail};
use rusqlite::Connection;

use crate::content::{self, Rng};
use crate::model::{Begun, EventBody, Session, Status};
use crate::store::{self, DB_FILE, Entry};

/// 31 December 2026, 12:00 UTC. Fixed, so that the same numbers give the same data.
const NEWEST_MS: i64 = 1_798_718_400_000;

/// Replaces the database in `folder`.
pub fn seed(folder: &Path, sessions: usize, events: i64) -> Result<Vec<Session>> {
    if sessions == 0 || events < 2 {
        bail!("ask for at least 1 session and 2 events");
    }
    let new = folder.join(format!("{DB_FILE}.new"));
    remove(&new)?;
    let mut conn = Connection::open(&new)?;
    // Safe here: a broken seed never replaces the database, and can simply run again.
    conn.pragma_update(None, "journal_mode", "OFF")?;
    conn.pragma_update(None, "synchronous", "OFF")?;
    store::create_tables(&conn)?;

    let mut made = Vec::new();
    for index in 0..sessions {
        let mut rng = Rng::new(index as u64 + 1);
        let events = if index == 0 {
            events
        } else {
            rng.range(500, 3_000) as i64
        };
        let tx = conn.transaction()?;
        made.push(fill_session(&tx, &mut rng, index, events)?);
        tx.commit()?;
    }
    conn.close().map_err(|(_, error)| error)?;

    for suffix in ["-wal", "-shm"] {
        remove(&folder.join(format!("{DB_FILE}{suffix}")))?;
    }
    std::fs::rename(new, folder.join(DB_FILE))?;
    Ok(made)
}

fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Writes events into one session until it has exactly `total`.
struct Filler<'a> {
    conn: &'a Connection,
    rng: &'a mut Rng,
    entry: Entry,
    ts: i64,
    total: i64,
}

impl Filler<'_> {
    fn left(&self) -> i64 {
        self.total - self.entry.session.last_seq
    }

    fn add(&mut self, body: EventBody) -> Result<()> {
        self.ts += self.rng.range(20, 400) as i64;
        store::apply(self.conn, &mut self.entry, self.ts, body)
    }

    fn row_id(&self) -> String {
        format!("r{}", self.entry.session.row_count)
    }

    fn user(&mut self) -> Result<()> {
        let (row_id, text) = (self.row_id(), content::request(self.rng));
        self.add(EventBody::User {
            row_id,
            text,
            images: Vec::new(),
            files: Vec::new(),
            named: Vec::new(),
            comments: Vec::new(),
            from: None,
            outside: None,
        })
    }

    fn tool(&mut self) -> Result<()> {
        let row_id = self.row_id();
        let tool = content::tool(self.rng);
        self.add(EventBody::ToolStart {
            row_id: row_id.clone(),
            verb: tool.verb.to_owned(),
            target: tool.target,
            app: None,
            compaction: None,
            thought: false,
        })?;
        store::save_output(self.conn, self.entry.num, &row_id, &tool.output)?;
        self.add(EventBody::ToolEnd {
            row_id,
            ok: tool.ok,
            result: tool.result,
            exit_code: None,
            ms: None,
            preview: content::preview(&tool.output),
            output_bytes: tool.output.len() as i64,
            images: Vec::new(),
            compaction: None,
        })
    }

    /// Adds a reply, if its events fit.
    fn reply(&mut self, long: bool) -> Result<()> {
        let pieces = if long {
            let text = content::long_reply(self.rng);
            content::pieces(self.rng, &text, 20, 120)
        } else {
            let text = content::short_reply(self.rng);
            content::pieces(self.rng, &text, 60, 200)
        };
        if pieces.len() as i64 + 2 > self.left() - 1 {
            return Ok(());
        }
        let row_id = self.row_id();
        self.add(EventBody::TextStart {
            row_id: row_id.clone(),
        })?;
        for text in pieces {
            self.add(EventBody::TextDelta {
                row_id: row_id.clone(),
                text,
            })?;
        }
        self.add(EventBody::TextEnd { row_id })
    }
}

fn fill_session(conn: &Connection, rng: &mut Rng, index: usize, total: i64) -> Result<Session> {
    let agent = content::AGENTS[index % content::AGENTS.len()];
    let status = match index {
        0 | 1 => Status::Running,
        _ if index % 5 == 2 => Status::NeedsYou,
        _ => Status::Done,
    };
    let entry = Entry::new(
        index as i64 + 1,
        Session {
            id: format!("s{}", index + 1),
            title: content::TITLES[index % content::TITLES.len()].to_owned(),
            project: content::PROJECTS[index % content::PROJECTS.len()].to_owned(),
            agent: agent.to_owned(),
            status: Status::Running,
            last_seq: 0,
            row_count: 0,
            updated_at: 0,
            live: false,
            status_at: 0,
            waiting: None,
            settled: false,
            folder: None,
            branch: None,
            worktree: false,
            changes: None,
            exposed: None,
            model: None,
            steers: false,
            sees_images: None,
            guarded: false,
            items: Vec::new(),
            link: None,
            asker: None,
            side: false,
            limit: None,
            snoozed: None,
            several: None,
            schedule: None,
            begun: Begun::default(),
        },
    );
    // Each session ends about 40 minutes before the previous one.
    let ts = NEWEST_MS - index as i64 * 2_400_000 - total * 210;
    let mut fill = Filler {
        conn,
        rng,
        entry,
        ts,
        total,
    };

    // The last event is always the final status.
    while fill.left() > 1 {
        fill.user()?;
        for _ in 0..fill.rng.range(4, 14) {
            // At least 42 rows for each 100 events: 50,000 events must give 20,000 rows.
            let session = &fill.entry.session;
            let room_for_text = session.row_count * 100 > session.last_seq * 42;
            if room_for_text && fill.rng.chance(35) {
                let long = fill.rng.chance(45);
                fill.reply(long)?;
            } else if fill.left() > 2 {
                fill.tool()?;
            }
        }
    }
    fill.add(EventBody::Status { status })?;
    store::save_session(conn, &fill.entry)?;
    Ok(fill.entry.session)
}
