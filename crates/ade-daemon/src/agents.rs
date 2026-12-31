//! The agents that this server can start, and the sessions that use them.
//!
//! The file of `--agents` says how to start each one, and holds everything that differs between
//! agents. There is no code here for one particular agent.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::value::RawValue;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::conversation::Conversation;
use crate::model::Session;
use crate::process::Program;
use crate::store::{NewSession, Store, Work};
use crate::transcript::Transcript;

/// How many agents may run at the same time.
const MAX_PROCESSES: usize = 4;
/// How long to wait for an idle agent to make room.
const ROOM_TIME: Duration = Duration::from_secs(5);
const MAX_TITLE: usize = 80;
/// Ways to sign in that are larger than this are not kept.
const MAX_AUTH_METHODS: usize = 64 * 1024;

/// What an app asks of a session.
pub enum Command {
    Prompt {
        text: String,
        received: Instant,
        reply: Reply,
    },
    Answer {
        row_id: String,
        option_id: String,
        reply: Reply,
    },
    Stop,
    /// Ends an idle agent, because another session needs the room.
    Release,
}

/// An error is for the user to read.
pub type Reply = oneshot::Sender<Result<(), String>>;

struct Contact {
    commands: mpsc::Sender<Command>,
    /// Since when its agent runs without work. Nothing if it works, or if there is no agent.
    idle: Arc<Mutex<Option<Instant>>>,
}

pub struct Agents {
    programs: BTreeMap<String, Program>,
    pub store: Arc<Store>,
    tasks: TaskTracker,
    pub stop: CancellationToken,
    room: Arc<Semaphore>,
    contacts: Mutex<HashMap<String, Contact>>,
    /// The ways to sign in, by agent, as each one last described them. For the sign-in screen.
    auth_methods: Mutex<HashMap<String, Box<RawValue>>>,
}

impl Agents {
    pub fn new(
        file: Option<&Path>,
        store: Arc<Store>,
        tasks: TaskTracker,
        stop: CancellationToken,
    ) -> Result<Self> {
        let programs = match file {
            Some(file) => {
                let json = std::fs::read(file)
                    .with_context(|| format!("cannot read {}", file.display()))?;
                serde_json::from_slice(&json)
                    .with_context(|| format!("{} is not a list of agents", file.display()))?
            }
            None => BTreeMap::new(),
        };
        Ok(Self {
            programs,
            store,
            tasks,
            stop,
            room: Arc::new(Semaphore::new(MAX_PROCESSES)),
            contacts: Mutex::default(),
            auth_methods: Mutex::default(),
        })
    }

    /// The id and the name of each agent.
    pub fn list(&self) -> impl Iterator<Item = (&str, &str)> {
        self.programs
            .iter()
            .map(|(id, program)| (id.as_str(), program.name.as_str()))
    }

    pub fn program(&self, id: &str) -> Option<&Program> {
        self.programs.get(id)
    }

    pub fn keep_auth_methods(&self, agent: &str, methods: Box<RawValue>) {
        if methods.get().len() <= MAX_AUTH_METHODS {
            lock(&self.auth_methods).insert(agent.to_owned(), methods);
        }
    }

    /// Makes a session and starts its first turn. An outer error is for the user to read.
    pub async fn create(
        self: &Arc<Self>,
        agent: &str,
        folder: &str,
        text: String,
    ) -> Result<Result<Session, String>> {
        let received = Instant::now();
        if self.program(agent).is_none() {
            return Ok(Err(format!("this server has no agent \"{agent}\"")));
        }
        let Some(title) = title(&text) else {
            return Ok(Err("write a task first".to_owned()));
        };
        let folder = match check_folder(folder) {
            Ok(folder) => folder,
            Err(problem) => return Ok(Err(problem)),
        };
        let project = Path::new(&folder).file_name().unwrap_or_default();

        let id = format!("live-{}", crate::random_id());
        let mut transcript = Transcript::default();
        transcript.user(text.clone());
        let work = Work {
            create: Some(NewSession {
                title,
                project: project.to_string_lossy().into_owned(),
                agent: agent.to_owned(),
                folder,
            }),
            ..transcript.take()
        };
        let saved = self.store.save(&id, work)?.await?;
        saved.map_err(|error| anyhow!(error))?;
        let session = self.session(&id).context("the new session is missing")?;
        self.contact(&id, Some((transcript, text, received)));
        Ok(Ok(session))
    }

