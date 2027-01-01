//! One sealed file for the day when every computer of the user is gone. `docs/backup.md` is the
//! contract.
//!
//! The 24 words never come here. This server has only what seals for them, and a permit that they
//! signed. `file` makes the file, `repository` puts it into Git, and this keeps the order.

mod file;
mod http;
mod repository;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use axum::http::StatusCode;
use ed25519_dalek::SigningKey;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use zeroize::Zeroizing;

pub use self::http::routes;
pub use self::repository::Address;
use crate::agents::lock;
use crate::http::Failure;
use crate::shared::change::{Signed, id_of, verify};
use crate::shared::saves::{Former, Missing, short_print};
use crate::shared::{read_key, write_key};
use crate::store::{Store, now_ms};
use crate::{App, log};

const KEY_FILE: &str = "backup.key";
/// Any member can remove this computer. That must not take the last good backup away.
const OTHER_GROUP: &str = "This computer is not in the group any more that it was in at the last \
                           backup, so a new one would not have the variables of those servers. The \
                           last one still has them. Use Save now when you want the new one in its \
                           place";
const PERMIT: &str = "ade-permit-1\n";
/// How often it looks whether a day is over, and how long it waits after an error.
const PAUSE: Duration = Duration::from_secs(60 * 60);

pub const SCHEMA: &str = "
-- The kit of this computer: what seals for it, the key that signed the permit, and the permit. url is
-- the Git repository. digest says what was saved there last, without any value, blob is the name that
-- Git gave it, and checked_at is when ADE last saw it there. others: how many variables of other servers
-- it has, and of_group is the group that they were in.
CREATE TABLE IF NOT EXISTS backup (
    one       INTEGER PRIMARY KEY CHECK (one = 1),
    recipient TEXT NOT NULL,
    signer    TEXT NOT NULL,
    permit    TEXT NOT NULL,
    signature TEXT NOT NULL,
    made_at   INTEGER NOT NULL,
    file_at   INTEGER,
    url       TEXT,
    saved_at  INTEGER,
    checked_at INTEGER,
    digest    TEXT,
    blob      TEXT,
    others    INTEGER,
    of_group  TEXT
);
";

pub struct Backup {
    store: Arc<Store>,
    data: PathBuf,
    /// Between two backups that come by themselves.
    every: Duration,
    /// Why the last one did not work.
    problem: Mutex<Option<String>>,
    /// One at a time: each change of the kit or the repository, and everything that Git does.
    turn: tokio::sync::Mutex<()>,
    /// Two requests at once must not make two keys.
    making: tokio::sync::Mutex<()>,
    /// Something was set, so there is no reason to wait.
    soon: Notify,
}

/// What the page sends. The words and both secret keys stay there.
#[derive(Deserialize)]
pub struct Kit {
    recipient: String,
    signer: String,
    permit: Signed,
}

#[derive(Clone)]
struct Saved {
    recipient: String,
    permit: Signed,
    made_at: i64,
    file_at: Option<i64>,
    url: Option<String>,
    saved_at: Option<i64>,
    checked_at: Option<i64>,
    digest: Option<String>,
    blob: Option<String>,
    others: Option<i64>,
    of_group: Option<String>,
}

impl Saved {
    /// Whether the last backup has variables of servers that this computer can't ask any more. Only
    /// the user can put another one in its place.
    fn waits(&self, group: &str) -> bool {
        self.others.is_some_and(|others| others > 0)
            && self.of_group.as_deref().is_some_and(|of| of != group)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    computer: String,
    kit: Option<ShownKit>,
    has: Has,
    /// Settings that have no room.
    left_out: usize,
    /// Somebody removed this computer from its group, and the others are not in new backups.
    removed: bool,
    missing: Vec<Missing>,
    /// Somebody removed them whom this computer doesn't believe, so they are still in new backups.
    former: Vec<Former>,
    file_at: Option<i64>,
    repository: Option<ShownRepository>,
}

#[derive(Serialize)]
struct ShownKit {
    at: i64,
    /// False when the key that the words said yes to is gone.
    works: bool,
}

#[derive(Serialize)]
struct Has {
    settings: usize,
    variables: usize,
    others: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ShownRepository {
    url: String,
    saved_at: Option<i64>,
    problem: Option<String>,
    /// It saves nothing by itself until the user says so.
    waits: bool,
}

fn bad(problem: impl Into<String>) -> Failure {
    Failure(StatusCode::BAD_REQUEST, problem.into())
}

fn no_kit() -> Failure {
    let message = "Make a recovery kit first".to_owned();
    Failure(StatusCode::CONFLICT, message)
}

fn saved(conn: &Connection) -> Result<Option<Saved>> {
    let row = conn.query_row("SELECT * FROM backup", [], |row| {
        Ok(Saved {
            recipient: row.get("recipient")?,
            permit: Signed {
                body: row.get("permit")?,
                signature: row.get("signature")?,
            },
            made_at: row.get("made_at")?,
            file_at: row.get("file_at")?,
            url: row.get("url")?,
            saved_at: row.get("saved_at")?,
            checked_at: row.get("checked_at")?,
            digest: row.get("digest")?,
            blob: row.get("blob")?,
            others: row.get("others")?,
            of_group: row.get("of_group")?,
        })
    });
    Ok(row.optional()?)
}

impl Backup {
    pub fn new(data: &Path, store: Arc<Store>, every: Duration) -> Self {
        Self {
            store,
            data: data.to_owned(),
            every,
            problem: Mutex::default(),
            turn: tokio::sync::Mutex::default(),
            making: tokio::sync::Mutex::default(),
            soon: Notify::new(),
        }
    }

