//! Variables and secrets, for one project or for all. `docs/variables.md` is the contract.
//!
//! Each value is sealed for the key of this machine, which is in a file next to the database. This
//! helps against a copy of the database, and not against a program of the same user.
//!
//! The sealed text also says what the value is for. So an entry whose value was swapped for the one
//! of another entry cannot be opened.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{DirBuilder, File, OpenOptions, Permissions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use age::pq::{Identity, Recipient};
use age::secrecy::ExposeSecret;
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use zeroize::Zeroizing;

use crate::environment::check_name;
use crate::exposed::Known;
use crate::model::Environment;
use crate::secret::{MAX_VALUE, Secret};
use crate::shared::boxes::{News, OwnBox, Sealed, Told};
use crate::shared::saves::{Said, Save, Sealing, short_print};
use crate::store::{Store, now_ms};
use crate::{log, project};

const STAYS_SECRET: &str = "A secret cannot become plain, because plain values are shown";
const KEY_FILE: &str = "variables.key";
const MAX_KEY_FILE: u64 = 64 * 1024;
/// How many variables one request can add, and how many there can be.
pub const MAX_ADDED: usize = 200;
const MAX_VARIABLES: usize = 1_000;
/// The longest path of a project, in bytes.
const MAX_PROJECT: usize = 4_096;
/// So that an agent cannot fill the list.
const MAX_UNSEEN: usize = 100;
/// All of them together. Long ones make each look at a command slow.
const MAX_UNSEEN_BYTES: usize = 512 * 1024;
/// How many uses are kept, and how many the app gets.
const MAX_USES: i64 = 500;
const MAX_SHOWN_USES: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Plain,
    Secret,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project {
    pub key: String,
    pub name: String,
}

impl Project {
    pub fn new(key: String) -> Self {
        let name = project::name(&key);
        Self { key, name }
    }
}

/// A variable as the app sees it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Variable {
    id: String,
    name: String,
    kind: Kind,
    project: Option<Project>,
    environment: Option<Environment>,
    /// Only of a plain one.
    value: Option<String>,
    created_at: i64,
    updated_at: i64,
    /// Since when there is this value, on any computer. 0: nobody knows.
    value_at: i64,
    used_at: Option<i64>,
    /// It came from a terminal, where an agent can add one, too, and the user has not said since
    /// that it is right.
    unseen: bool,
}

/// A command that used secrets.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Use {
    pub at: i64,
    pub session_id: String,
    pub agent: String,
    pub command: String,
    pub names: Vec<String>,
    pub exit_code: Option<i32>,
}

/// The answer to `GET /variables`, without the projects.
pub struct List {
    pub variables: Vec<Variable>,
    /// The ids of those that cannot be opened.
    pub broken: Vec<String>,
    pub uses: Vec<Use>,
}

/// A variable to save. No `Debug`, because it has a value.
#[derive(Deserialize)]
pub struct New {
    pub name: String,
    pub kind: Kind,
    pub value: Secret,
    pub project: Option<String>,
    pub environment: Option<Environment>,
}

/// Who saves variables.
enum Source {
    App {
        /// Those that exist already get the new value.
        replace: bool,
    },
    Terminal,
}

/// Why nothing was changed. The texts are for the user to read.
#[derive(Debug)]
pub enum Refusal {
    Unknown,
    Bad(String),
    /// These exist already.
    Exists(Vec<String>),
}

/// Whether it is for one project, and whether it is for one environment. The project counts more.
pub type Rank = (bool, bool);

/// A variable that wins over all others of its name in one project and environment.
pub struct Usable {
    pub kind: Kind,
    /// A higher one wins.
    pub rank: Rank,
    /// Nothing when it cannot be opened.
    pub value: Option<Arc<Secret>>,
    /// Another one after each change.
    pub stamp: Stamp,
    /// From a terminal, and the user has not looked at it.
    pub unseen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stamp {
    Saved {
        id: String,
        rev: i64,
    },
    /// Only in the memory of a session.
    Session(u64),
}

/// A variable as it is in the database.
#[derive(Clone)]
struct Entry {
    id: String,
    name: String,
    kind: Kind,
    project: Option<String>,
    environment: Option<Environment>,
    sealed: Vec<u8>,
    rev: i64,
    created_at: i64,
    updated_at: i64,
    value_at: i64,
    used_at: Option<i64>,
    unseen: bool,
}

/// What the sealed text says about its value.
#[derive(PartialEq, Serialize, Deserialize)]
struct Label {
    id: String,
    name: String,
    kind: Kind,
    project: Option<String>,
    environment: Option<Environment>,
}

pub struct Variables {
    store: Arc<Store>,
    /// The folder of the key.
    keys: PathBuf,
    /// One change at a time, because sealing happens away from the database.
    changing: tokio::sync::Mutex<()>,
    changes: watch::Sender<u64>,
    values: watch::Sender<u64>,
}

impl Variables {
    pub fn new(data: &Path, store: Arc<Store>) -> Self {
        Self {
            store,
            keys: data.join("keys"),
            changing: tokio::sync::Mutex::default(),
            changes: watch::Sender::new(0),
            values: watch::Sender::new(0),
        }
    }

    /// Changes after every change and every use.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Changes after every change, and not after a use.
    pub fn values(&self) -> watch::Receiver<u64> {
        self.values.subscribe()
    }

    fn changed(&self) {
        self.values.send_modify(|count| *count += 1);
        self.was_used();
    }

    fn was_used(&self) {
        self.changes.send_modify(|count| *count += 1);
    }

    /// Everything that the app shows. Values only of plain ones.
    pub async fn list(&self) -> Result<List> {
        let keys = self.keys.clone();
        let read = self.store.read(move |conn| {
            let entries = entries(conn)?;
            let key = if entries.is_empty() {
                None
            } else {
                read_key(&keys)
            };
            let mut broken = Vec::new();
            let variables = entries.into_iter().map(|entry| {
                let value = key.as_ref().and_then(|key| entry.open(key));
                if value.is_none() {
                    broken.push(entry.id.clone());
                }
                let shown = value.filter(|_| entry.kind == Kind::Plain);
                Variable {
                    value: shown.map(|value| value.reveal().to_owned()),
                    id: entry.id,
                    name: entry.name,
                    kind: entry.kind,
                    project: entry.project.map(Project::new),
                    environment: entry.environment,
                    created_at: entry.created_at,
                    updated_at: entry.updated_at,
                    value_at: entry.value_at,
                    used_at: entry.used_at,
                    unseen: entry.unseen,
                }
            });
            Ok(List {
                variables: variables.collect(),
                broken,
                uses: uses(conn)?,
            })
        });
        read.await
    }