    fn session(&self, id: &str) -> Option<Session> {
        let sessions = self.store.sessions();
        let sessions = sessions.borrow();
        sessions.get(id).map(|entry| entry.session.clone())
    }

    /// Whether a real agent answers in this session.
    pub fn is_live(&self, id: &str) -> bool {
        let sessions = self.store.sessions();
        sessions.borrow().get(id).is_some_and(|e| e.session.live)
    }

    /// Passes a command to a live session, and starts looking after it if nobody does yet.
    pub fn send(self: &Arc<Self>, id: &str, command: Command) -> Result<()> {
        let commands = self.contact(id, None);
        if commands.try_send(command).is_err() {
            bail!("the server is too busy for this");
        }
        Ok(())
    }

    /// `first` is a turn whose text is already saved.
    fn contact(
        self: &Arc<Self>,
        id: &str,
        first: Option<(Transcript, String, Instant)>,
    ) -> mpsc::Sender<Command> {
        let mut contacts = lock(&self.contacts);
        if let Some(contact) = contacts.get(id) {
            return contact.commands.clone();
        }
        let (commands, queue) = mpsc::channel(64);
        let idle = Arc::default();
        let contact = Contact {
            commands: commands.clone(),
            idle: Arc::clone(&idle),
        };
        contacts.insert(id.to_owned(), contact);
        // Tracked, so that the server waits for its agent to end.
        let conversation = Conversation::new(Arc::clone(self), id.to_owned(), queue, idle);
        self.tasks.spawn(conversation.run(first));
        commands
    }

    /// Finds room for one more process. If there is none, the agent that was idle for the longest
    /// time ends. Its session can continue later.
    pub async fn room(&self) -> Option<OwnedSemaphorePermit> {
        if let Ok(place) = Arc::clone(&self.room).try_acquire_owned() {
            return Some(place);
        }
        let longest = {
            let contacts = lock(&self.contacts);
            contacts
                .values()
                .filter_map(|contact| Some(((*lock(&contact.idle))?, &contact.commands)))
                .min_by_key(|(since, _)| *since)
                .map(|(_, commands)| commands.clone())
        };
        longest?.try_send(Command::Release).ok()?;
        let place = Arc::clone(&self.room).acquire_owned();
        tokio::time::timeout(ROOM_TIME, place).await.ok()?.ok()
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The first line of the task that has words, at most 80 characters.
fn title(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(line.chars().take(MAX_TITLE).collect())
}

/// Gives the real path of a folder that an agent may work in.
fn check_folder(folder: &str) -> Result<String, String> {
    let path = Path::new(folder);
    if !path.is_absolute() {
        return Err("the folder must be a full path, starting with /".to_owned());
    }
    let real = path
        .canonicalize()
        .ok()
        .filter(|real| real.is_dir())
        .ok_or("this folder does not exist, or ADE may not open it")?;
    let home: Option<PathBuf> = std::env::home_dir().and_then(|home| home.canonicalize().ok());
    // This also refuses folders that contain the home folder, such as `/`.
    if real.parent().is_none() || home.is_some_and(|home| home.starts_with(&real)) {
        return Err("choose a project folder, not the whole computer or home folder".to_owned());
    }
    real.into_os_string()
        .into_string()
        .map_err(|_| "ADE cannot use a folder with this name".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_should_be_the_first_line_with_words() {
        assert_eq!(title("\n  Fix it \nnow").as_deref(), Some("Fix it"));
        assert_eq!(title(&"é".repeat(90)), Some("é".repeat(80)));
        assert_eq!(title(" \n\t"), None);
    }
}