    async fn saved(&self) -> Result<Option<Saved>> {
        self.store.read(saved).await
    }

    /// What other servers seal for, so that this computer can save it.
    pub async fn recipient(&self) -> Result<Option<String>> {
        Ok(self.saved().await?.map(|saved| saved.recipient))
    }

    async fn write(
        &self,
        work: impl FnOnce(&Connection) -> Result<()> + Send + 'static,
    ) -> Result<()> {
        let written = self.store.write(work)?;
        written.await.map_err(|error| anyhow!(error))?
    }

    /// Signs the backups of this computer. It is made when something needs it.
    async fn key(&self) -> Result<SigningKey> {
        let _making = self.making.lock().await;
        let file = self.data.join(KEY_FILE);
        let read = move || {
            if let Some(key) = read_key(&file)? {
                return Ok(key);
            }
            let mut bytes = Zeroizing::new([0; 32]);
            getrandom::fill(&mut *bytes).map_err(|error| anyhow!("no random numbers: {error}"))?;
            write_key(&file, &bytes)?;
            Ok(SigningKey::from_bytes(&bytes))
        };
        tokio::task::spawn_blocking(read).await?
    }

    async fn set_kit(&self, kit: Kit) -> Result<(), Failure> {
        #[derive(Deserialize)]
        struct Permit {
            computer: String,
        }
        let _turn = self.turn.lock().await;
        let me = id_of(&self.key().await?);
        let Kit {
            recipient,
            signer,
            permit,
        } = kit;
        let permits = verify(&signer, PERMIT, &permit).is_ok()
            && serde_json::from_str(&permit.body).is_ok_and(|permit: Permit| permit.computer == me);
        if !permits || !crate::variables::is_recipient(&recipient) {
            return Err(bad("These words did not say yes to this computer"));
        }
        self.write(move |conn| {
            // The repository stays, and whose variables the last backup there has. The next one is
            // for the new words.
            conn.execute(
                "INSERT INTO backup (one, recipient, signer, permit, signature, made_at)
                 VALUES (1, ?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (one) DO UPDATE SET
                     recipient = excluded.recipient, signer = excluded.signer,
                     permit = excluded.permit, signature = excluded.signature,
                     made_at = excluded.made_at, file_at = NULL, saved_at = NULL,
                     checked_at = NULL, digest = NULL, blob = NULL",
                params![recipient, signer, permit.body, permit.signature, now_ms()],
            )?;
            Ok(())
        })
        .await?;
        *lock(&self.problem) = None;
        self.soon.notify_one();
        Ok(())
    }

    async fn end(&self) -> Result<()> {
        let _turn = self.turn.lock().await;
        self.write(|conn| Ok(conn.execute_batch("DELETE FROM backup")?))
            .await?;
        *lock(&self.problem) = None;
        Ok(())
    }
}

/// Keeps going until the server stops.
pub async fn run(app: Arc<App>) {
    let backup = &app.backup;
    let pause = PAUSE.min(backup.every);
    loop {
        let work = async {
            match save_if_due(&app).await {
                Ok(true) => app.shared.changed(),
                Ok(false) => {}
                Err(problem) => {
                    log(format_args!("a backup was not saved: {problem}"));
                    *lock(&backup.problem) = Some(problem);
                    app.shared.changed();
                }
            }
        };
        tokio::select! {
            () = app.stop.cancelled() => return,
            () = work => {}
        }
        tokio::select! {
            () = app.stop.cancelled() => return,
            () = backup.soon.notified() => {}
            () = tokio::time::sleep(pause) => {}
        }
    }
}

/// Whether it saved one. The clock counts, because a computer that sleeps stops all other time.
async fn save_if_due(app: &App) -> Result<bool, String> {
    let backup = &app.backup;
    let _turn = backup.turn.lock().await;
    let saved = backup.saved().await.map_err(|error| format!("{error:#}"))?;
    let Some(saved) = saved.filter(|saved| saved.url.is_some()) else {
        return Ok(false);
    };
    let every = backup.every.as_millis() as i64;
    let now = now_ms();
    // Also when the clock was wrong, and the last one seems to come later.
    let is_due = |at: i64| now - at >= every || at > now;
    if !saved.checked_at.is_none_or(is_due) {
        return Ok(false);
    }
    save(app, saved, false).await
}

/// Puts a backup into the repository. Without `always`, only when something is new, or when somebody
/// took the last one away.
async fn save(app: &App, saved: Saved, always: bool) -> Result<bool, String> {
    let words = |error: anyhow::Error| format!("{error:#}");
    let Some(url) = saved.url.clone() else {
        return Ok(false);
    };
    let address = Address::read(&url)?;
    let made = file::make(app, &saved).await.map_err(words)??;
    if !always && saved.waits(&made.group) {
        return Err(OTHER_GROUP.to_owned());
    }
    let data = &app.backup.data;
    let is_same = !always && saved.digest.as_ref() == Some(&made.digest);
    if let Some(blob) = saved.blob.filter(|_| is_same)
        && repository::has(data, &address, &made.name, &blob).await?
    {
        let noted = app.backup.write(|conn| {
            conn.execute("UPDATE backup SET checked_at = ?1", [now_ms()])?;
            Ok(())
        });
        noted.await.map_err(words)?;
        // It can be there again after an error.
        return Ok(lock(&app.backup.problem).take().is_some());
    }
    let (others, group) = (made.others as i64, made.group);
    let blob = repository::put(data, &address, &made.name, &made.bytes).await?;
    let digest = made.digest;
    let noted = app.backup.write(move |conn| {
        conn.execute(
            "UPDATE backup SET saved_at = ?1, checked_at = ?1, digest = ?2, blob = ?3, others = ?4, \
             of_group = ?5",
            params![now_ms(), digest, blob, others, group],
        )?;
        Ok(())
    });
    noted.await.map_err(words)?;
    *lock(&app.backup.problem) = None;
    Ok(true)
}

/// The first backup shows whether the address works. When it doesn't, nothing changes.
async fn set_repository(app: &App, url: Option<String>) -> Result<(), Failure> {
    let backup = &app.backup;
    let _turn = backup.turn.lock().await;
    let saved = backup.saved().await?.ok_or_else(no_kit)?;
    let mut url = url;
    if let Some(url) = &mut url {
        *url = Address::read(url).map_err(bad)?.place();
        let saved = Saved {
            url: Some(url.clone()),
            ..saved
        };
        save(app, saved, true).await.map_err(bad)?;
    }
    let is_off = url.is_none();
    backup
        .write(move |conn| {
            conn.execute("UPDATE backup SET url = ?1", [url])?;
            if is_off {
                conn.execute(
                    "UPDATE backup SET saved_at = NULL, checked_at = NULL, digest = NULL, blob = NULL, \
                     others = NULL, of_group = NULL",
                    [],
                )?;
            }
            Ok(())
        })
        .await?;
    *lock(&backup.problem) = None;
    Ok(())
}

/// Saves now, because the user wants it.
async fn save_now(app: &App) -> Result<(), Failure> {
    let backup = &app.backup;
    let _turn = backup.turn.lock().await;
    let saved = backup.saved().await?.ok_or_else(no_kit)?;
    if saved.url.is_none() {
        return Err(bad("Choose a repository first"));
    }
    save(app, saved, true).await.map_err(|problem| {
        *lock(&backup.problem) = Some(problem.clone());
        bad(problem)
    })?;
    Ok(())
}

async fn make_file(app: &App) -> Result<Vec<u8>, Failure> {
    let backup = &app.backup;
    // The kit must not change in between.
    let _turn = backup.turn.lock().await;
    let saved = backup.saved().await?.ok_or_else(no_kit)?;
    let made = file::make(app, &saved).await?.map_err(bad)?;
    backup
        .write(|conn| {
            conn.execute("UPDATE backup SET file_at = ?1", [now_ms()])?;
            Ok(())
        })
        .await?;
    Ok(made.bytes)
}

async fn show(app: &App) -> Result<Shown> {
    let backup = &app.backup;
    let saved = backup.saved().await?;
    let key = backup.key().await?;
    // Without a kit, nothing is sealed for it.
    let print = saved.as_ref().map(|saved| short_print(&saved.recipient));
    let parts = app.shared.backup_parts(&print.unwrap_or_default()).await?;
    let (variables, closed) = app.agents.variables.for_backup().await?;
    let mut missing = if saved.is_some() {
        parts.missing
    } else {
        Vec::new()
    };
    if closed > 0 {
        missing.push(Missing {
            machine: parts.me,
            count: closed,
        });
    }
    let repository = saved.as_ref().and_then(|saved| {
        let waits = saved.waits(&parts.group);
        let problem = lock(&backup.problem).clone();
        Some(ShownRepository {
            url: saved.url.clone()?,
            saved_at: saved.saved_at,
            problem: if waits {
                Some(OTHER_GROUP.to_owned())
            } else {
                problem
            },
            waits,
        })
    });
    Ok(Shown {
        computer: id_of(&key),
        kit: saved.as_ref().map(|saved| ShownKit {
            at: saved.made_at,
            works: file::is_permitted(saved, &key),
        }),
        has: Has {
            settings: parts.settings.len(),
            variables: variables.len(),
            others: parts.boxes.len(),
        },
        left_out: parts.left_out,
        removed: parts.removed,
        missing,
        former: parts.former,
        file_at: saved.and_then(|saved| saved.file_at),
        repository,
    })
}