    /// For each name, the most specific variable of this project and environment.
    pub async fn usable(
        &self,
        project: Option<String>,
        environment: Environment,
    ) -> Result<BTreeMap<String, Usable>> {
        let keys = self.keys.clone();
        let read = self.store.read(move |conn| {
            let mut winners: BTreeMap<String, Entry> = BTreeMap::new();
            for entry in entries(conn)? {
                let fits = (entry.project.is_none() || entry.project == project)
                    && entry.environment.is_none_or(|wanted| wanted == environment);
                let wins = |other: &Entry| entry.rank() > other.rank();
                if fits && winners.get(&entry.name).is_none_or(wins) {
                    winners.insert(entry.name.clone(), entry);
                }
            }
            let key = if winners.is_empty() {
                None
            } else {
                read_key(&keys)
            };
            let usable = winners.into_iter().map(|(name, entry)| {
                let value = key.as_ref().and_then(|key| entry.open(key));
                let usable = Usable {
                    kind: entry.kind,
                    rank: entry.rank(),
                    unseen: entry.unseen,
                    value: value.map(Arc::new),
                    stamp: Stamp::Saved {
                        id: entry.id,
                        rev: entry.rev,
                    },
                };
                (name, usable)
            });
            Ok(usable.collect())
        });
        read.await
    }

    /// Every secret that can be opened, of all projects.
    pub async fn secrets(&self) -> Result<Vec<Known>> {
        let keys = self.keys.clone();
        let read = self.store.read(move |conn| {
            let mut secrets = entries(conn)?;
            secrets.retain(|entry| entry.kind == Kind::Secret);
            if secrets.is_empty() {
                return Ok(Vec::new());
            }
            let Some(key) = read_key(&keys) else {
                return Ok(Vec::new());
            };
            let known = secrets.into_iter().filter_map(|entry| {
                Some(Known {
                    value: Arc::new(entry.open(&key)?),
                    name: entry.name,
                    stamp: Stamp::Saved {
                        id: entry.id,
                        rev: entry.rev,
                    },
                    unseen: entry.unseen,
                })
            });
            Ok(known.collect())
        });
        read.await
    }

    /// Whether there is a secret that can't be opened now, so that nobody can look for its value.
    pub async fn has_closed(&self) -> Result<bool> {
        let keys = self.keys.clone();
        let read = self.store.read(move |conn| {
            let mut secrets = entries(conn)?;
            secrets.retain(|entry| entry.kind == Kind::Secret);
            if secrets.is_empty() {
                return Ok(false);
            }
            let Some(key) = read_key(&keys) else {
                return Ok(true);
            };
            Ok(secrets.iter().any(|entry| entry.open(&key).is_none()))
        });
        read.await
    }

    /// Saves all of them, or none. `projects` are the keys that the app can choose from.
    pub async fn save(
        &self,
        new: Vec<New>,
        replace: bool,
        projects: &HashSet<String>,
    ) -> Result<Result<(), Refusal>> {
        self.save_from(Source::App { replace }, new, projects).await
    }

    async fn save_from(
        &self,
        from: Source,
        new: Vec<New>,
        projects: &HashSet<String>,
    ) -> Result<Result<(), Refusal>> {
        let bad = |text: &str| Ok(Err(Refusal::Bad(text.to_owned())));
        if !(1..=MAX_ADDED).contains(&new.len()) {
            return bad("Save 1 to 200 variables at a time");
        }
        let _turn = self.changing.lock().await;
        let known = self.store.read(entries).await?;
        let mut places = HashSet::new();
        for new in &new {
            if let Err(problem) = check_name(&new.name) {
                return bad(&problem);
            }
            if let Err(problem) = new.value.check() {
                return bad(&format!("{}: {problem}", new.name));
            }
            let is_known = |key: &String| {
                projects.contains(key) || known.iter().any(|e| e.project.as_ref() == Some(key))
            };
            if new.project.as_ref().is_some_and(|key| !is_known(key)) {
                return bad("This project is not known. Start a session in it first");
            }
            if !places.insert((&new.name, &new.project, new.environment)) {
                return bad(&format!("{} is there twice", new.name));
            }
        }
        let unseen = matches!(from, Source::Terminal);
        if unseen {
            // Also a less specific one stays what it is.
            let fits = |new: &&New| known.iter().any(|entry| entry.reaches(new));
            if let Some(new) = new.iter().find(fits) {
                return Ok(Err(Refusal::Exists(vec![new.name.clone()])));
            }
            let unseen = || known.iter().filter(|entry| entry.unseen);
            let bytes: usize = unseen().map(|entry| entry.sealed.len()).sum();
            let more: usize = new.iter().map(|new| new.value.reveal().len()).sum();
            if unseen().count() >= MAX_UNSEEN || bytes + more > MAX_UNSEEN_BYTES {
                return bad(
                    "Many secrets came from terminals. Look at them in Settings, Environment in \
                     ADE first",
                );
            }
        } else if let Some(new) =
            (new.iter()).find(|new| known.iter().any(|entry| entry.hides(new)))
        {
            return bad(&format!(
                "A {} that was added in a terminal would win over this one. Look at it in \
                 Settings, Environment first",
                new.name
            ));
        }
        let same = |new: &New| known.iter().find(|entry| entry.is_at(new)).cloned();
        let exists: Vec<_> = new.iter().filter(|new| same(new).is_some()).collect();
        if !exists.is_empty() && !matches!(from, Source::App { replace: true }) {
            let names = exists.iter().map(|new| new.name.clone()).collect();
            return Ok(Err(Refusal::Exists(names)));
        }
        let shows = |new: &&New| {
            new.kind == Kind::Plain && same(new).is_some_and(|old| old.kind == Kind::Secret)
        };
        if let Some(new) = new.iter().find(shows) {
            return bad(&format!("{}: {STAYS_SECRET}", new.name));
        }
        if known.len() + new.len() - exists.len() > MAX_VARIABLES {
            return bad("There is room for 1,000 variables. Delete some first");
        }
        let now = now_ms();
        let entries = new.into_iter().map(|new| {
            let old = same(&new);
            let entry = Entry {
                id: old
                    .as_ref()
                    .map_or_else(crate::random_id, |old| old.id.clone()),
                name: new.name,
                kind: new.kind,
                project: new.project,
                environment: new.environment,
                sealed: Vec::new(),
                rev: old.as_ref().map_or(0, |old| old.rev + 1),
                created_at: old.as_ref().map_or(now, |old| old.created_at),
                updated_at: now,
                value_at: now,
                used_at: old.and_then(|old| old.used_at),
                unseen,
            };
            (entry, new.value)
        });
        self.seal_and_write(entries.collect()).await?;
        Ok(Ok(()))
    }

