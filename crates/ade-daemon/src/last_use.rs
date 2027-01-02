//! How the last use of each agent went. Nobody can know whether an agent is signed in before it
//! runs, so the app says what happened the last time, and when.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use tokio_util::task::TaskTracker;

use crate::agents::lock;
use crate::log;
use crate::process::Program;
use crate::store::{Store, now_ms};

/// An agent that ADE installed. A new version of it is the same one.
pub const INSTALLED: &str = "installed";

/// Which program an agent of the file of `--agents` is. The same id can lead to another one later.
pub fn print_of(program: &Program) -> String {
    let parts = json!([program.command, program.args, program.env]);
    crate::hex(&Sha256::digest(parts.to_string()))
}

/// How often the time is written down while nothing else changes.
const SAME_MS: i64 = 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    /// It did a turn.
    Answered,
    /// A sign-in succeeded, or the agent said that it is signed in.
    SignedIn,
    /// It asked for a sign-in, or said that it is signed out.
    SignedOut,
    /// It did not start.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastUse {
    how: How,
    at: i64,
    #[serde(skip)]
    pub program: String,
}

/// As it is saved.
#[derive(Serialize, Deserialize)]
struct Saved {
    how: How,
    program: String,
}

pub struct LastUses {
    store: Arc<Store>,
    tasks: TaskTracker,
    /// What was noted since the server started.
    noted: Mutex<HashMap<String, LastUse>>,
    changes: watch::Sender<()>,
}

impl LastUses {
    pub fn new(store: Arc<Store>, tasks: TaskTracker) -> Self {
        Self {
            store,
            tasks,
            noted: Mutex::default(),
            changes: watch::Sender::new(()),
        }
    }

    pub fn changes(&self) -> watch::Receiver<()> {
        self.changes.subscribe()
    }

    /// Nobody waits for this, and no work fails because of it.
    pub fn note(self: &Arc<Self>, agent: &str, program: &str, how: How) {
        let new = LastUse {
            how,
            at: now_ms(),
            program: program.to_owned(),
        };
        let at = new.at;
        let json = json!(Saved {
            how,
            program: new.program.clone(),
        });
        {
            let mut noted = lock(&self.noted);
            let is_same =
                |old: &LastUse| old.how == how && old.program == program && at - old.at < SAME_MS;
            if noted.get(agent).is_some_and(is_same) {
                return;
            }
            noted.insert(agent.to_owned(), new);
        }
        let id = agent.to_owned();
        let saved = self.store.write(move |conn| {
            conn.prepare_cached("INSERT OR REPLACE INTO last_uses VALUES (?1, ?2, ?3)")?
                .execute(params![id, json.to_string(), at])?;
            Ok(())
        });
        let all = Arc::clone(self);
        self.tasks.spawn(async move {
            let saved = match saved {
                Ok(saved) => saved.await.unwrap_or(Ok(())),
                Err(error) => Err(error),
            };
            if let Err(error) = saved {
                log(format_args!("cannot save how an agent went: {error:#}"));
            }
            all.changes.send_replace(());
        });
    }
}

pub fn read_all(conn: &Connection) -> Result<HashMap<String, LastUse>> {
    let mut statement = conn.prepare("SELECT agent, how, at FROM last_uses")?;
    let rows = statement.query_and_then([], |row| {
        let how: String = row.get(1)?;
        // A newer version can have written something else here.
        let saved = serde_json::from_str(&how).ok();
        let at = row.get(2)?;
        let last = saved.map(|Saved { how, program }| LastUse { how, at, program });
        Ok((row.get(0)?, last))
    })?;
    let rows = rows.collect::<Result<Vec<(String, Option<LastUse>)>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(agent, last)| Some((agent, last?)))
        .collect())
}