    /// Saves the keys that the app found in a message. One that is there with the same value counts
    /// as saved. `project` is where the message goes, also when they are for all projects.
    pub async fn save_found(
        &self,
        found: Vec<(String, Secret)>,
        project: Option<String>,
        all_projects: bool,
        environment: Option<Environment>,
    ) -> Result<Result<(), Refusal>> {
        let mut new = Vec::new();
        let mut exists = Vec::new();
        let usable = self.usable_in(&project, environment).await?;
        let project = project.filter(|_| !all_projects);
        let rank = (project.is_some(), environment.is_some());
        for (name, value) in found {
            let others = usable.iter().filter_map(|usable| usable.get(&name));
            let others: Vec<_> = others.filter(|other| other.rank >= rank).collect();
            let is_same = |other: &&Usable| {
                let same = |known: &Arc<Secret>| known.is_same(&value);
                other.kind == Kind::Secret && other.value.as_ref().is_some_and(same)
            };
            if others
                .iter()
                .any(|other| other.rank > rank && !is_same(other))
            {
                return Ok(Err(Refusal::Bad(format!(
                    "There is another {name} that wins over this one, for this project or this \
                     environment. Choose another name"
                ))));
            }
            if others.is_empty() {
                new.push(New {
                    name,
                    kind: Kind::Secret,
                    value,
                    project: project.clone(),
                    environment,
                });
            } else if !others.iter().all(is_same) {
                exists.push(name);
            }
        }
        if !exists.is_empty() {
            return Ok(Err(Refusal::Exists(exists)));
        }
        if new.is_empty() {
            return Ok(Ok(()));
        }
        self.save(new, false, &project.into_iter().collect()).await
    }

    /// Adds a secret from a terminal. It never takes the place of another one, also not of a less
    /// specific one, because an agent can ask for this, too.
    pub async fn add_unseen(&self, new: New) -> Result<Result<(), Refusal>> {
        let projects = new.project.iter().cloned().collect();
        self.save_from(Source::Terminal, vec![new], &projects).await
    }

    /// The user says that one from a terminal is right. False when there is no such variable.
    pub async fn accept(&self, id: String) -> Result<bool> {
        let _turn = self.changing.lock().await;
        let accepted = self.store.write(move |conn| {
            let count = conn.execute("UPDATE variables SET unseen = 0 WHERE id = ?1", [id])?;
            Ok(count > 0)
        })?;
        let accepted = accepted.await.map_err(|error| anyhow!(error))??;
        if accepted {
            // Other servers get a locked copy of it now.
            self.changed();
        }
        Ok(accepted)
    }

    /// What wins now, in each environment that a variable would count for.
    async fn usable_in(
        &self,
        project: &Option<String>,
        environment: Option<Environment>,
    ) -> Result<Vec<BTreeMap<String, Usable>>> {
        let both = [Environment::Development, Environment::Staging];
        let mut usable = Vec::new();
        for one in both {
            if environment.is_none_or(|wanted| wanted == one) {
                usable.push(self.usable(project.clone(), one).await?);
            }
        }
        Ok(usable)
    }

    /// Changes the value, the kind, or both.
    pub async fn change(
        &self,
        id: String,
        value: Option<Secret>,
        kind: Option<Kind>,
    ) -> Result<Result<(), Refusal>> {
        let bad = |text: &str| Ok(Err(Refusal::Bad(text.to_owned())));
        let _turn = self.changing.lock().await;
        let known = self.store.read(entries).await?;
        let Some(mut entry) = known.into_iter().find(|entry| entry.id == id) else {
            return Ok(Err(Refusal::Unknown));
        };
        if value.is_none() && kind.is_none() {
            return bad("Give a new value or a kind");
        }
        if entry.kind == Kind::Secret && kind == Some(Kind::Plain) {
            return bad(STAYS_SECRET);
        }
        let value = match value {
            Some(value) => {
                entry.value_at = now_ms();
                value
            }
            None => {
                let (keys, entry) = (self.keys.clone(), entry.clone());
                let open = move || Ok(read_key(&keys).and_then(|key| entry.open(&key)));
                match blocking(open).await? {
                    Some(value) => value,
                    None => return bad("This variable cannot be opened. Give it a new value"),
                }
            }
        };
        if let Err(problem) = value.check() {
            return bad(problem);
        }
        entry.kind = kind.unwrap_or(entry.kind);
        entry.rev += 1;
        entry.unseen = false;
        entry.updated_at = now_ms();
        self.seal_and_write(vec![(entry, value)]).await?;
        Ok(Ok(()))
    }

    async fn seal_and_write(&self, entries: Vec<(Entry, Secret)>) -> Result<()> {
        let keys = self.keys.clone();
        let sealing = blocking(move || {
            let key = key_for_sealing(&keys)?;
            let sealed = entries.into_iter().map(|(mut entry, value)| {
                entry.sealed = entry.seal(&key.to_public(), &value)?;
                Ok(entry)
            });
            sealed.collect::<Result<Vec<_>>>()
        });
        let entries = sealing.await?;
        let written = self.store.write(move |conn| {
            let tx = conn.unchecked_transaction()?;
            for entry in &entries {
                entry.write(&tx)?;
            }
            Ok(tx.commit()?)
        })?;
        written.await.map_err(|error| anyhow!(error))??;
        self.changed();
        Ok(())
    }

    /// False when there is no such variable.
    pub async fn remove(&self, id: String) -> Result<bool> {
        let _turn = self.changing.lock().await;
        let removed = self.store.write(move |conn| {
            let count = conn.execute("DELETE FROM variables WHERE id = ?1", [id])?;
            Ok(count > 0)
        })?;
        let removed = removed.await.map_err(|error| anyhow!(error))??;
        if removed {
            self.changed();
        }
        Ok(removed)
    }

    /// Notes that a command starts to use secrets, and gives the number of this use.
    pub async fn used(&self, new: Use, ids: Vec<String>) -> Result<i64> {
        let written = self.store.write(move |conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO uses (at, session, agent, command, names) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    new.at,
                    new.session_id,
                    new.agent,
                    new.command,
                    serde_json::to_string(&new.names)?
                ],
            )?;
            let num = tx.last_insert_rowid();
            tx.execute("DELETE FROM uses WHERE num <= ?1", [num - MAX_USES])?;
            for id in ids {
                tx.execute(
                    "UPDATE variables SET used_at = ?2 WHERE id = ?1",
                    params![id, new.at],
                )?;
            }
            tx.commit()?;
            Ok(num)
        })?;
        let num = written.await.map_err(|error| anyhow!(error))??;
        self.was_used();
        Ok(num)
    }

    pub async fn use_ended(&self, num: i64, exit_code: Option<i32>) -> Result<()> {
        let written = self.store.write(move |conn| {
            conn.execute(
                "UPDATE uses SET exit_code = ?2 WHERE num = ?1",
                params![num, exit_code],
            )?;
            Ok(())
        })?;
        written.await.map_err(|error| anyhow!(error))??;
        self.was_used();
        Ok(())
    }
}

/// Runs work that takes a while away from the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work).await?
}

impl Entry {
    fn rank(&self) -> Rank {
        (self.project.is_some(), self.environment.is_some())
    }

    fn is_at(&self, new: &New) -> bool {
        self.name == new.name && self.project == new.project && self.environment == new.environment
    }

    /// Whether both count in some environment.
    fn meets(&self, new: &New) -> bool {
        let same = |one| new.environment.is_none_or(|other| one == other);
        self.name == new.name && self.environment.is_none_or(same)
    }

    /// Whether the project of the new one has this one already.
    fn reaches(&self, new: &New) -> bool {
        self.meets(new) && (self.project.is_none() || self.project == new.project)
    }

    /// Whether this one came from a terminal, and would win over the new one somewhere.
    fn hides(&self, new: &New) -> bool {
        let rank = (new.project.is_some(), new.environment.is_some());
        let place = new.project.is_none() || self.project == new.project;
        self.unseen && self.meets(new) && place && self.rank() > rank
    }

    fn label(&self) -> Label {
        Label {
            id: self.id.clone(),
            name: self.name.clone(),
            kind: self.kind,
            project: self.project.clone(),
            environment: self.environment,
        }
    }

    /// The label on one line, and then the value.
    fn seal(&self, key: &Recipient, value: &Secret) -> Result<Vec<u8>> {
        self.seal_for(std::slice::from_ref(key), value)
    }

    /// Any of these keys opens it.
    fn seal_for(&self, keys: &[Recipient], value: &Secret) -> Result<Vec<u8>> {
        let label = serde_json::to_vec(&self.label())?;
        let room = label.len() + 1 + value.reveal().len();
        let mut text = Zeroizing::new(Vec::with_capacity(room));
        text.extend_from_slice(&label);
        text.push(b'\n');
        text.extend_from_slice(value.reveal().as_bytes());
        seal_text(keys, &text)
    }

    /// Nothing when this is not the right key, or when the value belongs to something else.
    fn open(&self, key: &Identity) -> Option<Secret> {
        let text = unseal(&self.sealed, key)?;
        let (label, value) = split(&text)?;
        (label == self.label()).then_some(value)
    }

    fn write(&self, conn: &Connection) -> Result<()> {
        conn.execute(
            "INSERT OR REPLACE INTO variables
                 (id, name, kind, project, environment, sealed, rev, created_at, updated_at, unseen,
                  value_at, used_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11,
                 (SELECT used_at FROM variables WHERE id = ?1))",
            params![
                self.id,
                self.name,
                word(&self.kind)?,
                self.project,
                self.environment.as_ref().map(word).transpose()?,
                self.sealed,
                self.rev,
                self.created_at,
                self.updated_at,
                self.unseen,
                self.value_at
            ],
        )?;
        Ok(())
    }

    fn read(row: &Row<'_>) -> Result<Self> {
        let kind: String = row.get("kind")?;
        let environment: Option<String> = row.get("environment")?;
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
            kind: serde_json::from_value(kind.into())?,
            project: row.get("project")?,
            environment: environment
                .map(|word| serde_json::from_value(word.into()))
                .transpose()?,
            sealed: row.get("sealed")?,
            rev: row.get("rev")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            value_at: row.get("value_at")?,
            used_at: row.get("used_at")?,
            unseen: row.get("unseen")?,
        })
    }
}

/// Seals a text. Any of these keys opens it.
pub fn seal_text(keys: &[Recipient], text: &[u8]) -> Result<Vec<u8>> {
    let keys = keys.iter().map(|key| key as &dyn age::Recipient);
    let sealing = age::Encryptor::with_recipients(keys);
    let sealing = sealing.map_err(|_| anyhow!("cannot seal a value"))?;
    let mut sealed = Vec::with_capacity(text.len() + 8 * 1024);
    let mut writer = sealing.wrap_output(&mut sealed)?;
    writer.write_all(text)?;
    writer.finish()?;
    Ok(sealed)
}

/// The label and the value, as one text.
pub fn unseal(sealed: &[u8], key: &Identity) -> Option<Zeroizing<Vec<u8>>> {
    let opened = age::Decryptor::new_buffered(sealed).ok()?;
    let key: &dyn age::Identity = key;
    let reader = opened.decrypt(std::iter::once(key)).ok()?;
    // Large enough from the start, because growing would leave a copy behind.
    let mut text = Zeroizing::new(Vec::with_capacity(sealed.len() + 1));
    reader
        .take(sealed.len() as u64)
        .read_to_end(&mut text)
        .ok()?;
    Some(text)
}

fn split(text: &[u8]) -> Option<(Label, Secret)> {
    let end = text.iter().position(|&byte| byte == b'\n')?;
    let label = serde_json::from_slice(&text[..end]).ok()?;
    let value = &text[end + 1..];
    if value.len() > MAX_VALUE {
        return None;
    }
    let value = Secret::new(std::str::from_utf8(value).ok()?.to_owned());
    Some((label, value))
}

/// Whether others can seal for this.
pub fn is_recipient(text: &str) -> bool {
    text.parse::<Recipient>().is_ok()
}

/// The word that stands for this in JSON and in the database.
fn word(value: &impl Serialize) -> Result<String> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(word) => Ok(word),
        _ => bail!("this has no word"),
    }
}

fn entries(conn: &Connection) -> Result<Vec<Entry>> {
    let mut statement = conn.prepare_cached(
        "SELECT * FROM variables
          ORDER BY name, coalesce(project, ''), coalesce(environment, '')",
    )?;
    let mut rows = statement.query([])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        entries.push(Entry::read(row)?);
    }
    Ok(entries)
}

/// The last uses, newest first.
fn uses(conn: &Connection) -> Result<Vec<Use>> {
    let mut statement = conn.prepare_cached("SELECT * FROM uses ORDER BY num DESC LIMIT ?1")?;
    let uses = statement.query_map([MAX_SHOWN_USES], |row| {
        let names: String = row.get("names")?;
        Ok(Use {
            at: row.get("at")?,
            session_id: row.get("session")?,
            agent: row.get("agent")?,
            command: row.get("command")?,
            names: serde_json::from_str(&names).unwrap_or_default(),
            exit_code: row.get("exit_code")?,
        })
    })?;
    Ok(uses.collect::<rusqlite::Result<_>>()?)
}

// ---- The copies for other servers ----

/// What was last taken from the shared settings about a variable, or said in them.
struct Taken {
    /// The group, and this machine in it.
    place: String,
    told: Told,
    rev: i64,
    gone: bool,
}

/// What others don't know yet: the variable, its box or nothing when it is gone, and its `rev`.
pub struct Unsaid {
    pub boxes: Vec<(String, Option<OwnBox>)>,
    revs: Vec<i64>,
}

impl Unsaid {
    /// Leaves out what nobody has to know now.
    pub fn keep(&mut self, is_wanted: impl Fn(&str) -> bool) {
        let all = self.boxes.drain(..).zip(self.revs.drain(..));
        let kept: Vec<_> = all.filter(|((id, _), _)| is_wanted(id)).collect();
        (self.boxes, self.revs) = kept.into_iter().unzip();
    }
}

fn taken(conn: &Connection) -> Result<BTreeMap<String, Taken>> {
    let mut statement = conn.prepare_cached("SELECT * FROM variable_boxes")?;
    let taken = statement.query_map([], |row| {
        let told = Told {
            machine: row.get("machine")?,
            number: row.get::<_, i64>("number")?.cast_unsigned(),
            print: row.get("print")?,
            at: row.get("at")?,
        };
        let taken = Taken {
            place: row.get("grp")?,
            told,
            rev: row.get("rev")?,
            gone: row.get("gone")?,
        };
        Ok((row.get("id")?, taken))
    })?;
    Ok(taken.collect::<rusqlite::Result<_>>()?)
}

impl Taken {
    fn write(&self, conn: &Connection, id: &str) -> Result<()> {
        conn.execute(
            "INSERT OR REPLACE INTO variable_boxes (id, grp, machine, number, print, at, rev, gone)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                self.place,
                self.told.machine,
                self.told.number.cast_signed(),
                self.told.print,
                self.told.at,
                self.rev,
                self.gone
            ],
        )?;
        Ok(())
    }
}

/// Why a box was left out. For the log of the server, so without its name.
enum Left {
    Closed,
    Wrong(&'static str),
    /// What is here is newer, and the others get that.
    Older,
}

impl Variables {
    /// What others seal for. Makes the key when there is none.
    pub async fn recipient(&self) -> Result<String> {
        let _turn = self.changing.lock().await;
        let keys = self.keys.clone();
        blocking(move || Ok(key_for_sealing(&keys)?.to_public().to_string())).await
    }

    /// The changes that were taken last, in any group. One of another group is never found again.
    pub async fn taken(&self) -> Result<BTreeMap<String, Told>> {
        let taken = self.store.read(taken).await?;
        Ok(taken.into_iter().map(|(id, one)| (id, one.told)).collect())
    }

    /// Takes what an app sealed for this server, or what it took away. Each one is taken or left out
    /// by itself, and never looked at again.
    pub async fn take(&self, place: String, news: Vec<News>) -> Result<()> {
        let _turn = self.changing.lock().await;
        let keys = self.keys.clone();
        let opening = blocking(move || {
            let key = read_key(&keys);
            let opened = news.into_iter().map(|one| {
                let sealed = match one.sealed {
                    None => None,
                    Some(Err(())) => Some(Err(())),
                    Some(Ok(Sealed { text, label })) => {
                        let open = |sealed: &[u8]| split(&unseal(sealed, key.as_ref()?)?);
                        // Who made the box could have put another variable into it.
                        let is_right = |found: &Label| {
                            let wanted = label.as_deref().map(open);
                            wanted.is_none_or(|wanted| wanted.is_some_and(|(one, _)| one == *found))
                        };
                        let parts = open(&text).filter(|(label, _)| is_right(label));
                        Some(parts.map(|(label, value)| (text, label, value)).ok_or(()))
                    }
                };
                (one.id, one.told, one.value_at, sealed)
            });
            Ok(opened.collect::<Vec<_>>())
        });
        let news = opening.await?;
        let written = self.store.write(move |conn| {
            let tx = conn.unchecked_transaction()?;
            let (mut left, mut is_new) = (Vec::new(), false);
            let (mut all, mut before) = (entries(&tx)?, taken(&tx)?);
            for (id, told, value_at, opened) in news {
                let old = before.remove(&id);
                let own = all.iter().find(|entry| entry.id == id);
                // A variable that comes back must not look like the one that was there before.
                let rev = own.map(|own| own.rev).max(old.as_ref().map(|old| old.rev));
                // One that the user hasn't accepted never wins over what an app said.
                let is_changed = own.filter(|own| !own.unseen).is_some_and(|own| {
                    let is_said = old
                        .as_ref()
                        .is_some_and(|old| old.place == place && old.rev == own.rev);
                    !is_said && own.updated_at > told.at
                });
                let mut new = Taken {
                    place: place.clone(),
                    told,
                    rev: rev.unwrap_or(0),
                    gone: own.is_none(),
                };
                let problem = match opened {
                    _ if is_changed => Some(Left::Older),
                    None => {
                        is_new |= own.is_some();
                        delete(&tx, &mut all, &id)?;
                        new.gone = true;
                        None
                    }
                    Some(Err(())) => Some(Left::Closed),
                    Some(Ok((sealed, _, _))) if own.is_some_and(|own| own.sealed == sealed) => None,
                    Some(Ok((sealed, label, value))) => {
                        let wrong = put(
                            &tx,
                            &mut all,
                            &id,
                            &mut new,
                            (sealed, value_at),
                            label,
                            &value,
                        )?;
                        is_new |= wrong.is_none();
                        wrong.map(Left::Wrong)
                    }
                };
                match problem {
                    Some(Left::Older) => continue,
                    Some(Left::Closed) => {
                        left.push("this server cannot open it, or it is another one")
                    }
                    Some(Left::Wrong(why)) => left.push(why),
                    None => {}
                }
                new.write(&tx, &id)?;
            }
            tx.commit()?;
            Ok((left, is_new))
        })?;
        let (left, is_new) = written.await.map_err(|error| anyhow!(error))??;
        for why in left {
            log(format_args!(
                "a variable from another computer was left out: {why}"
            ));
        }
        // Each change makes the server look again, so nothing may look like one that isn't.
        if is_new {
            self.changed();
        }
        Ok(())
    }

    /// What is here, and not in the shared settings of this group. `lost`: also what others took
    /// away, because they can't know otherwise that it is gone.
    pub async fn unsaid(&self, place: String, lost: bool) -> Result<Unsaid> {
        let read = self.store.read(move |conn| {
            let (entries, taken) = (entries(conn)?, taken(conn)?);
            let in_group = |id: &String| taken.get(id).filter(|taken| taken.place == place);
            let mut unsaid = Unsaid {
                boxes: Vec::new(),
                revs: Vec::new(),
            };
            let gone = taken.iter().filter(|(id, one)| {
                let is_known = one.gone && !(lost && !place.ends_with(&one.told.machine));
                one.place == place && !is_known && !entries.iter().any(|entry| entry.id == **id)
            });
            for (id, one) in gone {
                unsaid.boxes.push((id.clone(), None));
                unsaid.revs.push(one.rev);
            }
            for entry in &entries {
                // An agent can add those, and could fill the shared settings with them.
                if entry.unseen || in_group(&entry.id).is_some_and(|one| one.rev == entry.rev) {
                    continue;
                }
                unsaid.boxes.push((
                    entry.id.clone(),
                    Some(OwnBox {
                        sealed: entry.sealed.clone(),
                        value_at: entry.value_at,
                    }),
                ));
                unsaid.revs.push(entry.rev);
            }
            Ok(unsaid)
        });
        read.await
    }

    /// Notes that the others know these now.
    pub async fn said(&self, place: String, said: Unsaid, told: Vec<Told>) -> Result<()> {
        let written = self.store.write(move |conn| {
            let tx = conn.unchecked_transaction()?;
            let all = said.boxes.into_iter().zip(said.revs).zip(told);
            for (((id, sealed), rev), told) in all {
                let taken = Taken {
                    place: place.clone(),
                    told,
                    rev,
                    gone: sealed.is_none(),
                };
                taken.write(&tx, &id)?;
            }
            Ok(tx.commit()?)
        })?;
        written.await.map_err(|error| anyhow!(error))?
    }

    /// The same variable, sealed for other servers. `to` has the project there, and the key.
    pub async fn seal_for(
        &self,
        id: String,
        to: Vec<(Option<String>, String)>,
    ) -> Result<Result<Vec<Vec<u8>>, Refusal>> {
        let known = self.store.read(entries).await?;
        let Some(entry) = known.into_iter().find(|entry| entry.id == id) else {
            return Ok(Err(Refusal::Unknown));
        };
        if entry.unseen {
            let text = "This one came from a terminal. Say first that it is right".to_owned();
            return Ok(Err(Refusal::Bad(text)));
        }
        let keys = self.keys.clone();
        let sealing = blocking(move || {
            let Some(value) = read_key(&keys).and_then(|key| entry.open(&key)) else {
                let text = "This variable cannot be opened. Give it a new value".to_owned();
                return Ok(Err(Refusal::Bad(text)));
            };
            let sealed = to.into_iter().map(|(project, key)| {
                let key = key.parse().map_err(|_| anyhow!("this is no key"))?;
                let entry = Entry {
                    project,
                    ..entry.clone()
                };
                entry.seal(&key, &value)
            });
            Ok(Ok(sealed.collect::<Result<_>>()?))
        });
        sealing.await
    }
}

// ---- Backups ----

/// A variable as it goes into a backup.
pub struct Kept {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub project: Option<String>,
    pub environment: Option<Environment>,
    pub value: Secret,
    pub rev: i64,
    pub updated_at: i64,
}

/// What came back from a backup, what was there already, and what this ADE doesn't take.
pub struct Restored {
    pub saved: usize,
    pub kept: Vec<String>,
    pub refused: Vec<String>,
}

impl Variables {
    /// Everything that the user has accepted, and how many cannot be opened.
    pub async fn for_backup(&self) -> Result<(Vec<Kept>, usize)> {
        let keys = self.keys.clone();
        let read = self.store.read(move |conn| {
            let mut all = entries(conn)?;
            all.retain(|entry| !entry.unseen);
            let (count, key) = (all.len(), read_key(&keys));
            let kept = all.into_iter().filter_map(|entry| {
                Some(Kept {
                    value: entry.open(key.as_ref()?)?,
                    id: entry.id,
                    name: entry.name,
                    kind: entry.kind,
                    project: entry.project,
                    environment: entry.environment,
                    rev: entry.rev,
                    updated_at: entry.updated_at,
                })
            });
            let kept: Vec<_> = kept.collect();
            let closed = count - kept.len();
            Ok((kept, closed))
        });
        read.await
    }

    /// Seals for the kits of others what they don't have yet. `said` is what they have. What nobody
    /// gets is said to be there, when somebody `asked` for it.
    pub async fn seal_for_kits(
        &self,
        kits: &[String],
        asked: bool,
        mut said: BTreeMap<String, Said>,
    ) -> Result<Vec<Save>> {
        let prints: Vec<_> = kits.iter().map(|kit| short_print(kit)).collect();
        let to = kits.iter().map(|kit| kit.parse::<Recipient>());
        let to = to.collect::<Result<Vec<_>, _>>();
        let to = to.map_err(|_| anyhow!("this is no key"))?;
        let keys = self.keys.clone();
        let read = self.store.read(move |conn| {
            let mut all = entries(conn)?;
            all.retain(|entry| !entry.unseen);
            let mut saves = Vec::new();
            let mut key = None;
            for entry in all {
                let wanted = Said {
                    rev: entry.rev,
                    kits: prints.clone(),
                };
                let said = said.remove(&entry.id);
                let closed = Sealing::Closed { rev: entry.rev };
                if to.is_empty() {
                    if said.map_or(asked, |said| !said.kits.is_empty()) {
                        saves.push((entry.id, closed));
                    }
                    continue;
                }
                if said.as_ref() == Some(&wanted) {
                    continue;
                }
                // A backup without one that can't be opened says so.
                let key = key.get_or_insert_with(|| read_key(&keys)).as_ref();
                if let Some(value) = key.and_then(|key| entry.open(key)) {
                    let sealed = entry.seal_for(&to, &value)?;
                    let rev = entry.rev;
                    saves.push((entry.id, Sealing::Sealed { rev, bytes: sealed }));
                } else if said.is_none() {
                    saves.push((entry.id, closed));
                }
            }
            saves.extend(said.into_keys().map(|id| (id, Sealing::Gone)));
            Ok(saves)
        });
        read.await
    }

    /// Saves what a backup has, and keeps what is there. All or none, apart from names and values that
    /// ADE doesn't take. Another server can have put those there, and it can't stop the rest.
    pub async fn restore(&self, new: Vec<New>) -> Result<Result<Restored, Refusal>> {
        let bad = |text: &str| Ok(Err(Refusal::Bad(text.to_owned())));
        let _turn = self.changing.lock().await;
        let known = self.store.read(entries).await?;
        let is_taken = |new: &New| check_name(&new.name).is_ok() && new.value.check().is_ok();
        let (new, refused): (Vec<_>, Vec<_>) = new.into_iter().partition(is_taken);
        let mut places = HashSet::new();
        for new in &new {
            if new.project.as_deref().is_some_and(|key| !is_folder(key)) {
                return bad(&format!("{}: its project is not a folder", new.name));
            }
            if !places.insert((&new.name, &new.project, new.environment)) {
                return bad(&format!("{} is there twice", new.name));
            }
        }
        let is_there = |new: &New| known.iter().any(|entry| entry.is_at(new));
        let (there, new): (Vec<_>, Vec<_>) = new.into_iter().partition(is_there);
        if let Some(new) = new
            .iter()
            .find(|new| known.iter().any(|one| one.hides(new)))
        {
            return bad(&format!(
                "A {} that was added in a terminal would win over the one of the backup. Look at \
                 it in Settings, Environment first",
                new.name
            ));
        }
        if known.len() + new.len() > MAX_VARIABLES {
            return bad("There is room for 1,000 variables. Delete some first");
        }
        let now = now_ms();
        let entries = new.into_iter().map(|new| {
            let entry = Entry {
                id: crate::random_id(),
                name: new.name,
                kind: new.kind,
                project: new.project,
                environment: new.environment,
                sealed: Vec::new(),
                rev: 0,
                created_at: now,
                updated_at: now,
                // The value is an old one, and nobody knows how old.
                value_at: 0,
                used_at: None,
                unseen: false,
            };
            (entry, new.value)
        });
        let entries: Vec<_> = entries.collect();
        let saved = entries.len();
        if saved > 0 {
            self.seal_and_write(entries).await?;
        }
        let names = |all: Vec<New>| all.into_iter().map(|one| one.name).collect();
        Ok(Ok(Restored {
            saved,
            kept: names(there),
            refused: names(refused),
        }))
    }
}

/// The key of a project is the path of its folder.
fn is_folder(project: &str) -> bool {
    project.starts_with('/') && project.len() <= MAX_PROJECT
}

/// Puts a variable that came from an app in its place. The answer says why not.
fn put(
    conn: &Connection,
    all: &mut Vec<Entry>,
    id: &str,
    new: &mut Taken,
    (sealed, value_at): (Vec<u8>, i64),
    label: Label,
    value: &Secret,
) -> Result<Option<&'static str>> {
    let own = all.iter().find(|entry| entry.id == id);
    let other = all.iter().find(|entry| {
        entry.id != id
            && entry.name == label.name
            && entry.project == label.project
            && entry.environment == label.environment
    });
    if label.id != id {
        return Ok(Some("its box belongs to another one"));
    }
    // Everyone knows the ids. Under this one, the user would lose another variable.
    if own.is_some_and(|own| {
        own.name != label.name
            || own.environment != label.environment
            || own.project != label.project
    }) {
        return Ok(Some("its id belongs to another one here"));
    }
    if check_name(&label.name).is_err() || value.check().is_err() {
        return Ok(Some("its name or its value is not allowed"));
    }
    let project = label.project.as_deref();
    if project.is_some_and(|key| !is_folder(key)) {
        return Ok(Some("its project is not a folder"));
    }
    let is_secret = |entry: Option<&Entry>| entry.is_some_and(|one| one.kind == Kind::Secret);
    if label.kind == Kind::Plain && (is_secret(own) || is_secret(other)) {
        return Ok(Some("a plain one cannot take the place of a secret"));
    }
    if own.is_none() && other.is_none() && all.len() >= MAX_VARIABLES {
        return Ok(Some("there is no room for more"));
    }
    let now = now_ms();
    let created_at = own.map_or(now, |own| own.created_at);
    if let Some(other) = other.map(|other| other.id.clone()) {
        delete(conn, all, &other)?;
    }
    all.retain(|entry| entry.id != id);
    new.rev += 1;
    new.gone = false;
    let entry = Entry {
        id: id.to_owned(),
        name: label.name,
        kind: label.kind,
        project: label.project,
        environment: label.environment,
        sealed,
        rev: new.rev,
        created_at,
        updated_at: new.told.at.min(now),
        value_at,
        used_at: None,
        unseen: false,
    };
    entry.write(conn)?;
    all.push(entry);
    Ok(None)
}

fn delete(conn: &Connection, all: &mut Vec<Entry>, id: &str) -> Result<()> {
    conn.execute("DELETE FROM variables WHERE id = ?1", [id])?;
    all.retain(|entry| entry.id != id);
    Ok(())
}

// ---- The key ----

/// The key of this machine. Nothing when there is none, or when the file cannot be used. The values
/// are then shown as closed.
pub fn read_key(folder: &Path) -> Option<Identity> {
    match read_key_file(folder) {
        Ok(text) => text?.trim().parse().ok(),
        Err(error) => {
            log(format_args!("{error:#}"));
            None
        }
    }
}

fn read_key_file(folder: &Path) -> Result<Option<Zeroizing<String>>> {
    let nofollow = rustix::fs::OFlags::NOFOLLOW.bits().cast_signed();
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(nofollow)
        .open(folder.join(KEY_FILE));
    let file = match file {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("cannot read the key for variables"),
    };
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_KEY_FILE as usize + 1));
    file.take(MAX_KEY_FILE)
        .read_to_end(&mut bytes)
        .context("cannot read the key for variables")?;
    let text = std::str::from_utf8(&bytes).unwrap_or_default();
    Ok(Some(Zeroizing::new(text.to_owned())))
}

/// The key, which is made now if there is none. A file that holds something else is kept under
/// another name, so that nothing is ever lost.
pub fn key_for_sealing(folder: &Path) -> Result<Identity> {
    let private = |path: &Path, mode| -> Result<()> {
        if path.symlink_metadata()?.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(path, Permissions::from_mode(mode))?;
        }
        Ok(())
    };
    match DirBuilder::new().mode(0o700).create(folder) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error.into()),
        _ => {}
    }
    if !folder.symlink_metadata()?.is_dir() {
        bail!("the place for keys is not a folder");
    }
    private(folder, 0o700)?;
    let file = folder.join(KEY_FILE);
    if let Some(text) = read_key_file(folder)? {
        private(&file, 0o600)?;
        if let Ok(key) = text.trim().parse() {
            return Ok(key);
        }
        let kept = folder.join(format!("{KEY_FILE}.broken-{}", crate::random_id()));
        std::fs::rename(&file, kept)?;
        log(format_args!(
            "the key for variables was not readable, so ADE keeps that file and makes a new key"
        ));
    }
    let key = Identity::generate();
    let text = key.to_string();
    let mut new = OpenOptions::new()
        .write(true)
        // Never overwrites a file.
        .create_new(true)
        .mode(0o600)
        .open(&file)
        .context("cannot make the key for variables")?;
    new.write_all(text.expose_secret().as_bytes())?;
    new.write_all(b"\n")?;
    // On the disk before anything depends on it.
    new.sync_all()?;
    File::open(folder)?.sync_all()?;
    Ok(key)
}

/// The keys of the projects that sessions belong to.
pub fn projects(store: &Store) -> Vec<Project> {
    let sessions = store.sessions();
    let sessions = sessions.borrow();
    let keys: HashMap<&String, ()> = sessions
        .values()
        .filter_map(|entry| Some((entry.project_key.as_ref()?, ())))
        .collect();
    let mut projects: Vec<_> = keys.into_keys().cloned().map(Project::new).collect();
    projects.sort_by(|a, b| (&a.name, &a.key).cmp(&(&b.name, &b.key)));
    projects
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: &str = "made-up-value-4711";

    struct Place {
        folder: tempfile::TempDir,
        variables: Variables,
    }

    impl Place {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let store = Store::open(folder.path()).unwrap();
            let variables = Variables::new(folder.path(), store);
            Self { folder, variables }
        }

        fn key_file(&self) -> PathBuf {
            self.folder.path().join("keys").join(KEY_FILE)
        }

        async fn add(
            &self,
            name: &str,
            value: &str,
            project: Option<&str>,
            environment: Option<Environment>,
        ) {
            let new = new(name, value, project, environment);
            let projects = HashSet::from(["/p/a".to_owned(), "/p/b".to_owned()]);
            let saved = self.variables.save(vec![new], false, &projects).await;
            saved.unwrap().unwrap();
        }

        async fn value(
            &self,
            name: &str,
            project: &str,
            environment: Environment,
        ) -> Option<String> {
            let usable = self.variables.usable(Some(project.to_owned()), environment);
            let usable = usable.await.unwrap();
            let value = usable.get(name)?.value.as_ref()?;
            Some(value.reveal().to_owned())
        }
    }

    fn new(
        name: &str,
        value: &str,
        project: Option<&str>,
        environment: Option<Environment>,
    ) -> New {
        New {
            name: name.to_owned(),
            kind: Kind::Secret,
            value: Secret::new(value.to_owned()),
            project: project.map(str::to_owned),
            environment,
        }
    }

    use Environment::{Development, Staging};

    #[tokio::test]
    async fn the_most_specific_variable_should_win() {
        let place = Place::new();
        place.add("X", "all", None, None).await;
        place.add("X", "all staging", None, Some(Staging)).await;
        place.add("X", "a", Some("/p/a"), None).await;
        place
            .add("X", "a staging", Some("/p/a"), Some(Staging))
            .await;
        let value = async |project, environment| place.value("X", project, environment).await;
        assert_eq!(value("/p/a", Staging).await.unwrap(), "a staging");
        assert_eq!(value("/p/a", Development).await.unwrap(), "a");
        assert_eq!(value("/p/b", Staging).await.unwrap(), "all staging");
        assert_eq!(value("/p/b", Development).await.unwrap(), "all");
    }

    #[tokio::test]
    async fn saving_should_be_all_or_nothing() {
        let place = Place::new();
        place.add("A", VALUE, None, None).await;
        let projects = HashSet::new();
        let save = async |names: &[&str], replace| {
            let new = names.iter().map(|name| new(name, "other", None, None));
            let saved = place.variables.save(new.collect(), replace, &projects);
            saved.await.unwrap()
        };
        let refused = save(&["B", "A"], false).await;
        assert!(matches!(refused, Err(Refusal::Exists(names)) if names == ["A"]));
        assert!(matches!(
            save(&["B", "PATH"], true).await,
            Err(Refusal::Bad(_))
        ));
        assert!(matches!(
            save(&["B", "B"], true).await,
            Err(Refusal::Bad(_))
        ));
        assert!(matches!(save(&[], true).await, Err(Refusal::Bad(_))));
        let unknown = vec![new("B", VALUE, Some("/p/c"), None)];
        let refused = place.variables.save(unknown, true, &projects).await;
        assert!(matches!(refused.unwrap(), Err(Refusal::Bad(_))));
        let list = place.variables.list().await.unwrap();
        assert_eq!(list.variables.len(), 1);
        assert_eq!(place.value("A", "/p/a", Development).await.unwrap(), VALUE);

        let before = &list.variables[0];
        save(&["B", "A"], true).await.unwrap();
        let list = place.variables.list().await.unwrap();
        assert_eq!(list.variables.len(), 2);
        assert_eq!(list.variables[0].id, before.id);
        assert!(list.variables[0].value.is_none());
        assert_eq!(
            place.value("A", "/p/a", Development).await.unwrap(),
            "other"
        );
    }

    #[tokio::test]
    async fn the_key_should_be_private_and_survive_everything() {
        let place = Place::new();
        // Nothing needs it yet.
        assert!(place.variables.list().await.unwrap().variables.is_empty());
        assert!(!place.key_file().exists());
        place.add("A", VALUE, None, None).await;
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&place.key_file()), 0o600);
        assert_eq!(mode(place.key_file().parent().unwrap()), 0o700);
        let key = std::fs::read(place.key_file()).unwrap();
        place.add("B", VALUE, None, None).await;
        assert_eq!(std::fs::read(place.key_file()).unwrap(), key);

        // Without the key, nothing opens. Replacing and deleting still work.
        for broken in [None, Some("garbage")] {
            std::fs::remove_file(place.key_file()).unwrap();
            if let Some(text) = broken {
                std::fs::write(place.key_file(), text).unwrap();
            }
            let list = place.variables.list().await.unwrap();
            assert_eq!(list.broken.len(), 2);
            assert!(place.value("A", "/p/a", Development).await.is_none());
            let id = list.broken[0].clone();
            let kind = place.variables.change(id.clone(), None, Some(Kind::Secret));
            assert!(matches!(kind.await.unwrap(), Err(Refusal::Bad(_))));
            let value = Some(Secret::new("new".into()));
            let changed = place.variables.change(id.clone(), value, None).await;
            changed.unwrap().unwrap();
            assert_eq!(place.value("A", "/p/a", Development).await.unwrap(), "new");
            assert_eq!(place.variables.list().await.unwrap().broken.len(), 1);
        }
        let kept = std::fs::read_dir(place.key_file().parent().unwrap()).unwrap();
        let kept = kept
            .flatten()
            .map(|entry| std::fs::read(entry.path()).unwrap());
        assert!(kept.into_iter().any(|content| content == b"garbage"));
        let broken = place.variables.list().await.unwrap().broken.remove(0);
        assert!(place.variables.remove(broken.clone()).await.unwrap());
        assert!(!place.variables.remove(broken).await.unwrap());
    }

    #[tokio::test]
    async fn swapped_entries_should_not_open() {
        let place = Place::new();
        place.add("A", "value of A", Some("/p/a"), None).await;
        place.add("A", "value of B", Some("/p/b"), None).await;
        let conn = Connection::open(place.folder.path().join(crate::store::DB_FILE)).unwrap();
        conn.execute_batch(
            "UPDATE variables SET sealed =
                 (SELECT sealed FROM variables WHERE project = '/p/b') WHERE project = '/p/a'",
        )
        .unwrap();
        assert!(place.value("A", "/p/a", Development).await.is_none());
        assert!(place.value("A", "/p/b", Development).await.is_some());
        // Another kind would show the value.
        conn.execute_batch("UPDATE variables SET kind = 'plain'")
            .unwrap();
        let list = place.variables.list().await.unwrap();
        assert_eq!(list.broken.len(), 2);
        assert!(
            list.variables
                .iter()
                .all(|variable| variable.value.is_none())
        );
    }

    #[tokio::test]
    async fn a_secret_should_never_become_plain() {
        let place = Place::new();
        place.add("A", VALUE, None, None).await;
        let id = place.variables.list().await.unwrap().variables[0]
            .id
            .clone();
        for value in [None, Some(Secret::new("x".into()))] {
            let changed = place.variables.change(id.clone(), value, Some(Kind::Plain));
            assert!(matches!(changed.await.unwrap(), Err(Refusal::Bad(_))));
        }
    }

    #[tokio::test]
    async fn uses_should_have_a_limit() {
        let place = Place::new();
        let mut last = 0;
        for at in 0..MAX_USES + 5 {
            let new = Use {
                at,
                session_id: "s".into(),
                agent: "a".into(),
                command: "c".into(),
                names: vec!["A".into()],
                exit_code: None,
            };
            last = place.variables.used(new, Vec::new()).await.unwrap();
        }
        place.variables.use_ended(last, Some(3)).await.unwrap();
        let uses = place.variables.list().await.unwrap().uses;
        assert_eq!(uses.len() as i64, MAX_SHOWN_USES);
        assert_eq!((uses[0].at, uses[0].exit_code), (MAX_USES + 4, Some(3)));
        let count = |conn: &Connection| {
            Ok(conn.query_row("SELECT count(*) FROM uses", [], |row| row.get::<_, i64>(0))?)
        };
        assert_eq!(place.variables.store.read(count).await.unwrap(), MAX_USES);
    }
}
